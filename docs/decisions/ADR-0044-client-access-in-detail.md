# ADR-0044: Client access, in detail

Status: Accepted
Date: 2026-12-23

## Context

[ADR-0009](ADR-0009-client-access.md) decides on per-client keys over plain HTTP, connect codes, an approval flow, browser sessions and a master admin key. [RB-15](../runbooks/m7-network.md#rb-15-client-access) builds them. The documents leave these points open or contradict each other:

- **The master admin key** is shown by `folo token show`, but `secrets.json` has room for its hash only, and a hash can't be shown. It is also "shown on first start in the logs", while [security](../architecture/security.md#rules) keeps secrets out of every log, and `/system/logs` serves that log to clients.
- **Scopes** are named, but no document says which one each request needs. A zone is one document: its brightness is everyday use, and its targets are configuration.
- **The approval flow** has a route to approve a request, and an outcome `rejected`, but no way to list the requests or reject one. It doesn't say which scope the key gets.
- **Sessions, the backoff and the audit log** have no lifetimes, limits or format.
- **`PUT /system`** changes `remote_access.enabled`, which takes a restart ([ADR-0034](ADR-0034-the-node-process.md) D7), and settings that a variable or a flag may override.
- **LAN names** join the Host allowlist, but no document says which.

## Decision

- **D1.** **Client keys** are stored as the SHA-256 of the whole key, in hexadecimal. A key holds 256 random bits, so a slow password hash would add nothing. `last_used` is written at most every 10 minutes per client.
- **D2.** **The master admin key** has the format of a client key and the `admin` scope. It is kept in a file of its own, `master-key` in the data folder, readable by its owner only.
  - A controller makes it on its first start and logs only that it exists. Each start makes the file readable by its owner only again. No log, API answer or backup holds it.
  - `folo token show` prints it from the file, whether or not the node runs. `folo token rotate` replaces the file and prints the new key.
  - The node reads the file when it checks a key, so a rotation counts at once. A file of its own means that the command and the running node never write the same file.
  - `master_key_hash` in `secrets.json` stays in the contract, unused.
- **D3.** **Scopes.** A request from another machine needs `admin` unless this list gives it to `control`, so a new route that changes something starts out closed; a new `GET` is open to `control` unless it is added to the exceptions:
  - every `GET`, except `/clients...`, `/auth/requests`, `/system/logs`, `/system/backup` and `/providers/{id}/admin/...`, and those only loopback clients get
  - `PUT /show`, `POST /show/reset`, `POST /scenes/{ref}/apply`
  - `POST /zones/{id}/activate`, `/deactivate`, `/identify` and `/test`
  - `PUT /zones/{id}`, while it leaves the zone's `targets`, `hue_sync` and `flash_limiter` as they are: the first two choose devices, and the third protects people
  - `POST /sources/{id}/media/control`
  - writing and deleting items of local packs ([ADR-0038](ADR-0038-content-library.md) D29)
  - `POST /auth/logout`

  Anything else gets `403 insufficient_scope`. Loopback clients that use a loopback name may do everything (D9).
- **D4.** **Sessions** are kept in memory, so a restart ends them.
  - A session has a random 256-bit id in the cookie `folo_session` (`HttpOnly`, `SameSite=Strict`, `Path=/`). The cookie isn't `Secure`, because client access is plain HTTP.
  - It has the scope of the key it was opened with, and ends with that key: on revocation, on rotation, on logout, or after 30 days without use. At most 32 are kept for a key; past that, the one of that key unused for longest goes, so a client can't end another's session.
  - Cookies don't tell ports apart. So a request that relies on a session, and has an `Origin`, must come from the node's own origin, port included.
- **D5.** **Backoff.** A wrong key, wherever it is sent, counts against the client's address. IPv6 addresses count one by one, because the machines of a LAN share a /64; a client that changes its address gains nothing against keys of 256 random bits.
  - After 5 wrong keys, every request with a key or a login from that address gets `429 too_many_attempts` with `Retry-After`: 1 s at first, doubling with each further wrong key up to 60 s. A right key, or 15 minutes without a wrong one, clears the count.
  - The same wrong key sent again isn't another guess. A program with a revoked key therefore doesn't lock out its machine.
- **D6.** **The approval flow.**
  - `POST /auth/requests` waits for the decision and answers with it. The request ends when the client hangs up. The key is made only while the client still waits for it.
  - `GET /auth/requests` lists the waiting requests, and `POST /auth/requests/{id}/reject` rejects one. Approving takes an optional `scope`, `control` by default: the admin chooses it, not the client.
  - A request id has 4 to 64 characters out of `A`–`Z`, `a`–`z`, `0`–`9`, `-` and `_`. An id that is waiting already is refused, so nobody can collect another client's key.
  - At most 16 requests wait at a time, 2 from one address and 8 over IPv6, where a machine can take many addresses. The other 8 are left to IPv4.
- **D7.** **The audit log** is the node's log. Every request that needs `admin` and changes something, every login and every decision on a request leaves a line starting with `audit:`, with who asked (`local`, `master`, the client's id, or `nobody` for a login that failed), the method, the path and the answer's status, or `unfinished` when the request failed or the node stopped before there was one. Bodies, queries and keys are never in it. A change that has begun goes on when its client hangs up, and leaves its line all the same.
- **D8.** **`PUT /system`** writes `remote_access` to `node.toml`, keeping the rest of the file and its comments, and then does what `folo reload` does.
  - `/system` reports `remote_access` as it is set. `restart_required` lists the settings that wait for a restart.
  - A value that a variable or a flag fixes is refused with `409 overridden`. A host that one adds goes into the file only if the file has it already.
  - Start at sign-in and the service can be changed from loopback only. Until [RB-19](../runbooks/m8-release.md#rb-19-desktop-app) and [RB-20](../runbooks/m8-release.md#rb-20-windows-service-and-installer) build them, a change to either gets `501 not_implemented`.
- **D9.** **Names on the LAN.** While remote access is on, the Host check also accepts the computer's host name, that name with `.local`, and private IP addresses. DNS rebinding needs a name the attacker controls, and nobody outside the LAN controls these. Someone on the LAN could take over the computer's name, so only a loopback name spares a client on this machine its key: by a LAN name in `Host` or `Origin`, it needs one like any other. The Origin check doesn't take private addresses in general: it accepts one only when the request's `Host` is the same, or a page on any device of the LAN could reach a node on loopback.
- **D10.** **Addresses in codes.** Connect codes and source invites hold `remote_access.allowed_hosts`, then the computer's name with `.local`, then its private address: the one it listens on or, when it listens on all, the one on the network of its default route. While remote access is off they hold `127.0.0.1` only.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Only a hash of the master key, shown once when it is made | Nothing to steal from the disk | `folo token show` can't exist; on a service or in Docker the one time is easily missed |
| The master key in `secrets.json` | One file of secrets | The command line and the running node would both rewrite it, and one could undo the other's change |
| Every zone write needs `admin` | Simple | Home Assistant with a `control` key couldn't set the brightness |
| Every zone write takes `control` | Simple | A `control` key could point a zone at another device |
| Sessions on disk | They survive a restart | Another secret on disk, to save a login |
| No backoff, because keys can't be guessed | Less code | Contrary to the [threat table](../architecture/security.md#threats-considered), and guessing stays invisible |
| Changing `remote_access.enabled` without a restart | No restart | The node would have to close the port its engine and capture agent are linked through |

## Consequences

- The client API gains `GET /auth/requests`, `POST /auth/requests/{id}/reject`, an optional body for approving, and `restart_required` in `/system`. All are additions, so its minor version goes up.
- [ADR-0040](ADR-0040-pairing-by-invite.md) D4 foresaw the LAN names: invites get them, and with remote access on `no_address` can only happen on a computer without a usable name or address.
- Anyone who can read the node owner's files can read the master key. They could already read the node's private key.
- mDNS, CORS for the desktop and Android apps, and the UI for clients and requests stay with RB-15 steps 3, 4, 6 and 7.
