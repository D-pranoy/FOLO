# Client API

Status: Draft · Implementation: Partial (the OpenAPI contract, generated TypeScript types and the conformance harness; the node serves the API, the live channel and the UI's files, and the library's routes; the other endpoints [before their run books](#before-their-run-books) answer `501`)

The controller's API for clients: the UI, the desktop app, the Android app later, the Home Assistant client library, and scripts. It is served on the controller's single port (default 8777). The machine-readable form is `specs/openapi.yaml` ([specifications](README.md)). How it is served before its later run books land is decided in [ADR-0035](../decisions/ADR-0035-serving-the-client-api.md).

## Conventions

- Base path `/api/v1`. JSON bodies; mutating requests must send `Content-Type: application/json`.
- **Authentication:**
  - `Authorization: Bearer <client key>` for programs.
  - A session cookie (HttpOnly, SameSite=Strict) after browser login.
  - Loopback requests need no key, when `Host`, and `Origin` if there is one, are loopback names.
  - Unauthenticated: `/api/v1/health`, static UI files and the pairing endpoints, which use their own proofs.
  - The [ingest endpoints](#ingest) take an ingest token and nothing else, from loopback too.
- **Scopes:** `control` (everyday use) and `admin` (configuration, pairing, packs, updates): [which requests need which](#scopes).
- **Errors:** `{"error": {"code": "<machine code>", "message": "<text>", "details": {...}}}` with an appropriate HTTP status. A method a path doesn't support gets 405 with an `Allow` header ([RFC 9110, section 15.5.6](https://www.rfc-editor.org/rfc/rfc9110#name-405-method-not-allowed)).
- **Ids in paths:** a path parameter (`{id}`, `{node}`, `{action}`) is 1–64 characters. (Ids in documents are different: an empty one, `.` or `..` gets a new id, so no item has one. A client that sends `.` or `..` in a path without removing it gets the answer for an id that isn't there, except that an item write refuses it as a bad body.) An empty one names no resource: an empty segment anywhere in a path (`/zones//identify`) gets 404 `not_found`, like any id that isn't there. A client that leaves the segment out sends a different path (`/zones/identify` is the zone `identify`, and `POST` to it is a 405).
- **Concurrency:** documents carry `revision` and `server_id`. Writers may send `If-Match: <revision>`; without it, the last writer wins, as today.
- **Body limit:** 1 MB by default; 10 MB for a pack install and 256 MB for a restore, which send `application/zip` ([library](#library)).
- **Caching:** API responses carry `Cache-Control: no-store`, and every response carries `X-Content-Type-Options: nosniff`.

### Request checks

Every request goes through these checks in order. The first that fails answers:

| Check | Fails with |
|---|---|
| The `Host` header names the node: a loopback name or, while remote access is on, one of `remote_access.allowed_hosts`, the computer's name, that name with `.local`, or a private address ([security](../architecture/security.md#rules)) | 403 `host_not_allowed` |
| An `Origin` header, when the request has one, names the node the same way, but a private address must be the request's own `Host`: requests from pages on other sites, `null` origins included, are refused ([security](../architecture/security.md#rules)). Under `/api/`, the FOLO app's pages are let through ([CORS](#cors)) | 403 `origin_not_allowed` |
| The client's address: loopback always; the private ranges only while remote access is on | 403 `client_not_allowed` |
| Authentication: loopback clients that use a loopback name, and the unauthenticated endpoints, need no key; every other request to `/api/` does. The live channel may send it [in its first message](#keys-and-sessions). | 401 `unauthorized`; 429 `too_many_attempts` |
| The key's [scope](#scopes) covers the request | 403 `insufficient_scope` |
| The resource exists | 404 `not_found` |
| The resource takes the method | 405 `method_not_allowed` |
| A mutating request sends `Content-Type: application/json`, with an empty body where it takes none; a pack install or a restore sends `application/zip` instead, which a page can't send without a preflight either | 415 `json_required` / `zip_required` |
| The body fits the limit | 413 `body_too_large` |

**Held light output:** while the [photosensitivity warning](#the-photosensitivity-warning) isn't answered, requests that light something get 409 `output_held`.

Routes that answer loopback clients only (`/system/status`, `/system/reload`, `/system/join`, `/system/leave`, `/system/join-request`, `/system/controllers/discover`, `/sources/handover`, `/ingest/local`) answer others with 403 `loopback_only`.

### CORS

Pages of the desktop and Android apps, at `http://tauri.localhost` and `tauri://localhost`, may call the API with a key ([security](../architecture/security.md#cors)):
- **A preflight** (`OPTIONS` with `Access-Control-Request-Method`) from one of them gets 204 once the `Host` and address checks pass. It allows `GET`, `POST`, `PUT` and `DELETE` with the headers `Authorization`, `Content-Type` and `If-Match`, for 10 minutes.
- **Every answer** to them, errors included, carries `Access-Control-Allow-Origin` with their origin and `Vary: Origin`, and lets them read `Retry-After` and `Content-Disposition`.
- **They always need a key,** from loopback too, except where nobody does. A session cookie doesn't count. The live channel takes the key in its [first message](#keys-and-sessions).

### Documents

The zones, show, providers and sources documents are read and written through their resources. Every write is clamped like any document ([configuration model](config-model.md#clamping-rules)):
- `PUT /show` replaces the whole document.
- `POST /zones` and `POST /providers` add an item. An id that is missing, empty or already taken gets a new one. The answer is 201 with the item as stored.
- A list that already holds as many items as its schema allows refuses another with 409 `list_full`.
- `PUT /zones/{id}`, `PUT /providers/{id}` and `PUT /sources/{id}` replace the item with that id, which keeps the id in the path. There is none: 404 `not_found`.
- `PUT` of a Hue instance with another `bridge_id` removes its keys: it has to be paired again. When they can't be removed, nothing is changed: 500 `internal`.
- A `POST` or `PUT` that links a zone (`hue_sync`) is an instruction to sync: the node does so by itself, without a preview. To sync only what a person was shown, use `link` of [`zone_sync`](../integrations/hue.md#implementation-notes).
- `POST` and `PUT` of a zone that newly links it (`hue_sync`) to a Hue area which another linked zone has: 409 `area_taken` ([Hue](../integrations/hue.md#implementation-notes)).
- `DELETE /zones/{id}` and `DELETE /providers/{id}` remove it (204), or answer 404 `not_found`.
- **`If-Match`** names the revision of the document the item is in, as `12` or `"12"`, at most 32 characters (a longer one matches no revision). When the document has moved on, the write is refused with 412 `revision_mismatch` and the current revision in `details.revision`.
- **The flash limiter of a zone** is never turned off by an oversight ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) D21 and D22, proposed). `PUT /zones/{id}` without a `true` or `false` in `flash_limiter.enabled` keeps the zone's own. One that turns a limiter off needs `If-Match` with the current revision, else it gets 412 `revision_mismatch` as well.
- A body that isn't JSON (only spaces, say) gets 400 `bad_body`; one with a [structural error](config-model.md#clamping-rules) gets 422 `structural_error`.
- Each write gives the document its next revision and sends `config_changed` on the [live channel](#live-websocket). When zones, the show or the sources change, the node sends its engine the new configuration ([control plane](../architecture/control-plane.md#supervision)).

### Before their run books

What arrives with a later run book answers 501 `not_implemented`, with that run book in `details.runbook` ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D2). No whole endpoint does any more; until then:
- `GET /system` reports `start_at_sign_in` as `false` (until [RB-19](../runbooks/m8-release.md#rb-19-desktop-app)), and the service's `installed` and `running` as whether this node was launched with `--service` (until [RB-20](../runbooks/m8-release.md#rb-20-windows-service-and-installer)).
- The node registers the Hyperion, WLED and Hue kinds. An instance of a kind that isn't registered (a node built for a test) reports `off` with "arrives with RB-NN", and its administration answers 501. A malformed administration body is `400 bad_body`; a device that refuses or doesn't answer is `502 provider_error`.

## Client access

Decided in [ADR-0044](../decisions/ADR-0044-client-access-in-detail.md). Built in [RB-15](../runbooks/m7-network.md#rb-15-client-access).

### Scopes

Loopback clients may do everything (in the controller-only build they need a key like any other, and an `admin` one for the [loopback only](#request-checks) routes; provisional, [ADR-0055](../decisions/ADR-0055-controller-image.md) D8). A key or a session with the `control` scope may make these requests; everything else needs `admin` and gets 403 `insufficient_scope` without it:
- every `GET`, except `/clients...`, `/ingest/tokens`, `/auth/requests`, `/sources/join-requests`, `/system/identity`, `/system/logs`, `/system/backup` and `/providers/{id}/admin/...`, and the [loopback only](#request-checks) ones
- `PUT /show`, `POST /show/reset` and `POST /scenes/{ref}/apply`
- `POST /zones/{id}/activate`, `/deactivate`, `/identify` and `/test`
- `PUT /zones/{id}` that leaves the zone's `targets`, `hue_sync` and `flash_limiter` as they are. While `hue_sync.mode` is `export` or `two_way`, it must leave the zone's `name`, `type` and `bounds` too: the node sends those to the Hue bridge by itself ([zone sync](../integrations/hue.md#zone-sync)). [ADR-0059](../decisions/ADR-0059-admin-for-what-a-zone-syncs-to-hue.md) (proposed) narrows [ADR-0044](../decisions/ADR-0044-client-access-in-detail.md) D3 with this.
- `POST /sources/{id}/media/control`
- `PUT` and `DELETE` of items in local packs
- `POST /auth/logout`

### Keys and sessions

- **`POST /clients`** with `{name, scope}` answers 201 with the client, its key and its [connect code](pairing-and-connect.md#client-connect-code), shown this once. Errors: 400 `bad_body`; 409 `list_full` with 256 clients; 409 `no_address`, as for [invites](#source-invites-and-joining); 409 `not_a_controller` on a source.
- **`DELETE /clients/{id}`** revokes the key at once: its sessions end, and its live connections close within a second. It answers after `clients.json` is on disk. Should that fail, it answers 500 `internal`, with the key revoked in the running node; asking again tries to save it, and answers 404 `not_found` once it has.
- **`POST /auth/login`** with `{key}` sets the session cookie `folo_session` and answers 204, or 401 `unauthorized`. **`POST /auth/logout`** ends the request's session and answers 204. Sessions end with their key, after 30 days without use, and when the node restarts. An answer to a session in use sets its cookie again, once a day.
- **A request that relies on a session** and has an `Origin` must come from the node's own origin, port included: 403 `origin_not_allowed`.
- **Wrong keys:** after 5 different ones from an address, its requests with a key get 429 `too_many_attempts` with `Retry-After`, 1 s at first and up to 60 s. In the controller-only build, a key that has worked from that address before goes on working (proposed, [ADR-0055](../decisions/ADR-0055-controller-image.md) D11).
- **The live channel** takes a key in its first message, `{"auth": {"key": ...}}`, when the request had neither a key nor a session. Without it within 5 s, or with a wrong key, the connection closes with status 1008. While 16 connections haven't sent theirs yet, another gets 503 `busy`.

### Approval requests

- **`POST /auth/requests`** with `{name, request_id}` waits for an admin and answers 200 with `{state, key}`: `approved` with the key, `rejected`, or `expired` after 3 minutes. Errors: 400 `bad_body`; 409 `request_pending` for an id that is waiting already; 429 `too_many_requests` with 16 waiting, 2 from the same address, or 8 over IPv6.
- **`GET /auth/requests`** lists the waiting ones, oldest first: `{id, name, address, expires, instance}`. `instance` names this one request: the client picks the `id`, which can come back with another request, and an `instance` never does, also after a restart.
- **`POST /auth/requests/{id}/approve`** with `{scope, instance}` (`scope` is `control` unless given) and **`/reject`** with `{instance}` answer 204, or 404 `not_found` when no request waits under the id. Both take an empty body. Approving answers 409 `list_full` with 256 clients.
- **Send the `instance` of the request the person saw.** When another one waits under its id, the decision gets 409 `request_replaced` and nothing is decided.
- **Without an `instance`**, as clients from before 1.14 send it, the decision goes to the request that waits under the id. An approval is refused with the same 409 when that id was used by an earlier request in the last 10 minutes (or when the node has seen too many requests to tell): the person may have seen that one. A rejection gives nobody a key, so it always goes through.

### Changing the system settings

`PUT /system` writes `remote_access` to `node.toml` and applies it as `folo reload` does, answering with the settings as they are now:
- `restart_required` lists the settings that wait for a restart, `remote_access.enabled` among them. It is ignored in a request.
- **`revision`** stands for `remote_access` as it is set. It isn't a count: the same setting has the same revision, also after a restart, and any other setting another one. It is ignored in a request's body. A change of it, by a request or a reload, sends `config_changed {document: system}` on the [live channel](#live-websocket).
- **`If-Match`** with that revision works as for the [documents](#documents): when the setting is another one by now, the write gets 412 `revision_mismatch` with the revision in `details.revision`, and changes nothing. Clients should send the revision their form was filled from.
- **Without `If-Match`** the last writer wins, with one exception: a request that would call off a switch-off that waits for its restart gets the same 412. Its sender may never have seen that remote access was switched off, and the network would stay open.
- An edit of `node.toml` counts from its reload on, for the revision too.
- When `node.toml`, `secrets.json` or a document can't be read or written, it answers 422 `reload_failed` and changes nothing: `node.toml` is put back.
- A value that a variable or a flag fixes gets 409 `overridden`, with the setting and what fixes it in `details`.
- An allowed host must be a name or an address, without a scheme or port: 400 `bad_body`.
- `start_at_sign_in` and `service` may differ from what `GET` gives only for loopback clients (403 `loopback_only`), and until [RB-19](../runbooks/m8-release.md#rb-19-desktop-app) and [RB-20](../runbooks/m8-release.md#rb-20-windows-service-and-installer) a change to them gets 501 `not_implemented`.

## Resources

| Path | Methods | Purpose |
|---|---|---|
| `/health` | GET | Liveness; no configuration revealed |
| `/info` | GET | Controller id, name, version, role, contract versions, capabilities |
| `/state` | GET | Everything a UI needs to start, in one call |
| `/zones`, `/zones/{id}` | GET, POST, PUT, DELETE | Zones with targets, surfaces and mappings |
| `/zones/{id}/activate`, `/deactivate` | POST | Zone activation, following the [activation rules](../architecture/spatial-model.md#zone-activation-rules) |
| `/zones/{id}/identify`, `/test` | POST | Identify a target; run test sweeps |
| `/show` | GET, PUT | Scenes per zone, master, background. A whole-document write keeps today's edit flow. |
| `/show/reset` | POST | Reset all: the default scene in every zone, or those listed ([applying](#applying-scenes-and-reset-all)) |
| `/scenes/{ref}/apply` | POST | Apply a scene to a zone, with role overrides ([applying](#applying-scenes-and-reset-all)) |
| `/effects` | GET | The effect catalog with parameter schemas |
| `/providers`, `/providers/{id}` | GET, POST, PUT, DELETE | Provider instances |
| `/providers/discover` | POST | Run discovery (mDNS, Hue discovery) |
| `/providers/{id}/admin/...` | GET, POST | Basic device administration ([ADR-0014](../decisions/ADR-0014-device-administration-scope.md)) |
| `/providers/hue/probe` | POST | Which Hue bridge answers at an address ([Hue pairing](#hue-pairing)) |
| `/providers/{id}/hue/pair` | POST | The link-button pairing flow, with progress ([Hue pairing](#hue-pairing)) |
| `/sources`, `/sources/{id}` | GET, PUT, DELETE | Sources, inputs, assignments, priorities |
| `/sources/{id}/inputs` | GET | Available inputs: outputs, inputs, apps currently playing audio, screens (listed by the source's capture agent; on Linux the one entry `portal`, of unknown size). The UI refreshes it every 5 s while the input editor is open. |
| `/sources/{id}/media` | GET | Now-playing state: off, unavailable, error, none, playing, paused or stopped; app, title, artist, album, art id, colours |
| `/sources/{id}/media/art` | GET | The current album art image. Clients add the art id to bust caches. |
| `/sources/{id}/media/control` | POST | `{"action": "play_pause" \| "next" \| "previous"}` on the source's shown media session |
| `/sources/invites`, `/sources/invites/{id}` | GET, POST, DELETE | List, create and cancel [invites](#source-invites-and-joining) |
| `/sources/handover` | POST | Hand this controller's sources over to another one ([switching roles](#switching-roles)); loopback only |
| `/sources/join-requests`, `/{id}/approve`, `/{id}/reject` | GET, POST | Join requests |
| `/library/packs`, `/library/packs/{pack}` | GET, POST (install), DELETE | Packs; export through `GET …/{pack}/export` ([library](#library)) |
| `/library/packs/{pack}/items/{type}/{item}` | GET, PUT, DELETE | A pack's item; writing and removing in local packs only |
| `/library/packs/{pack}/previews/{file}` | GET | A preview image of the pack |
| `/library/items` | GET | Every item of a type in the installed packs, for the gallery |
| `/clients`, `/clients/{id}` | GET, POST (issue key and connect code), DELETE (revoke) | Client keys |
| `/ingest/tokens`, `/ingest/tokens/{id}` | GET, POST, DELETE | [Ingest tokens](#external-surface-ingest) |
| `/updates` | GET | [Update status](#updates) for every node |
| `/updates/check` | POST | Check now, on every node |
| `/updates/approve` | POST | Approve several nodes, or all |
| `/updates/{node}/approve`, `/skip` | POST | Approve or skip a node's update |
| `/updates/policy` | GET, PUT | The update policy |
| `/system` | GET, PUT | Remote access, start at sign-in and service status (start at sign-in and service are loopback only) |
| `/system/flash-warning` | GET, POST | The photosensitivity warning's state, and [answering it](#the-photosensitivity-warning) |
| `/system/status` | GET | The node's status, `NodeStatus`, as `folo status --json` prints it ([control plane](../architecture/control-plane.md#status-and-health)); loopback only |
| `/system/join` | POST | Join a controller with an invite, as `folo join` does ([joining](#source-invites-and-joining)); loopback only |
| `/system/leave` | POST | Make a source a controller again ([switching roles](#switching-roles)); loopback only |
| `/system/join-request`, `/system/join-request/confirm` | GET, POST, DELETE | Ask a controller without an invite ([joining](#source-invites-and-joining)); loopback only |
| `/system/controllers/discover` | POST | Look for controllers to ask ([joining](#source-invites-and-joining)); loopback only |
| `/system/identity` | GET | What a source needs to ask this controller ([joining](#source-invites-and-joining)) |
| `/system/reload` | POST | Re-reads `node.toml` and the documents, as `folo reload` does, and lists what needs a restart; loopback only |
| `/system/logs` | GET | Log viewer |
| `/system/backup`, `/restore` | GET, POST | Backup and restore |
| `/auth/login`, `/auth/logout` | POST | Browser sessions |
| `/auth/requests` | GET, POST | [Approval-based client pairing](#approval-requests) (used by Home Assistant) |
| `/auth/requests/{id}/approve`, `/auth/requests/{id}/reject` | POST | Decide on a waiting request |

- **`/info`:** `name` is the computer's host name. `contracts` holds the client API's version, the newest source-link version the node speaks and the configuration's `schema_version`. `capabilities` lists the optional features the node has.
- **`/effects`:** the built-in effects as the contract lists them (`x-folo-effects` in the show schema), each `params_schema` with its references resolved so it stands alone ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D3).
- **`/system/logs`:** the newest `lines` records of the node's log (`folo.log` and its rotated files), oldest first. `source` is `folo-source` for the effect engine's records and `node` for the node's own; the levels `warning` and `critical` read `warn` and `error`.

### The photosensitivity warning

Decided in [ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) (proposed). A controller holds its light output until someone has answered the photosensitivity warning.

- **`GET /system/flash-warning`** answers a `FlashWarning`, which `/state` and the node's status hold too, as `flash_warning`:
  - `answered`: whether someone answered it
  - `held`: whether the light output waits for the answer. An unanswered warning doesn't always hold it: not in the demo, nor on a source.
  - `limiter`: whether the flash limiter was chosen for all zones, those added later included
  - `answered_at`: when it was answered last, in Unix seconds; 0 before that
- **`POST /system/flash-warning`** with `{limiter}`, which has no default, answers it, or changes the choice. It needs the `admin` [scope](#scopes). The answer is the `FlashWarning` as it is now.
  - `true` turns the limiter on in every zone, before the output is released, and in each zone added from then on, whatever its body says. An admin can turn it off again in a zone.
  - `false` leaves the limiter of every zone as it is.
  - Every client gets `config_changed` for `system`. When zones changed, they get it for `zones` too.
  - Errors: 400 `bad_body`; 409 `not_a_controller` on a source; 500 `internal` when the answer or the zones can't be saved. The output then stays as it was.
- **While it is held,** `POST /zones/{id}/identify` and `/test`, and the administration action `light_identify`, get 409 `output_held`. Nothing starts later by itself. Everything else works, and the `target:<id>` topics show what the lights would.

### Updates

Decided in [ADR-0052](../decisions/ADR-0052-approving-and-ordering-updates.md); how updates work is in [updates](../architecture/updates.md).

- **`GET /updates`** lists this node first, then the paired sources in the order of `sources.json`. A source has only its own row. For each node:
  - `current` is the version it runs, empty for a source that hasn't linked since the controller started. `available` is the version it may go to, empty when there is none, and `release_url` that release's page.
  - `state` is `idle`, `available`, `downloading` (with `progress`, 0 to 1), `ready` (downloaded and checked), `installing` or `failed`.
  - `approved` tells whether it was approved, by a person or by the automatic mode, and `waiting` what it waits for then: `controller` (which updates first), `window`, `offline` or nothing (empty). `skipped` tells whether the version was skipped.
  - `install_type` is the packaging's [marker](update-manifest.md#install-type-marker), empty without one or while unknown. `installs` tells whether the node installs its update itself once approved. It doesn't when a package or container manager does (`deb`, `rpm`, `aur`, `docker`), when it may not write to its own program files, or when its launcher didn't start it: clients then show `message`, which says how a person updates it, and offer no approval.
  - `message` is for a person: why an update failed, why the last check did, that the node takes no updates at all and why, or how to update it by hand. It may name folders, so a client without the `admin` scope gets only a note that there is one. `checked` is the time of the last check in Unix seconds, 0 for never.
- **`POST /updates/check`** starts a check on this node and every linked source and answers 202. The results show in `GET /updates`. A node checks at most once a minute.
- **`POST /updates/{node}/approve`** answers 202. The body may be left out, or name the version the client showed, `{"version": "1.2.0"}`.
  A controller whose own version counts as failed but runs all the same, after one slow start on an install that doesn't roll back, updates no source. An admin who sees that it works approves that version by naming it, `{"version": "<current>"}`, and the sources go on.
- **`POST /updates/approve`** with `{updates?: [{node, version}]}` approves several nodes, each with the version the client showed: a node whose update has changed since is refused, and the others aren't. Without `updates` it approves every node with an update that can be approved and was neither skipped nor has failed. It answers 202 with `{approved: [node], refused: [{node, code}]}`, where `code` is one of the errors below.
- **`POST /updates/{node}/skip`** answers 204. It also takes an approval back, and stops a download.
- **Errors of an approval:** 404 `not_found` for an unknown node, 409 `up_to_date` when it has no update, 409 `other_version` when its update isn't the named one (`details.version` has it), 409 `not_installable` when the node doesn't install updates itself, 409 `cuts_off_sources` when this controller's sources couldn't link to that version any more, 409 `notify_only` in the mode `notify`. Skipping gives 404, 409 `up_to_date`, and 409 `installing` when it is too late.
- **`PUT /updates/policy`** replaces the policy; what the body leaves out gets its default. 400 `bad_body` for anything the schema doesn't allow, a time zone this node doesn't know, or an enabled window that starts when it ends. `window.time_zone` is an IANA name such as `Europe/Paris`; empty means the controller's own time zone.
- On a source, everything but `GET /updates` and `POST /updates/check` gets 409 `not_a_controller`: its controller decides.
- Every change of a row is sent on the [live channel](#live-websocket) as an `event` with the kind `update`, the node's id, its `state` and while it downloads its `progress`. Clients read the rest from `GET /updates`.

### Hue pairing

`POST /providers/{id}/hue/pair` pairs the Hue instance `{id}` with the bridge in its settings. The answer is a `HuePairing`: `state` (`waiting`, `paired`, `failed` or `timeout`), a `message` for the person and, where they apply, fields for a program:
- `seconds_left`, while the link button is waited for
- `certificate_sha256`, when `failed` only because Signify didn't sign the bridge's certificate: its fingerprint (SHA-256, 64 lowercase hexadecimal digits), to confirm and send back
- `certificate_changed`, with `certificate_sha256`: `true` when FOLO trusted this bridge before, by another confirmed certificate or because an instance with its bridge id is paired already. That isn't the first meeting with an older bridge: something changed on it, or another device answers in its place. A client warns about it clearly and never confirms by itself.

A client never reads them out of the `message`, whose wording may change.

- The first request starts the pairing and the next ones follow it, so a client repeats the request (once a second is enough) while the state is `waiting`. The link button is waited for 30 s. An instance has one pairing at a time. It needs the `admin` [scope](#scopes).
- A result is kept for 10 s, so that every client following the pairing gets it. In that time a request without `certificate_sha256` is answered with it; after it, a request starts a new pairing.
- `{"address": "..."}` pairs with the bridge at that address (written as for a [probe](#hue-pairing)) in place of the stored one, which is replaced only once pairing has succeeded. A request with another address than the pairing under way, or the last result, starts a new one. An address that isn't one is `400 bad_body`. Until the bridge there is recognised, every failure has the message of a [probe](#hue-pairing), after at most 5 s, and the reason is only in the log at `debug`.
- Deleting the instance, or changing its settings, ends its pairing. A pairing is also given up after 90 s.
- A bridge whose certificate Signify didn't sign (older firmware, diyHue) is `failed` at first, with the certificate's SHA-256 fingerprint in `certificate_sha256` (and in the message). After the person confirms it, the request is sent with `{"certificate_sha256": "..."}` and pairing starts. The fingerprint is stored only together with the keys, once pairing has succeeded; until then the earlier pin and keys stay in use, and none of them is sent to this device. A new try after a timeout therefore sends the confirmed fingerprint again.
- The keys go to `secrets.json` and the instance connects with them. No answer and no log holds them.
- An unknown instance, or one of another kind, is `404`. In the source role it is `409 provider_disabled`. A body that isn't a `HuePairRequest` is `400 bad_body`.

**`POST /providers/hue/probe`** with `{address}` (a host, `host:port` or an IPv6 address, in brackets when it has a port; at most 255 characters, without a scheme or a path) asks the bridge there who it is, for a person who typed an address. It answers 200 with a `HueBridge`: `bridge_id`, `name`, `model`, the `address` as asked, and `signed`, whether its certificate chains to a Signify root.
- **It is a claim, not a proof.** The person confirms the bridge, the client creates the instance with that `bridge_id`, and pairing makes every [trust check](../integrations/hue.md#implementation-notes) again by itself. A probe stores nothing, pins nothing and sends no credentials.
- The node sends one fixed request, `GET https://<address>/api/config`, follows no redirect, and returns only the fields above. It needs the `admin` [scope](#scopes).
- An address that isn't one, or a body that isn't a `HueProbeRequest`, is `400 bad_body`. Anything else is `502 provider_error`, after at most 5 s. It always has the same message, whatever happened there: nothing, a refused connection, another device, a wrong answer or a bridge that FOLO can't use. So the endpoint tells no more about a network than whether a usable bridge answers. The reason is in the node's log at the `debug` level. Probes run one at a time. In the source role it is `409 provider_disabled`, and `501 not_implemented` in a node without the Hue kind.

### Zone activation

Decided in [ADR-0036](../decisions/ADR-0036-controller-output.md) D3 to D6, with the rules in the [spatial model](../architecture/spatial-model.md#zone-activation-rules). Both endpoints answer 200 with a `ZoneActivation`: the zone, whether it is **effectively** active now, and the active zones it conflicts with. `GET /zones/{id}` gives the stored document, whose `active` is the stored flag.
- **`POST /zones/{id}/activate`** activates the zone when none of its targets is driven by another active zone.
  - **With conflicts** and without `take_over`, the answer is `{active: false, conflicts: [...]}`, and nothing changes: the client asks the user, then sends the request again with `take_over: true`. A zone whose stored flag is true but that the conflict check suppressed gets the same answer, with the zone that holds its target as the conflict.
  - With `take_over: true`, the conflicting zones are deactivated entirely and the zone is activated.
  - Activating an effectively active zone answers `{active: true, conflicts: []}`.
- **`POST /zones/{id}/deactivate`** deactivates the zone and releases its targets that no other active zone drives. A zone the check had suppressed may become active by it.
- A change is a write of `active` to `zones.json`: it gives the document its next revision and sends `config_changed`. `POST` and `PUT` of a zone never refuse a conflict: the check decides which zone is effectively active.

### Library

Decided in [ADR-0038](../decisions/ADR-0038-content-library.md) D1 to D10; the format is the [pack format](pack-format.md). Pack ids (`author/name`) and item references (`author/pack:item`) are percent-encoded in paths: `/library/packs/folo%2Fcore`.

| Request | Answer | Errors |
|---|---|---|
| `GET /library/packs` | 200, a `PackInfo` per pack: the built-in packs first, then by id | |
| `POST /library/packs[?replace=true]` with a `.folopack` (`application/zip`, at most 10 MB) | 201, the installed pack's `PackInfo` | 422 `structural_error` (`details`: `path`, `reason`); 422 `incompatible` (its `folo` range); 422 `missing_dependency` (`details.requires`); 409 `reserved_id` (author `folo` or `local`); 409 `already_installed` (the same or a newer version is installed; `details`: `installed`, `offered`); 409 `library_full` (100 packs or 128 MB) |
| `GET /library/packs/{pack}` | 200, its manifest in the canonical form | 404 `not_found` |
| `DELETE /library/packs/{pack}` | 204 | 404 `not_found`; 409 `protected_pack` (a built-in pack or `local/my-presets`); 409 `required_by` (`details.packs`) |
| `GET /library/packs/{pack}/export` | 200, the canonical `.folopack` | 404 `not_found` |
| `GET /library/packs/{pack}/items/{type}/{item}` | 200, the item | 404 `not_found` |
| `PUT /library/packs/{pack}/items/{type}/{item}` | 200, the item as clamped and stored; its id is the one in the path. No `If-Match`: the last writer wins. | 404 `not_found` (no such pack); 409 `read_only_pack` (not a `local/*` pack); 409 `pack_unreadable` (the pack's folder failed its checks at start); 409 `id_taken` (the id is another type's item); 409 `list_full` (500 items, or 60 scenes in `local/my-presets`); 400 `bad_body`; 422 `structural_error` |
| `DELETE /library/packs/{pack}/items/{type}/{item}` | 204 | 404 `not_found`; 409 `read_only_pack` |
| `GET /library/packs/{pack}/previews/{file}` | 200, the image, with the sandboxing Content Security Policy album art has | 404 `not_found` |
| `GET /library/items?type=<type>` (default `scenes`) | 200, a `LibraryItem` per item: built-in packs first, then by pack id, each pack's items in its `contents` order | |

- An install, a removal, an item write and a restore each send `event {kind: library, id: <pack id>, state: installed | removed | changed | restored}` on the [live channel](#live-websocket) (`id` empty for a restore), so clients reload the gallery.
- Paths take pack ids and references percent-encoded; their length limits apply to the decoded text.
- **Details:** `missing_dependency` has `details.requires`, an object of pack id to the range that isn't met; `required_by` has `details.packs`, a list of pack ids; `incompatible` has `details.folo`, the range.
- **Other answers:** an item type in a path that isn't one of `palettes`, `reactions`, `looks`, `scenes`, `zone-templates` is 404 `not_found`; `type` in a query that isn't one, or `replace` that isn't `true` or `false`, is 400 `bad_query`; an install over 10 MB or an item over 1 MB is 413 `body_too_large`; an install that isn't `application/zip` is 415 `zip_required`.
- **Export** is sent as `attachment; filename="<author>-<name>.folopack"`.
- **The order of an install's checks:** the archive and the pack's structure (422 `structural_error`), then 409 `reserved_id`, 422 `incompatible`, 422 `missing_dependency`, 409 `already_installed` and 409 `library_full`.
- Scopes, from RB-15: installing, replacing and removing packs need `admin`; the rest need `control`.

### Applying scenes and Reset all

Decided in [ADR-0038](../decisions/ADR-0038-content-library.md) D11 to D21.

- **`POST /scenes/{ref}/apply`** with `{zone, roles, keep_changes}` copies the scene `ref` names into the zone:
  - `ref` is read, in this order, as a pack item (`author/pack:item`), a built-in id (`fx:*`, `genre:*`, through the alias table), a scene of the show by its id, or `local/my-presets:<id>` ([ADR-0038](../decisions/ADR-0038-content-library.md) D2).
  - **A scene of the show** only becomes the zone's active scene: nothing is copied; `roles` must be empty and `keep_changes` false, else 400 `bad_body`.
  - **A pack item** is copied into the zone's active scene in place when no other zone has that scene active, else into a new scene that becomes the zone's active one. Its roles are bound to the zone's surfaces as [ADR-0038](../decisions/ADR-0038-content-library.md) D12 says, and it carries `provenance {pack, version, item, hash}`.
  - `roles` names a surface for a role and remembers it for this scene and zone (`bindings` in the show); `""` returns the role to automatic.
  - `keep_changes: true` merges the scene into the zone's active scene, keeping what the user changed since it was applied.
  - The answer is 200 with a `SceneApplied`: the show as written and, for the zone, the scene it now has active, where each role went and the roles skipped. Errors: 400 `bad_body` (a field that isn't in the request, a wrong type, a `roles` surface the zone doesn't have, or `roles` or `keep_changes` on a scene of the show); 404 `not_found` (the scene or the zone; `details.what`); 409 `list_full` (256 scenes, or 256 `bindings`); 409 `no_base` (`keep_changes` on a scene with no base to merge against); 409 `no_surface` (no role of the scene could be bound to a surface of the zone, `details.zone` and `details.skipped`: nothing is written); 412 `revision_mismatch` with `If-Match`.
- **`POST /show/reset`** with `{zones}` (empty, or an empty body: every zone) applies the show's `default_scene` to each zone, as an apply without `roles`, and sets the `master` of the zone's surfaces to 1 and their `background` to `#000000`. An empty `default_scene`, or one that names nothing, applies `folo/core:default`. The answer is a `SceneApplied` with one result per zone; a zone that doesn't exist gets 404 `not_found`, and a zone where the default scene binds no role is left unchanged: its result has empty `roles` and the roles it skipped in `skipped`. When no zone binds, the answer is 409 `no_surface` and nothing changes.
- Both write the show once (`If-Match` names its revision), and Reset all then `zones.json` when a surface changed, with `config_changed` and the new configuration to the engine, as any [document](#documents) write.

### Backup and restore

Decided in [ADR-0038](../decisions/ADR-0038-content-library.md) D25 to D27. Both need `admin` from RB-15.
- **Sources in a backup:** a restore brings their settings back, not their access. A source keeps its key only when the same key is paired at that moment; any other comes back unpaired, with an empty `public_key`, until it gets a new invite. Sources paired since the backup was made aren't in it, and are unpaired. A restore whose files couldn't all be moved is finished at the node's next start; documents changed in between stay as they are, so an unpairing lasts, and with them the LED counts and the bases of scenes applied in between. Packs become the backup's. The node doesn't start while one of them can't be read.
- **`GET /system/backup`** answers a zip archive (`folo-backup-<UTC date and time>.zip`): `folo-backup.json` (a `BackupManifest`), `zones.json`, `show.json`, `providers.json`, `sources.json`, the installed and local packs under `library/` in their canonical form, the bases of applied scenes under `applied/`, and `led-counts.json` when the node has one ([ADR-0039](../decisions/ADR-0039-following-a-changed-led-count.md) D5). `secrets.json`, `clients.json`, `node.toml` and the built-in packs are never in it.
- **`POST /system/restore`** (`application/zip`, at most 256 MB) checks the whole archive first: at most 10,000 entries and 512 MB uncompressed, only the paths a backup holds, the manifest and its hashes, every document, and every pack as an install checks it, in the folder its `id` names ([ADR-0038](../decisions/ADR-0038-content-library.md) D27). A failure gets 422 `structural_error` (`details`: `path`, `reason`), or 422 `incompatible` for a newer `format` or `schema_version`, and changes nothing. Then the four documents, the installed and local packs, the bases and the LED counts (empty when the backup has none) become exactly the backup's, each document with its next revision and this node's `server_id`; secrets, clients, `node.toml` and the answer to the [photosensitivity warning](#the-photosensitivity-warning) stay. The flash limiter is the exception in the zones: one that is on now stays on, and a zone that isn't there now gets it when it was chosen for all zones. The answer is 204, after `config_changed` for each document and `event {kind: library, state: restored}`. While a restore, a handover or a [change of role](#switching-roles) runs, another gets 409 `switching`.

### Test patterns

`POST /zones/{id}/identify` and `/test` start a pattern on the zone's real lights and answer `202`. The body is a `TestRequest`: `pattern`, `target` (one of the zone's targets; empty means all of them) and `seconds` (1–60, default 5), after which the pattern ends by itself.

| Pattern | What the lights show |
|---|---|
| `identify` | White at 25%, pulsing between 0 and 25% at 1 Hz: a raised cosine, dark at the start of each second and at 25% halfway. `/identify` always runs this pattern and ignores `pattern`. |
| `sweep` | One element lit white at 25%, moving along the target's elements in their order: one pass in 2 s (element `⌊N · t / 2 s⌋` of `N` lights at `t` into the pass), repeating until `seconds` is over. The others are dark. |
| `left_right`, `front_back`, `floor_ceiling` | A plane passing through the zone's box along x, from +y to −y, or up z: one pass in 2 s, repeating until `seconds` is over. An element is white at 25% while the plane is within 5% of the box's size of it, and dark otherwise, so what a pass lights is where the elements are and not how they are wired. The plane starts and ends 5% outside the box, so every element is lit for the same time. Targets tested together (an empty `target`) share the pass. An element outside the box counts as at its nearest side; one without a position is dark. |
| `position` | Each element shows its position in the zone's box as red, green and blue: `(x + bx/2) / bx`, `(y + by/2) / by` and `z / bz`, each × 255. An element without a position (an unplaced path) is dark. |

- A pattern replaces what its targets show: the frames come in place of the projected ones, so they go through the adapters (the [flash limiter](../architecture/capabilities.md#flash-limiter) included) and appear on the `target:<id>` topics. A target running a pattern is driven, so it is started and released like one ([providers](../architecture/providers.md#lifecycle)).
- A new test on targets that already run one **replaces** it. A pattern ends early when another active zone comes to drive its target.
- A target that **another active zone drives** is refused with 409 `target_busy`, with the refused targets in `details.targets`, and nothing starts. "Drives" uses the [shared-target](../architecture/spatial-model.md#zone-activation-rules) rule: on the same provider instance, the same target id or overlapping addresses. The targets of an inactive zone can be tested.
- A zone or target that isn't there gets 404 `not_found`. A body that isn't a `TestRequest` (an unknown field, a pattern that isn't listed, `seconds` outside 1–60) gets 400 `bad_body`; an empty body takes the defaults.

### Providers

- **Discovery:** `POST /providers/discover` answers the devices every registered provider kind found, as a list of `DiscoveredDevice`s: empty until a provider arrives. It changes no configuration ([providers](../architecture/providers.md#describe-discover-and-administration)).
- **Administration:** `GET /providers/{id}/admin/{action}` reads, including what a `POST` to the action would change, and `POST` makes the change. An instance whose kind has no implementation yet gets 501 `not_implemented` naming its run book, an action the kind doesn't have gets 404 `not_found`, and a device that refuses or doesn't answer gets 502 `provider_error`. An instance that is disabled has no provider running and gets 409 `provider_disabled`; one that isn't in `providers.json` gets 404 `not_found`; a body the action can't take gets 400 `bad_body`. In the source role the controller's configuration is dormant ([control plane](../architecture/control-plane.md)): no provider runs, so administration answers 409 `provider_disabled` for every instance and test patterns 404 `not_found`.
- **States:** `ProviderStatus.state` here and `ProviderLive.state` on the live channel are two lists for one thing, mapped as in [providers](../architecture/providers.md#states): `stopped` is `off`, `connecting` is `disconnected`, `connected` and `error` are the same. A kind without an implementation is `stopped` here and `off` on the live channel, where its `message` says "arrives with RB-NN" (`ProviderStatus` has no message).

### Source invites and joining

- **`POST /sources/invites`** with `{uses, ttl_s}` (an empty body: one use, 600 s) answers 201 with `{id, code, expires}`. The `code` is a [source invite](pairing-and-connect.md#source-invite): treat it like a password. Errors: 400 `bad_body`; 409 `list_full` with 64 usable invites; 409 `no_address` while remote access is on and the computer has no name or address to give; 409 `not_a_controller` on a source.
- **`GET /sources/invites`** lists the invites that can still be used, `{id, uses, expires}` each, with the uses left. It never repeats a code.
- **`DELETE /sources/invites/{id}`** cancels one (204), or answers 404 `not_found`. Sources that used it already stay paired.
- **`DELETE /sources/{id}`** unpairs a source (204): its key is forgotten and its link ends at once. It answers after `sources.json` is on disk. Should that fail, it answers 500 `internal`, with the source unpaired in the running node, and so does every repetition until it is saved. 404 `not_found` then means that the disk doesn't have it either; 409 `not_paired` for `local`. A linked source is told first, for up to 2 s, and forgets the controller ([ADR-0056](../decisions/ADR-0056-role-switching.md) D7). One that isn't linked keeps its side and is refused until it gets a new invite. One it could still use lets it in again, so cancel that too.
- **`POST /system/join`** with `{code}` gives a source an invite to use, as `folo join` does; loopback only. It waits up to 10 s for the outcome and answers 200 with `{controller: {id, name}, state}`: `connected`, `rejected` (the invite was used, has expired or isn't known), or `connecting` while the source keeps trying. Errors: 400 `bad_body`; 400 `bad_invite`; 409 `not_a_source` on a controller, unless it is to [become a source](#switching-roles); 409 `already_paired` when the source has another owner.
- **`GET /sources/join-requests`** answers `{requests, limited_until?}`. Each request has its `id`, the source's `node`, the `verification_code`, `expires`, and whether it is `confirmed` at the source and `approved` here. `limited_until` is there while no more requests are taken; offer an invite then.
- **`POST /sources/join-requests/{id}/approve`** with `{verification_code}`, the code a person has compared (204). The source is paired once it has been confirmed there too. 409 `code_mismatch` when the request has another code. `.../reject` ends the request (204). Both answer 404 `not_found` when it has ended.
- **`GET /system/identity`** on a controller answers `{id, fingerprint, public_key, name, addresses}`: what a person at a source needs to ask it, or to compare ([ADR-0058](../decisions/ADR-0058-picking-a-controller-to-ask.md) D8). The addresses are those of an invite, and may be none. Admin scope; 409 `not_a_controller` on a source.
- **`POST /system/controllers/discover`** on a source looks for controllers over mDNS for 3 s and answers `{controllers, more}`; loopback only (ADR-0058). With `{id}`, a controller's node id, it takes only the answers for that one.
  - Each controller has its `id`, the `fingerprint` made from it, its `public_key`, `name`, `addresses` (1 to 64, in the order to try them), `more` when addresses that were claimed for it are left out, and `last_seen`, when it answered this search. There is one entry per key, at most 64. The list's `more` is true when the search was full, so that one may be missing.
  - **All of it is what the answers claim.** Names can be copied: show the fingerprint first and the name as what the controller calls itself, and prove nothing by the list. `name` is empty when it has none, when the answers for its key disagree, or when it looks like a fingerprint: say "no name".
  - Errors: 409 `not_a_source` on a controller; 400 `bad_body`; 409 `discovery_off` while `discovery.enabled` is off; 503 `discovery_failed` when mDNS doesn't start. An empty list isn't an error.
- **`/system/join-request`** is the source's side, loopback only ([ADR-0045](../decisions/ADR-0045-join-request-verification.md)):
  - `POST` with `{address, addresses?, public_key, name?}` asks a controller. `addresses` are up to 63 others where a search found it. **Always send them for a found controller,** as an empty list when there are none: the source then dials only what is on the LAN, goes on with the first address that proves the key, and keeps only that one. Leave them out for an address that a person typed: an IP address or another name is then dialled as it is, but a `.local` name is still held to the LAN, and its IP address is kept. It answers with `{controller, state, verification_code?, expires?, message?}`, after at most 10 s. `state` is `connecting`, `pending`, `confirmed`, `connected`, `rejected` or `failed`. 409 `already_paired` with a controller or a waiting invite, `request_open` while another request is open, `not_a_source` on a controller.
  - `GET` answers the same for the last request, and `DELETE` cancels it or clears a finished one; 404 `not_found` without one. 204 always means that the controller isn't kept. When it already is this source's owner, or is being stored, the answer is 409 `already_paired`: say so, and offer to release it.
  - `POST /system/join-request/confirm` with `{verification_code}` says that both screens show this code (204). 409 `code_mismatch`, or `not_pending` when it isn't waiting for that.
- **`public_key`** of a source is its pinned key: `PUT /sources/{id}` keeps the stored one.

### Switching roles

Decided in [ADR-0056](../decisions/ADR-0056-role-switching.md).

- **`POST /sources/handover`** with `{code}`, an invite of another controller with a use for each source, hands this controller's linked sources over to that one; loopback only. It answers 200 with `{sources: [{id, name, state, message?}]}` once each has moved or refused, after at most 20 s. `state` is `handed_over`, `offline`, `refused`, or `failed` when a source didn't answer in time and may have moved. A source that moved stays in `sources.json` without its key. Errors: 400 `bad_body`; 400 `bad_invite`, also for an invite of this controller; 409 `not_a_controller` on a source; 409 `switching` while another handover, a switch or a restore runs.
- **`POST /system/join`** with `{code, become_source: true}` makes a controller a source of the invite's controller; loopback only. The node pairs first, for up to 12 s, and changes nothing unless that worked: the answer is a `JoinResult` with `connected`, or `rejected` when the other controller refused. After `connected` it starts over as a source, which listens on loopback only. Errors as for a source, and 409 `overridden` (`details {setting, by}`) when a variable or a flag fixes the role; 409 `controller_only` in the controller-only build, which can't be a source; 409 `updating` while a new version is being installed or tried out; 409 `switching`; 504 `controller_unreachable` when the other controller didn't answer in time; 500 `internal` when the pairing or the role can't be written, with the node a controller still.
- **`POST /system/leave`** makes a source forget its controller and start over as a controller, with the configuration it had as one (204); loopback only. It doesn't wait for anything the controller has asked for. While a new version is being installed or tried out, the node starts over after that. Errors: 409 `not_a_source`; 409 `overridden`; 500 `internal`.
- **A source released by its controller** (`DELETE /sources/{id}`) that was a controller before becomes one again by itself.

### Requests to sources

The node answers `/sources/{id}/inputs`, `/media/art` and `/media/control` through the source's link, with `inputs.list`, `media.art` and `media.control` ([source link](source-link.md#controller--source-json-rpc-methods)). It answers `/media` from the source's latest `media` notification.
- The source `local` is the node's own effect engine while the node runs it. When `sources.json` doesn't list it, `GET /sources/local` gives its defaults and `PUT /sources/local` adds it.
- A paired source answers through its own link. Its screens come from its own capture agent.
- Any other id that `sources.json` doesn't list gets 404 `not_found`.
- A source that isn't linked gets 503 `source_offline`, as does `/media` before the source's first `media` notification. A source that doesn't answer within 5 s gets 504 `source_timeout`.
- When the source has no such art any more, `/media/art` gets 404 `not_available`; when no player took the action, `/media/control` gets 409 `not_available`.
- `/media/art` answers with the image's bytes and the content type the source gives, when that is PNG, JPEG, WebP, GIF or BMP, with a Content Security Policy that sandboxes it. Any other type gets 502 `source_error`.

## Live WebSocket

`GET /api/v1/live`, upgraded to a WebSocket. Authenticated by cookie or by a first `auth` message.

- **Client → server:** `{"subscribe": [...]}` and `unsubscribe`. Topics:

  | Topic | Sent as |
  |---|---|
  | `status` | `status` messages: every source's state, every zone and every provider |
  | `zone:<id>` | `status` messages: that zone (whether it is active, and its reactive state: ambient fade 0–1, seconds of silence) |
  | `input:<source>` | `status` messages: the source's input (meters, stats, current gain and auto gain) and its screen capture (state, rate, protected and HDR flags, black bars: never any pixels) |
  | `beat:<source>` | `status` messages: the source's beat (BPM, confidence, locked, phase, bar beat) |
  | `media:<source>` | `status` messages: the source's now playing |
  | `levels:<source>` | `levels` messages, one per surface of the source |
  | `spectrum:<source>` | signal frames: the source's [spectrum](source-link.md#signal-frames) |
  | `surface:<id>` | surface frames: the surface's pixels |
  | `target:<id>` | surface frames: the target's projected element colours after the ambient light and before the adapters (`rgb8`, one row of as many cells as the target has elements; the timestamp is the controller's clock, and a frame is sent when the colours change). When driven targets of two provider instances have the same id, the topic shows the one of the zone that comes first in `zones.json` |

- **Server → client:**
  - JSON messages: `status`, `levels`, `config_changed {document, revision}`, `event` (job progress, update states), and `subscribed`, which acknowledges a subscription and gives each binary topic its frame index.
  - Binary frames for pixel data and the spectrum, in the [source link's](source-link.md) frame formats: pixel data as surface frames (`FOLS`) and the spectrum as signal frames (`FOLG`, band levels in dB). The surface or signal index in a frame is the one `subscribed` gave its topic.
- **Envelope:** every JSON message from the server is `{"type": "<type>", "data": {...}}`. Client messages are `{"subscribe": [topics]}`, `{"unsubscribe": [topics]}` and `{"auth": {"key": "<client key>"}}`.
- **Rate:** about 30 Hz per client by default. Under backpressure the newest data wins.

### Topics and delivery

Decided in [ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D4 and D5:
- **A `status` message** holds what its client subscribed to, among the topics sent as `status` messages. A client subscribed to none of them gets no `status` messages. A source's `state` is `connected` while it is linked, `connecting` while it starts or links again, `offline` otherwise, and `pending` while its join request waits, before it is in `sources.json`.
- **`levels` messages** name their surface, so layers with the same id on two surfaces stay apart.
- **`config_changed` and `event`** go to every client, subscribed or not. The document `system` stands for the [remote access setting](#changing-the-system-settings), whose revision it carries, and for the answer to the [photosensitivity warning](#the-photosensitivity-warning), which leaves that revision as it is.
- **Several sources for one surface:** `surface:<id>` shows the first linked source that sends it, the node's own engine first, then the order of `sources.json` ([ADR-0043](../decisions/ADR-0043-messages-over-the-source-link.md) D6).
- **Names that don't exist yet:** a topic may name a source, zone, surface or target that doesn't exist. It is acknowledged, and its data flows once there is some. `surface:<id>` names the first surface with that id in `zones.json`'s order.
- **Updates:** each client gets at most 30 updates a second. Each update carries what changed since the last one: one `status` message, one `levels` message per surface and one frame per binary topic, each with the newest data. `config_changed` carries each document's newest revision, and `event` each job's newest state, so nothing queues up for a slow client.
- **Frames** go to clients as their source sent them, with the index their topic has on that connection and without LZ4.
- **`subscribed`** answers each `subscribe` with the topics it added, and the index of each binary topic: the lowest the connection isn't using. `unsubscribe` gets no answer.
- **Limits:** a connection holds at most 64 topics; those past the limit are left out of `subscribed`. A client message that isn't a `subscribe`, `unsubscribe` or `auth` message closes the connection with status 1008. A loopback client's `auth` message changes nothing.
- **Signals the node asks for:** the node asks a source for its spectrum, beat and levels only while a client subscribes to them ([control plane](../architecture/control-plane.md#supervision)).

## UI files

The node serves the UI's files outside `/api/`, with no key ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D7):
- `GET /` serves `index.html`. Every other path serves the file at that path in the UI's build, or gets 404.
- Each node build embeds the UI's build (`ui/dist`). A build without it answers `/` with a page that says so.
- **Caching:** files under `assets/`, named by their content hash, carry `Cache-Control: public, max-age=31536000, immutable`; every other file is `no-store`.
- **Content Security Policy:** every UI file carries the policy in [security](../architecture/security.md#rules).

## Ingest

| Endpoint | Purpose |
|---|---|
| `GET /api/v1/ingest/surfaces` (WebSocket) | Programs outside FOLO stream surface frames to the controller with an ingest token ([below](#external-surface-ingest)) |
| `GET /api/v1/ingest/local` (WebSocket) | The same on a source, for programs on its own machine ([source link](source-link.md#local-ingest)) |
| `GET /api/v1/capture-link` (WebSocket) | The node's own capture agent, on loopback only, with its launch token in the handshake ([source link](source-link.md#the-capture-link)). No key; the Host, Origin and client-address checks apply before the upgrade, and other machines get 403 `loopback_only`. Served by the node from [RB-14](../runbooks/m6-screen.md) step 6. |
| `GET /api/v1/source-link` (WebSocket) | Source nodes ([source link](source-link.md)). The `local` purpose is taken from loopback clients only; other machines come in with the Noise handshake, on a controller with remote access on. On a source they get 403 `not_a_controller`, and 503 `busy` while 16 others, or 4 from the same address, are in the handshake. |

### External surface ingest

Decided in [ADR-0050](../decisions/ADR-0050-external-surface-ingest.md).

**Tokens** (`admin`):
- **`POST /ingest/tokens`** answers 201 with `{info, token}`. The token (`folo_i_...`) is shown this once.
  - On a controller the body is `{name, surfaces}`, with 1 to 16 surfaces as `{zone, surface}` ids. A surface of the same id in another zone isn't meant. The token's id is added at the end of each surface's `sources`: it is the source id to move in the priority list. On a surface with `blend_sources` every active source shows, whatever its place. Errors: 400 `bad_body`; 404 `not_found` with `details.what` `surface`; 409 `list_full` with 64 tokens, or 32 sources on a surface.
  - On a source the body is `{name}`, for [local ingest](source-link.md#local-ingest).
- **`GET /ingest/tokens`** lists them: `{id, name, kind, surfaces, created, last_used, connected}`. `kind` is `surfaces` or `local`. Each of the `surfaces` is `{zone, surface, exists}`: one that was renamed, moved or deleted has `exists` false, and the token reaches nothing there.
- **`DELETE /ingest/tokens/{id}`** revokes one (204): its connection ends at once, and its id leaves the surfaces' `sources`. It answers after `clients.json` is on disk, as for client keys. 404 `not_found` when there is none.

**Connecting:** a WebSocket upgrade with `Authorization: Bearer <ingest token>`. Errors before the upgrade: 403 `not_a_controller` on a source; 401 `unauthorized` without a token that counts; 429 `too_many_attempts`, as for [wrong keys](#keys-and-sessions); 400 `websocket_required`. A second connection with the same token closes the first.

**Node → program:** one kind of message, `{"type": "surfaces", "data": {...}}`, sent first and whenever something in it changes:

| Field | Meaning |
|---|---|
| `surfaces[]` | `{index, zone, id, width, height, active}` for each of the token's surfaces that exists (without `zone` on a source). `index` is the one to put in frames and stays the same. `width` and `height` are the size frames must have. `active` tells whether the surface's zone is. |
| `stale_ms` | A surface without a new frame for this long goes to its next source (500) |
| `max_fps` | More frames a second for a surface than this gain nothing (60) |

**Program → node:** each binary message is one [surface frame](source-link.md#surface-frames), without a type byte.
- **Refused, and the connection closed:** anything but a version 1 frame with exactly the key frame flag, zeros in the reserved fields, a payload of the size its header gives, and an index of the token. LZ4, signal frames and text messages are refused too.
- **Dropped:** a frame of another size than the surface's. The node sends `surfaces` again, at most once a second.
- **Newest wins.** Give each surface growing sequence numbers. They may start over with each connection.
- The node applies the surface's `master`, so send full brightness. The program counts as active while it sends, however dark its frames are: stop sending to give the surface back.

**Limits:** 110,620 bytes a message; 120 messages a second for each surface of the token, with up to 10 s' worth saved up. The count is the token's, across connections, and connecting counts as 60 messages. The node pings every 10 s and closes a connection that is silent for 30 s.

**Close codes:** 1008 when the token was revoked, another connection took over, a message was refused or the program sent too fast (the reason says which; don't reconnect by itself), 1009 for a message that is too large, 1001 when the node stops.
