# M7 Network

Status: Accepted · Implementation: Partial (RB-15 but for scanning a code; RB-16 but for the parts noted there; RB-17 steps 1 to 5 as noted there; RB-18 step 2)

## RB-15: Client access

**Goal:** LAN-only remote access with per-client keys, connect codes and several controllers per client.
**Depends on:** RB-07, RB-11.
**Decided in:** [ADR-0009](../decisions/ADR-0009-client-access.md), with [ADR-0044](../decisions/ADR-0044-client-access-in-detail.md).
**Status:** steps 1 (`system_api`) and 2 are done in `folo-node` (`access`, `clients_api`), with the connect code of step 3 (`folo-pairing`), the API of step 4 and step 5 (`auth_api`), step 6 (`discovery`), step 7 (`cors`), and their tests from step 8. The UI of steps 1, 3 and 4 and the login form of step 5 are done in `ui/src/lib/access`. Still missing: scanning a connect code, which needs a camera and so the desktop app (RB-19).

1. **Remote access setting:** off by default. When on, bind the configured interface, allow private client ranges only (loopback, RFC 1918, link-local, fc00::/7) and extend the Host allowlist with LAN names.
2. **Client keys** per [pairing and connect](../specs/pairing-and-connect.md#client-connect-code):
   - `folo_c_` prefix, stored hashed, `control` and `admin` scopes, revocation
   - the master admin key (`folo token show|rotate`)
3. **Connect codes:** "Add a device" issues a key and shows the QR code and the link.
4. **Approval-based pairing:** `POST /auth/requests` with a request id; listing, approving and rejecting; admin approval in the UI; expiry after 3 minutes.
5. **Browser sessions:** login form → HttpOnly, SameSite=Strict cookie; Origin checks; failed-login backoff; an audit log of admin actions.
6. **mDNS:** advertise `_folo._tcp` with `id`, `pk`, `api` and `name`.
7. **CORS** rules admitting the desktop app's and the future Android app's origins.
8. **Tests:** IP filter, Host check, scopes, revocation, cookie and Origin behaviour, approval-flow expiry.

**Done when:** a second LAN machine can connect by connect code, non-LAN addresses are rejected, and the tests are green.

## RB-16: Source pairing and link

**Goal:** remote sources joining by invite or join request, over Noise-encrypted links, managed centrally.
**Depends on:** RB-06, RB-07, RB-08.
**Decided in:** [ADR-0040](../decisions/ADR-0040-pairing-by-invite.md), [ADR-0041](../decisions/ADR-0041-source-link-hardening.md) and [ADR-0043](../decisions/ADR-0043-messages-over-the-source-link.md), with [ADR-0008](../decisions/ADR-0008-networking-pairing-and-encryption.md).
**Status:**
- **Steps 1 to 3** are done in `crates/folo-pairing` and `folo-node` (`source_links`, `join`), with their tests from step 10. Invites can be listed and cancelled. The UI makes and pastes them; it doesn't scan them. A source finds its controller's new address over mDNS.
- **Step 4** is done ([ADR-0045](../decisions/ADR-0045-join-request-verification.md); `folo-pairing`'s `request`, `folo-node`'s `join_requests` and `asking`), with picking a controller from a list or a command ([ADR-0058](../decisions/ADR-0058-picking-a-controller-to-ask.md), proposed; `found`, `ask_cli`) and the UI for both sides.
- **Step 5** is done (`folo-supervisor`'s `SourceLink`, `folo-node`'s `source_links` and `source_session`), with the three-node test of step 10 (`crates/folo-node/tests/multi_node.rs`).
- **Step 6:** each source gets its own configuration and keeps the last one over a restart ([ADR-0051](../decisions/ADR-0051-managing-a-source.md), proposed; `kept_config`). No packs are sent in v1. Consumer controllers remain: ADR-0051 lists the open questions.
- **Step 7** is done ([ADR-0056](../decisions/ADR-0056-role-switching.md), proposed; `switching`), but for picking the other controller from a list and offering the scenes as a pack.
- **Step 8** is done ([ADR-0050](../decisions/ADR-0050-external-surface-ingest.md), proposed; `ingest`, `local_ingest`).
- **Step 9** is done (`folo pair reset`, with the node stopped).

1. **Invites:** `POST /sources/invites` issues one-time codes ([format](../specs/pairing-and-connect.md#source-invite)); multi-use handover invites; expiry.
2. **Source side:**
   - `folo join <code>`, `FOLO_JOIN` and the UI (scan or paste)
   - `role=source` binds the local API to loopback only
   - reconnect with backoff; addresses refreshed from mDNS
3. **Handshake:** `Noise_IK_25519_ChaChaPoly_BLAKE2s` through `snow` over the WebSocket. The invite proof is `HMAC(secret, handshake_hash)`. Payloads carry versions and node information ([source link](../specs/source-link.md#handshake)).
4. **Join requests:** the exchange and limits of ADR-0045; source-side mDNS browsing (can be turned off); a pending list on the controller; a 6-digit verification code on both screens; approve or reject; expiry.
5. **Messages:**
   - JSON-RPC methods and notifications per the spec
   - surface frames: newest wins, staleness timeout
   - signal frames for activity
6. **Central management:**
   - per-source configuration (inputs, assigned surfaces, scenes, publish settings), pushed by revision; the last applied configuration is kept
   - pack distribution
   - owner and consumer controllers
7. **Role switching:**
   - "Join another controller" in the UI: dormant configuration, released outputs, the handover prompt for this controller's own sources, the scene-upload offer
   - "Leave controller", and release by the owner
8. **External surface ingest:** `/api/v1/ingest/surfaces` with scoped tokens. **Local ingest** on sources, loopback only.
9. **Recovery:** `folo pair reset`, which must be run at the machine.
10. **Tests:**
    - pairing paths: invite, join request, wrong proof, replayed invite, expiry
    - a key-pinning violation
    - reconnect; switching and crossfade
    - ingest authentication
    - a three-node integration test (two sources and one controller) in CI

**Done when:** the multi-node integration test is green and a source on a second machine drives a zone end to end.

## RB-17: OTA updates

**Goal:** signed, approved updates for every install type.
**Depends on:** RB-06, RB-16, RB-23 (manifests).
**Status:** steps 1 to 5 are built: the versions, the manifest and its checks in `crates/folo-update`, applying, health and rollback in `crates/folo-update-apply` ([ADR-0053](../decisions/ADR-0053-applying-updates.md), proposed), and in `folo-node` (`updates`) the checks, approvals, the policy and the order ([ADR-0052](../decisions/ADR-0052-approving-and-ordering-updates.md), proposed), with their page in the UI. No public key is built in, so nodes refuse every update, and no release exists to update to. Steps 6 and 7's update matrix remain.

1. **Update service:**
   - install-type detection from the packaging marker
   - checks every 24 h with jitter, and on demand, against GitHub Releases (`folo-update.json`)
   - stable and beta channels
2. **Verification:** minisign signatures through `minisign-verify` against the public key built into FOLO, plus the SHA-256 from the manifest. There is no option to skip either. The manifest is signed too ([ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md)).

   Steps 1 and 2 are decided by `crates/folo-update`, without network I/O; the node fetches and schedules the checks. **Still to do:** the public key is built in once it exists.
3. **Approvals:**
   - the controller's update table for every node
   - policy: manual by default, automatic patches, maintenance windows
   - order enforcement: controller first when the protocol changes
   - admin scope required
4. **Apply** per [updates](../architecture/updates.md#apply-step-by-install-type):
   - **Windows installer:** detached silent run with `/UPDATE`
   - **Archives:** A/B version folders behind a launcher pointer
   - **AppImage:** atomic replacement, then re-launch
   - **deb, rpm, AUR, Docker:** notify only, with instructions
5. **Health and rollback:** report healthy within 120 s; archives roll back automatically; installers notify.
6. **Desktop app:** progress UI for the local node; the app updates through the same flow.
7. **Tests:**
   - valid, invalid and tampered signatures
   - each apply strategy in temporary folders
   - an end-to-end run against a fake release server
   - a dry-run update matrix in CI

**Done when:** update dry-runs pass for every install type and tampered artifacts are rejected.

## RB-18: Home Assistant readiness

**Goal:** everything a future Home Assistant integration needs, without the integration itself.
**Depends on:** RB-15, RB-16. Step 2 needs neither: the library follows the contract.
**Decided in:** [ADR-0022](../decisions/ADR-0022-home-assistant-integration-strategy.md) and [ADR-0042](../decisions/ADR-0042-python-client-library.md).

1. **API checks:** stable controller and zone ids; mDNS TXT `id` and `api`; full-state WebSocket push; the effect catalog with parameter schemas; approval-based pairing; scoped keys; OTA summary and release URL. Known gap: the planned restart button has no endpoint ([what the entities use](../specs/client-library.md#what-the-home-assistant-entities-use))
2. **Client library:** `python-folo`, async (aiohttp), typed, accepting an injected session, per its [specification](../specs/client-library.md):
   1. the package, the generated types and methods, the transport and the errors
   2. the live channel and the frames
3. **Publishing:** to PyPI from CI on tagged releases (OSI licence, public pipeline, versions matching tags), as part of [RB-23](m8-release.md#rb-23-release-pipeline).
4. **Tests:** against a fake controller, and against the controller in demo mode (until it has one, a node with a home of its own).

**Done when:** the client library is published and covers the entity model planned in [Home Assistant](../integrations/home-assistant.md#chosen-approach).
