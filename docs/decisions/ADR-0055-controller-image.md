# ADR-0055: The controller image

Status: Proposed
Date: 2026-12-24

## Context

[ADR-0018](ADR-0018-packaging-and-supported-platforms.md) D5 decides on a static musl controller in a distroless image, run as a non-root user with its data in `/data`. [RB-22](../runbooks/m8-release.md#rb-22-docker-image) builds it. These points are open:

- **What "controller-only" leaves out.** The node has no audio or capture code of its own: it starts `folo-source` and `folo-capture` as processes. It does carry the fake devices of its demo mode.
- **OpenSSL.** The Hue stream needs it (DTLS), and a static binary can't use the system's.
- **The health check.** A distroless image has no shell and no HTTP client.
- **The admin key.** RB-22 step 4 says that the first start logs it. [ADR-0044](ADR-0044-client-access-in-detail.md) D2 and the [security rules](../architecture/security.md#rules) say that no log holds it, and a container's log is easy to read, copy and forward.
- **Remote access** is off by default ([ADR-0009](ADR-0009-client-access.md) D1), and a node then listens on `127.0.0.1` only. In a container with its own network, that is reachable from nowhere else.

## Decision

- **D1. The controller-only build** is `folo-node` with `--no-default-features`. Its two features are on by default, so other builds don't change:
  - `local-source`: starting an effect engine and a capture agent. Without it, `local_source.enabled` is off whatever the settings say, a node with the role `source` refuses to start, and a `studio.json` can't be imported.
  - `demo`: `folo run --demo` and the fake devices.
- **D2. Musl builds compile their own OpenSSL** (the `vendored` feature of the `openssl` crate), as Windows builds do. Other Linux builds keep using the system's.
- **D3. `folo health`** asks the node on this machine for `/api/v1/health` and exits with 0 when it answers 200, and with 1 otherwise. It is the image's health check.
- **D4. The image:**
  - The node is `/opt/folo/folo`, on the `PATH`, with the install-type marker `docker` beside it ([ADR-0047](ADR-0047-update-manifest-and-verification.md) D2).
  - It runs as user and group 65532 (distroless' `nonroot`), and nothing but `/data` needs to be writable.
  - It sets `FOLO_HOME=/data`, `FOLO_ROLE=controller` and `FOLO_LOCAL_SOURCE_ENABLED=off`.
  - Base images are pinned by digest.
- **D5. The admin key is never logged.** A controller-only node's first start logs how to read it (`docker exec <container> folo token show`) and how to go on to an invite.
- **D6. The image leaves remote access off; the compose files turn it on.** Someone who runs a controller in a container wants to reach it from other machines, and the compose file is where they say so. Every request from another machine still needs a key.
- **D7. One port number.** An invite holds the port the node listens on. With a bridge network the published port must therefore be the same number, and `FOLO_REMOTE_ACCESS_ALLOWED_HOSTS` must name the host, because the container knows only its own name and address.

- **D8. The controller-only build asks every client for a key, on loopback too.** **Provisional: this narrows [ADR-0009](ADR-0009-client-access.md) D4 ("Loopback clients need no key"), and [ADR-0044](ADR-0044-client-access-in-detail.md) D3 and D9 with it, and the owner hasn't accepted it.** Other builds keep D4.
  - Behind a reverse proxy, a tunnel or a container network a stranger can arrive as `127.0.0.1`, and a proxy such as nginx also sends a loopback name as `Host` unless told otherwise. By D4 that stranger would be an admin without a key. On a desktop such a setup is rare; around containers it is common.
  - What stays open without a key is what is open to other machines: `GET /health`, which says only that the node is up, the login, approval requests and the source link, which has its own proof. The capture link is closed, because nothing links to it.
  - The routes for loopback clients only stay so, and need an `admin` key.
  - **The commands** (`folo status`, `folo reload`) run beside the node, in its container. They read the admin key from the node's `master-key` file, as `folo token show` does, and send it over loopback. That gives nobody a new right: whoever can run a command in the container can read the file. They send it only while a node holds the home's lock, to the port in the settings. `folo health` sends no key, so the health check holds no secret.

- **D9. IPv4 only.**
  - The bridge file publishes on an IPv4 address (`FOLO_BIND`, `0.0.0.0` by default). Without an address Docker publishes on IPv6 too, forwards those connections to the container's IPv4 address, and so shows the node the bridge's gateway in place of the client. A machine with a public IPv6 address would then serve the internet with no port forwarded.
  - With host networking the node listens on `0.0.0.0` by default, which takes IPv4 only. With `FOLO_LISTEN_ADDRESS` set to an IPv6 address or `::` it sees each client's own address, and the filter works.
- **D10. Docker Desktop and rootless Docker aren't supported.** The LAN-only filter does nothing there ([consequences](#consequences)). The guide says so.

- **D11. One stranger doesn't shut out everybody at a shared address.** Behind a gateway or a proxy all clients have one address, and ADR-0044 D5 would make them all wait for one stranger's wrong keys. In the controller-only build:
  - **A key that has proved right from an address since the node started isn't made to wait there.** Every other key is, a right one that is new to the address included, with the same answer as a wrong one. So the wait still says nothing about a guess, and guessing is as slow as before: what passes is a key its sender already has. An open browser session goes on as before.
  - A right key clears its address's count only the first time. Otherwise each request of a working client would give the stranger a new start, which D5 allows today.
  - **A source link in the handshake loses its place to a newer one** from the same address when the address has its share (four). A paired source sends its first message at once and is done in a moment, so the place goes from those that only hold connections open.
  - **What remains:** while a stranger keeps guessing, a client that is new, or the first one after a restart, may have to try again for up to a minute at a time. A stranger that opens connections very fast can still delay a source, and two waiting approval requests still fill the address's share. `docker compose exec folo folo status` works throughout: inside the container the address is another one.

- **D12. A new zone names the paired sources.** Its surfaces list them in the order of `sources.json`, not `local`, which this build can't have. Without a paired source the list is empty, and the zone shows its background until somebody chooses a source for it. Zones that a backup or a client brings keep the sources they name, `local` included.

- **D13. A `.env` file chooses the network.** `docker/bridge.env`, copied to `docker/.env`, names the bridge file in `COMPOSE_FILE` and holds the addresses. Each `docker compose` command in that folder then uses the same file. Otherwise an update with the default file would silently move a bridge installation to host networking.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| A negative feature `controller-only` that switches things off | The name in the run book | Cargo adds up the features that anything in a build asks for, so features must only add; `--all-features` would build a node without its engine |
| A second binary for the controller | No unused code | ADR-0003 D1 decides on one binary; the parts left out are small |
| rustls for the Hue stream | No OpenSSL | It has no DTLS |
| Logging the admin key once, as RB-22 said | One step less at the first start | A secret in the container's log, in every log collector behind it and in `/system/logs` |
| No wait at all at a shared address | Nobody is shut out | Guessing gets as fast as the node answers, and D5 is gone where strangers are likeliest |
| Trust loopback, and refuse requests with `Forwarded`, `X-Forwarded-For` or `Via` | The commands need no key | nginx adds none of them by itself; a guard that misses the most common case |
| Trust loopback, and only warn in the guide | No change of ADR-0009 | One forgotten line in a proxy's configuration makes everybody an admin |
| A Unix socket for the commands | No key on the wire, even on loopback | A second way into the API with checks of its own, and none on Windows; ADR-0034 decided against it |
| Remote access on in the image | `docker run -p` works at once | Changes a security default where nobody sees it |

## Consequences

- RB-22 step 4 changes: the first start logs how to get the key, not the key.
- The image can't be a [source](../architecture/control-plane.md#switching-roles). Headless sources use the headless archives.
- A setting given by a variable is locked in the UI, so remote access can't be switched off there while the compose file sets it.
- **The LAN-only filter ([ADR-0009](ADR-0009-client-access.md) D1) works only where the node sees the client's own address.** With host networking on Linux it does, and with a published IPv4 port on Linux too. Behind a proxy or a tunnel, on Docker Desktop, with rootless Docker and over published IPv6 it sees one private or loopback address for everybody, and lets everybody through to the key check. Host networking doesn't help there. D8 keeps the key check in all of them.
- A command that a later branch adds has to use `client::command`, or it gets 401 in this image.
- CI builds the controller-only node, and runs the image on both architectures with both compose files. **To verify there first:** no image has been built yet, so the static musl binary with its own OpenSSL is still a plan on both.
- Proposed beside this, in branches of their own: a sign-in screen, the surfaces a source renders (ADR-0057) and holding the lights until the flash warning is answered (ADR-0049). The [guide](../guides/docker.md) says what doesn't work without them.
