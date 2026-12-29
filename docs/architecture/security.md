# Security

Status: Accepted · Implementation: Partial (owner-only secrets, the local links' launch tokens, the Host, Origin and client-address checks, the UI's Content Security Policy, source pairing by invite and by join request with pinned keys, client keys with scopes, the master admin key, browser sessions, the backoff, the audit log, the checks on packs and backups, ingest tokens, light output held until the photosensitivity warning is answered, and the update checks, which the node runs before it applies anything; no update key is built in, so every update is refused)

## Assets

- Control of lights: physical safety and annoyance.
- Device credentials: Hue app keys and client keys, WLED PINs, Hyperion tokens.
- Remote code paths: pack installs, updates.
- Screen and audio content on source machines: privacy.

## Threats considered

| Threat | Control |
|---|---|
| Unauthorised LAN client | Per-client API keys; LAN-only client filter; failed-login backoff; audit log |
| DNS rebinding from a browser | Host-header allowlist (loopback names plus configured LAN names and IPs) |
| Cross-site requests | JSON-only mutating requests; Origin check; HttpOnly, SameSite=Strict session cookies |
| Script injected into the UI | A Content Security Policy that runs scripts from the node only ([rules](#rules)) |
| Sniffing on the LAN | **Source links are Noise-encrypted.** UI traffic is plain HTTP by decision ([ADR-0009](../decisions/ADR-0009-client-access.md)). Anyone who can sniff the LAN can capture a client key. Optional HTTPS is a later option. |
| Rogue source or impersonated controller | Pinned static keys after pairing; one-time, expiring invites, proven over the handshake's hash and kept in memory only ([ADR-0040](../decisions/ADR-0040-pairing-by-invite.md)); join requests need a 6-digit code that nobody in between can choose, compared and confirmed by a person on both sides, with at most 10 attempts an hour ([ADR-0045](../decisions/ADR-0045-join-request-verification.md)). A source takes a configuration, a handover or a release only from the controller whose key it pinned ([ADR-0051](../decisions/ADR-0051-managing-a-source.md), [ADR-0056](../decisions/ADR-0056-role-switching.md)) |
| A local program posing as the effect engine | The node starts its engine with a launch token in the engine's environment, and its loopback source link accepts only that token ([ADR-0032](../decisions/ADR-0032-local-source-link.md)) |
| A program on `PATH` named `folo-capture` | The node runs the agent from its own folder first, else from the `PATH`, as it does the engine, and hands that program the launch token; installs keep the agent beside the node. |
| A local program posing as the capture agent | The node starts its capture agent with a launch token in the agent's environment, and its loopback capture link accepts only that token ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D2) |
| A leaked ingest token, or a hostile program with one | The token draws on the surfaces it was made for, bound by zone and surface id, and opens nothing else; strict frames, size and rate limits, one connection; the surface's priority list applies. **It can make its zones strobe:** the flash limiter stops that only where it is on, and it is off by default ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)), so the UI warns where a token is made. Revoking it ends its connection at once ([ADR-0050](../decisions/ADR-0050-external-surface-ingest.md)) |
| Malicious content pack | Data-only packs, validated and clamped; size and entry limits, safe archive paths, preview images checked by content and served sandboxed; no code execution in v1 ([ADR-0021](../decisions/ADR-0021-content-packs.md), [pack format](../specs/pack-format.md#container)) |
| A leaked backup | Backups hold no secrets, identity keys or client keys ([ADR-0038](../decisions/ADR-0038-content-library.md) D26); they still name devices' addresses |
| Tampered update, or an old one passed off as new | The manifest and every artifact are signed, and verified against a public key built into FOLO; SHA-256 checks; no downgrades ([ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md)); approvals; provenance attestations ([updates](updates.md)) |
| Compromised build pipeline | Pinned actions, least-privilege workflow permissions, release environment with a required reviewer, Dependabot, CodeQL, cargo-deny ([ADR-0019](../decisions/ADR-0019-ci-cd-versioning-and-releases.md)) |
| Photosensitive harm | Light output held until the photosensitivity warning is answered ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md), proposed); a per-zone flash limiter, off by default, that no update, restore or import turns off; and photosensitive epilepsy warnings on first run, in zone settings, in Settings and on fast-flashing effects ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md), [capabilities](capabilities.md#flash-limiter)) |
| Privacy of captured media | Capture on demand only; visible indicator; raw audio never stored or sent. Raw screen frames travel only from the capture agent to its node and on to its engine, on loopback: never on the live channel, in an API answer, a log, a file FOLO writes or to another machine. The zone's low-resolution canvas, a picture of the screen, is published like any surface, so any client holding a key can watch it with a `surface:` or `target:` subscription, over plain HTTP on the LAN; it is the only screen picture that leaves the engine ([display capture](../integrations/display-capture.md#latency-and-privacy), [ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D9). |

## Rules

- **Remote access is off by default.** When on, client IPs outside these ranges are rejected:
  - loopback
  - private IPv4: 10/8, 172.16/12, 192.168/16
  - link-local
  - unique-local IPv6: fc00::/7
- **The Host check** accepts the loopback names and, while remote access is on, `remote_access.allowed_hosts`, the computer's name, that name with `.local`, and private addresses: DNS rebinding needs a name the attacker controls ([ADR-0044](../decisions/ADR-0044-client-access-in-detail.md) D9).
- **Loopback clients need no key** while they use a loopback name; by the computer's LAN names they need one. The Host check still applies. In the controller-only build of the Docker image they need one always (provisional, [ADR-0055](../decisions/ADR-0055-controller-image.md) D8).
- **A reverse proxy on the node's own computer** makes every client it serves a loopback client. If it also sends a loopback name as `Host`, they need no key and may do everything, local ingest included. Such a proxy has to pass the `Host` header on and check who asks by itself.
- **The Origin check:** a request whose `Origin` header names anything but the node, by the names the Host check allows, is refused (a private address counts only when it is the request's own `Host`), so a page on another site can't reach the API or the live channel through the browser of someone on the node's machine. The one exception is the FOLO app's own pages ([CORS](#cors)).
- **Static UI files load without a key; every API and WebSocket call requires one.** The exceptions are `/api/v1/health` and the pairing endpoints, which use their own proofs.
- **The UI's Content Security Policy:** `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'`. Inline styles are allowed because Svelte's transitions write them ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D7).
- **Secrets** live in a separate file with owner-only permissions. It holds the node's identity, a source's pairing and waiting invite, the providers' credentials and the Hue certificates people confirmed. Secrets are excluded from every API response, log and export. The capture agent's Linux restore token is one: the node removes it before it shows the agent's status. An update keeps a copy of the file in `updates/before-update/`, in a folder with the same protection, until a later update is healthy ([ADR-0053](../decisions/ADR-0053-applying-updates.md) D12).
- **Device certificates:**
  - Hue bridges are verified against the bundled Signify root certificates, with CN = bridge id.
  - Non-Signify bridges (for example diyHue) use trust-on-first-use pinning after the user confirms.
- **Client key scopes:** `control` (everyday use) and `admin` (configuration, pairing, updates, packs). Updates and pairing need `admin`; the [client API](../specs/client-api.md#scopes) lists what `control` may do, and a request it doesn't list needs `admin` ([ADR-0044](../decisions/ADR-0044-client-access-in-detail.md) D3).
- **Ingest tokens** open the ingest endpoints only, from loopback too, and no other key opens those. They are stored hashed and shown once. Local ingest on a source takes loopback clients only (ADR-0050).
- **Any program on a source's own computer can send frames there.** Loopback clients need no key, so it can make itself a local ingest token, and another when that one is revoked. The token tells programs apart; it doesn't protect the source's surfaces from them, as nothing protects the node's API from programs on its own computer (ADR-0050 D18).
- **The master admin key** is in a file of its own, `master-key`, with the permissions of `secrets.json` (ADR-0044 D2).
- **Audit:** requests that need `admin` and change something, logins and decisions on pairing requests leave an `audit:` line in the node's log, without bodies or keys (ADR-0044 D7).

## CORS

The desktop app and the future Android app carry a few pages of their own, such as the Hosts screen, which call controllers directly ([ADR-0009](../decisions/ADR-0009-client-access.md) D6). Their origins are the ones [Tauri 2](https://v2.tauri.app/reference/config/#usehttpsscheme) gives an app's pages, and the API admits these two exactly:

| Origin | Where |
|---|---|
| `http://tauri.localhost` | Windows, Android |
| `tauri://localhost` | Linux, macOS |

- **Such a request always needs a key,** on the node's own machine too. Every Tauri app has the same origins, so the origin says nothing about who asks: it only lets the page read the answer. `tauri://localhost` isn't a loopback name.
- **No session:** a cookie counts for the node's own pages only. The answers don't carry `Access-Control-Allow-Credentials`.
- **Only the API:** the UI's files get no CORS headers. The app opens a controller's UI as a page, with the controller's own origin.
- **The apps keep Tauri's default scheme.** With `useHttpsScheme` their pages would be at `https://tauri.localhost`, from which a browser engine refuses plain HTTP controllers, so that origin isn't admitted.
