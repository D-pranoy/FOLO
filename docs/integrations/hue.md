# Philips Hue

Status: Accepted · Implementation: Partial (RB-13 steps 1–10: the provider, the node's automatic zone sync and the [screens](#screens); the live verification isn't finished)

Decided in [ADR-0013](../decisions/ADR-0013-hue-provider-and-zone-sync.md). Administration scope is in [ADR-0014](../decisions/ADR-0014-device-administration-scope.md).

## How Hue reaches the lights

1. **Client → Bridge, setup over HTTPS:** discovery, pairing, and the CLIP v2 REST API for resources and entertainment configurations.
2. **Client → Bridge, live frames:** DTLS 1.2 over UDP port 2100 (the Entertainment API).
3. **Bridge → lights over Zigbee:** standard lighting clusters for normal control. Entertainment uses Signify's undocumented, encrypted Zigbee messages. FOLO never touches this layer.

FOLO implements layers 1 and 2. Hue Sync and other apps use the same API.

## Protocol facts

Sources: the Hyperion.NG, diyHue, Q42.HueApi, aiohue and hue-entertainment-pykit source code; music-assistant/hue-entertainment; iotech.blog. Signify's official entertainment documentation needs a developer login.

| Step | Detail |
|---|---|
| Discovery | mDNS `_hue._tcp.local.` (most reliable), fallback `https://discovery.meethue.com/`, manual IP |
| Verify | Unauthenticated `GET /api/config` returns `bridgeid`, `modelid` (BSB002 square v2, BSB003 Bridge Pro), `swversion` and `apiversion`. Entertainment needs `apiversion` ≥ 1.22. |
| TLS | Certificates chain to Signify roots: "root-bridge" (valid 2017–2038) and "Hue Root CA 01" (valid 2025–2050, Bridge Pro). The certificate CN is the bridge id. Connect by IP, so verify the chain and require CN = bridge id (case-insensitive) instead of the hostname. |
| Pairing | After the link button is pressed: `POST /api {"devicetype":"folo#<host>","generateclientkey":true}` returns `username` (the app key) and `clientkey` (16 bytes, hex). Error 101 means the button wasn't pressed. `devicetype` is limited to 20 characters for the app part and 19 for the device part. |
| PSK identity | `GET /auth/v1` with the `hue-application-key` header returns a `hue-application-id` header. Use it as the DTLS PSK identity (fall back to the username), and use it to recognise our own stream in `active_streamer`. |
| Areas | `GET /clip/v2/resource/entertainment_configuration` lists configurations: `metadata.name`, `configuration_type` (screen, monitor, music, 3dspace, other), `status`, `active_streamer`, `channels[{channel_id, position{x,y,z}, members[{service, index}]}]`, `locations.service_locations[{service, positions[1–2], equalization_factor}]` |
| Start | `PUT …/entertainment_configuration/<id> {"action":"start"}`, retried 3 times 500 ms apart. Starting doesn't change an active stream's owner; taking over means stop, then start. |
| DTLS | DTLS 1.2, PSK, `TLS_PSK_WITH_AES_128_GCM_SHA256`, key = the hex-decoded clientkey. Hand-shake immediately after start. Retransmit timers 600–1000 ms, up to 5 attempts. Send close_notify before stop. |
| Packets (v2) | `"HueStream"` · `02 00` · sequence · `00 00` · colour space (`00` RGB, `01` xy+brightness) · `00` · the area UUID as 36 lowercase ASCII characters · up to **20** records of `channel_id (u8), R, G, B (u16 big-endian each)` |
| Encoding | 8-bit to 16-bit by byte duplication (255 → 0xFFFF). **Every packet carries every channel** (diyHue loses sync otherwise). The sequence increments modulo 256. |
| Timing | Send at about 50 Hz; the bridge drives lights at about 25 Hz. The stream closes after **10 s without data**, so resend the last frame at least every 5 s while idle. |
| Stop | close_notify, then `PUT {"action":"stop"}` (retried) |
| Limits | One active entertainment stream per bridge. The Hue app allows about 10 lights per area. REST is limited to roughly 10 light commands/s and 3 concurrent requests; 429 means back off. |

**Unresolved differences between implementations:**
- the PSK identity: Q42 and diyHue use the username; Hyperion and pykit use the application id
- the meaning of byte 15

FOLO uses the application id with a username fallback, and the framing above, which every implementation accepts.

## Entertainment configuration CRUD

Confirmed in Q42.HueApi's client and tests:
- **Create:** `POST /clip/v2/resource/entertainment_configuration` with `metadata.name`, `configuration_type` and `locations.service_locations` (entertainment service id, 1–2 positions, optional `equalization_factor`). The bridge derives the channels.
- **Update:** `PUT` with new positions; the channels change accordingly.
- **Delete:** `DELETE`.

## FOLO provider design

- **Targets:**
  - A single-channel light becomes a **point** target at its channel position.
  - A gradient light becomes a **line** target with one element per channel, ordered by member index.
  - Mapping is strictly by `channel_id`, never by array position.
- **Colour:** FOLO sends RGB after its own adapters (gamma, calibration, flash limiter). The bridge handles gamut mapping.
- **DTLS:** the `openssl` crate (DTLS client, PSK client callback), with OpenSSL vendored on Windows. Fallback: the pure-Rust `rtc-dtls`.
- **Sessions:**
  - If another app owns the active stream, the UI shows "in use by another app" and offers **take over**. FOLO never takes over automatically.
  - On errors, FOLO tears down, backs off and starts again.

## Managed entertainment configurations

FOLO may run several zones with Hue lights at once, but a bridge allows only one active stream.

- For each bridge, FOLO maintains **one managed entertainment configuration** named `FOLO`, holding the Hue lights of every currently active FOLO zone. FOLO does its own projection, so the positions stored in it don't affect FOLO's output.
- The configuration is recreated when the set of active zones on that bridge changes. This briefly stops and restarts the stream.
- Hue's per-configuration channel limit applies. FOLO warns before a zone activation would exceed it.
- A per-bridge setting can switch to streaming to the **linked** Hue area of the single active zone instead. Then only one FOLO zone per bridge can be active.

## Zone sync

Each FOLO zone with Hue lights has a sync mode:

| Mode | Behaviour |
|---|---|
| Off | No link |
| Import from Hue | A Hue area becomes or refreshes a FOLO zone: lights become targets at converted positions; the zone type comes from `configuration_type` |
| Export to Hue | The FOLO zone's Hue lights become a Hue area that FOLO creates or updates |
| Two-way (default for linked zones) | Changes on either side are applied to the other. Conflicts ask the user. Hue's changes are detected through the bridge's event stream. |

- **Types map** as follows: screen/monitor ↔ TV/Screen; music ↔ Music; 3dspace ↔ Room; other ↔ Custom or Desk.
- **Positions** convert between metres and Hue's [-1, 1] with the zone bounds ([spatial model](../architecture/spatial-model.md#coordinate-conversion-with-hue)). Gradient lights use 1–2 positions.
- **Only Hue lights sync.** Other targets in the zone stay FOLO-only.
- **Who can change the bridge this way.** In `export` and `two_way`, an edit of the zone's name, type or bounds reaches the bridge, so it needs an `admin` key, as the sync mode and the targets do ([scopes](../specs/client-api.md#scopes), [ADR-0059](../decisions/ADR-0059-admin-for-what-a-zone-syncs-to-hue.md), proposed). A `control` key keeps the zone's everyday settings. In `import` nothing is written to the bridge, so a `control` key may still edit them.

## Basic administration

- bridge information and link-button pairing
- light list (rename, identify)
- read-only rooms and zones
- entertainment configuration create, edit and delete, and sync
- bridge update status
- the "in use by another app" view

Scenes, automations and accessories stay in the Hue app.

## Screens

The pairing wizard opens from **Devices**, and a zone's Hue sync is set in the zone editor. Both use the endpoints below and nothing else ([client API](../specs/client-api.md#hue-pairing)).

- **Pairing**, one decision per screen ([wizards](../architecture/ui.md#wizards)):
  1. **Find the bridge:** search (`/providers/discover`), or type its address. The node then asks that address which bridge it is (`/providers/hue/probe`) and the person confirms its name and id, because what an address says of itself is only a claim. Choosing a bridge adds its instance; one that is already added is used again. When it was found at another address, the instance keeps its old one until pairing at the new one (`address` in the request) has succeeded: "Don't pair" or a failure changes nothing. Leaving the wizard while the button is waited for doesn't stop the node: pressed within those 30 s, it still pairs.
  2. **Press the link button:** the request is repeated once a second, with the seconds the node says are left (`seconds_left`).
     - **An unsigned certificate** gets its own screen with the fingerprint (`certificate_sha256`). The screen names the bridge, its address and its id, says what to compare and where, and takes the last four characters typed as the confirmation. No button that pairs stands where Start was. The confirmed fingerprint is sent **once**: a repeated request that carries it would start a new pairing.
     - **A changed certificate** (`certificate_changed`) has a warning of its own: FOLO trusted this bridge with another certificate before, so this is not the normal case of an older bridge.
     - **Trying again** after a timeout or a failure waits until the node has let go of the last result (10 s).
  3. **Ready**, or **in use by another app** with the areas it streams to. Taking over is a separate button that states what stops and asks for a confirmation (`entertainment_take_over`, [ADR-0013](../decisions/ADR-0013-hue-provider-and-zone-sync.md) D5).

  Leaving the wizard keeps the instance: its **Pair** button on the Devices page opens the wizard at step 2.
- **Zone sync** in the zone editor:
  - A mode other than Off leads through the area (an area another linked zone syncs can't be chosen; an export can make a new one) and a **preview** (`zone_sync` with `dry_run`), which lists what changes in the zone and on the bridge. Only its button links the zone and runs the sync.
  - **Nothing is written that the preview didn't show.** For an area that exists it lists the new name and type and every light added, removed or moved, which an `import` dry run of the area gives. Any changed choice throws the preview away, one still loading too. The write carries the preview's `seen` as `if_seen`, and turning sync on sends the mode and the area as its `link`. When the node answers `409 changed`, a new preview is shown.
  - **Conflicts** come before the preview: each shows both sides, and nothing is chosen in advance. Once each has a side, the preview is asked for again with the `resolutions`. The node reports only the unsettled ones, so the screen keeps those already settled beside new ones.
  - A linked zone is checked with a dry run by `zone_id` when its editor opens, so conflicts found by the node's own sync are shown there. Zones that share one area aren't checked or synced: each says which other zone it is, and offers Off.
  - When the first sync fails, the zone stays linked, and "Try again" leads through a new preview. The node doesn't repeat a failed creation of an area by itself.
  - Changing the mode or the area of a linked zone means switching it off first. A write that links a zone again makes the node forget the zone's old `base` first, so the preview, which has none, is of the same merge.
  - Off keeps the area on the bridge and its id in the zone.

## Implementation notes

What `crates/folo-provider-hue` does, where this page leaves a choice.

- **Requests.** The bridge client follows no redirect and obeys a `429`'s `Retry-After` for at most 10 s: both come from whatever answers at the address. An answer longer than 8 MiB is refused for the same reason, and one of `/api/config` longer than 64 KiB.
- **Pieces.** `HueKind` is the kind a node registers; `HueProvider` is an instance. Outside the provider traits the crate offers `bridge::probe` (ask an address who it is, and whether its certificate is believed) and `pairing::pair` (the link-button flow). Their results belong to the node: the credentials go to the secrets store (`app_key` and `client_key`; the application id is read from `/auth/v1` at every connection and isn't stored), with the certificate they were given under, `certificate_sha256`, when Signify didn't sign it. The node keeps them in `secrets.json` (`providers.<id>`) and, in the same write, the confirmed certificate in `pinned_certificates` (by lowercase bridge id), which only tells a later pairing what was confirmed before (`HueOptions::pins`, `SecretsPins` in `folo-node`); [`POST /providers/{id}/hue/pair`](../specs/client-api.md#hue-pairing) writes them (`ProviderKind::pair`, `folo-node/src/pairing.rs`).
- **Trust.**
  - The REST client is `reqwest` over rustls (ring) with a verifier of our own ([ADR-0013](../decisions/ADR-0013-hue-provider-and-zone-sync.md) D3): the chain is checked with OpenSSL against the bundled Signify roots and the common name against the bridge id, the handshake signatures by rustls.
  - The roots are `root-bridge` (fingerprint `F0:BD:8E:65:…:8A:CF`) and `Hue Root CA 01` (`D8:B8:94:48:…:28:B8`), in `src/signify_roots.pem`, and a test pins their SHA-256 fingerprints.
  - A bridge whose certificate is named for it but doesn't chain to a Signify root (older firmware) is offered for confirmation with its fingerprint. The name check still applies after the person confirms. A certificate for another name is never offered.
  - **Keys belong to a certificate.** An instance believes a certificate without a Signify chain only when its own keys were given under it (`certificate_sha256` beside them), never because it is pinned for the bridge. So a stored key can't reach a bridge with another certificate, whichever instance holds it.
  - **Accepting a certificate is a new pairing.** Until it has succeeded nothing is stored: a button nobody pressed, a failure or a cancelled pairing leaves the old pin and keys as they were, and the instance stays away from the new device. When it succeeds, the pin and the instance's keys are replaced in one write of `secrets.json`, and the same write drops the keys of **every other instance with that bridge id** that were given under another certificate: they belong to a bridge that isn't there any more, and those instances have to be paired again. The keys also name their bridge (`bridge_id`), and an instance whose settings name another one, after a restore or a changed file, doesn't use them. A `PUT` that changes the bridge id removes them first. Pairing itself sends no stored secret, only the new key it was just given.
  - Keys of an unsigned bridge that were stored before they named their certificate aren't used. The instance's message, the Devices page and the log then say "Pair this bridge again" and how; the old pin still matches, so only the button is needed.
- **Failed trust.** A certificate that isn't believed is `Refused` (not `Unreachable`), so the instance shows a stable error instead of retrying as if the bridge were down. The chain check uses the intermediates the bridge sends. A pinned bridge that later presents a Signify chain is believed by the chain.
- **Checks.** A bridge is used when its `modelid` is `BSB002` or `BSB003` and its `apiversion` is 1.22 or later.
- **Typed addresses.** `ProviderKind::probe` (`HueKind`, over `bridge::probe`) answers which bridge is at an address. It applies the checks below (model, `apiversion`), takes only an id of 16 hexadecimal digits, and refuses a certificate that isn't named for that id. A certificate that is, but that Signify didn't sign, is answered with `signed` false; it is confirmed while pairing, not here. The id is a claim: an unsigned certificate can carry any name, and even a signed one only proves that a genuine bridge answers, not that it is the person's. So `probe` neither reads nor writes pins, and pairing probes and judges the bridge again against the id in the instance's settings. The whole probe has the time of one request (5 s, waits for a `429` included), and every failure has the same message; the reason goes to the log at `debug`.
- **Discovery.** mDNS first; Signify's service only when mDNS finds nothing; the manual address goes through `probe`. Tests inject the discovery URL and its root, so none reaches the internet.
- **Targets.** One target per light that can stream (an entertainment service that renders). Its id is the service id, so it is the same in every area and fits a zone target's id (up to 64 characters). Its elements are the service's `segments`, else the most channels any area gives it, else one. Its address is a channel number per element, counted over the bridge's lights in id order, so two lights never share one; it isn't the channel number in any area. Targets declare RGB, streaming and `max_rate_hz` 50. `latency_ms` is left at 0 until live verification measures it. Layouts are not offered: positions arrive with zone sync.
- **Streaming.**
  - The stream begins with the first target started and ends with the last released: `close_notify`, then the configuration's `stop`.
  - A packet holds every channel of the configuration, mapped by `channel_id`. A channel of a light no started target drives is black. Where a configuration gives a light other than as many channels as it has elements, each channel shows the element at the same place along the light. More than 20 channels are refused.
  - A stream that fails (`Unreachable`) is closed, and the configuration is stopped when the connection is back.
- **Giving the lights back.**
  - A bridge puts an area's lights back to their state from before the stream, some time after the stop. Live verification (RB-13 step 11) found lights left at their streamed colours after the managed area had been rebuilt mid-stream. The explanation that fits what was seen: a start that follows a stop at once cancels the bridge's restore for every light, and the streamed colours then count as the state to go back to.
  - So `src/restore.rs` reads each light's state before it is first streamed to. When a stream started within five seconds of the last one's stop, counted from when the bridge confirmed it (a rebuild, one zone after another, a reconnect), FOLO puts the state back itself with a `light` request: for a light that left, once the new stream runs, and for the others one second after the final stop. A stream without such a restart is left to the bridge, and nothing is put back while any area streams, so another app's lights are left alone.
  - Kept are on or off, brightness, and the colour temperature, colour or gradient points. A running effect isn't brought back, and a light that was off is only switched off. The states are in memory only: after a crash, or when the bridge can't be reached for longer than those five seconds, they are forgotten.
- **Managed mode** (the default).
  - The managed configuration is the one FOLO created, of type `other` and named `FOLO`. The node remembers its id for each bridge in `hue-areas.json` in its data folder, and takes a configuration for its own only when it has that id and is still named `FOLO`. A configuration that is only named `FOLO` is a person's: it is never edited, and linked mode and zone sync treat it like any other. When the id is lost or missing (a new data folder, a deleted or damaged file, a restored backup), or a person renamed the configuration, FOLO creates a new one and leaves the old one for the person to delete. It is created when missing and updated (`PUT` of its service locations) when the started lights differ from its own, with the stream closed and stopped first. It isn't deleted.
  - It is rebuilt at the next send, so activating a zone rebuilds once, not once per light. A release shows within the keepalive.
  - Ownership and the channel limit are checked at `start`: a light that would take the set past 20 channels is refused (`Refused`, naming the number), and the others run. The `lights` read gives each light's `channels` and the `channel_limit`, so a client can warn before activating a zone.
- **Linked mode.** The stream goes to the bridge's own configuration (never the managed one) that holds every started light, the one with the fewest others first; starting a light that the running configuration lacks switches to one that holds all of them. When none does, the light is refused. FOLO changes nothing in a linked configuration.
- **DTLS retransmits.** The `openssl` crate has no datagram socket BIO, so OpenSSL's own retransmit timers don't run. A handshake that gets no answer within a random 600–1000 ms starts over on the same socket, up to five times.
- **Ownership.** `start` reads the configurations first. A stream of another application anywhere on the bridge (`active_streamer` is not our application id) is reported as "in use by another app" and nothing is touched. A stream of ours left behind is stopped and started again. Taking over is the administration action `entertainment_take_over`, and only when asked. Every other stop FOLO sends (a release, a failed handshake, the cleanup after a lost stream) first reads the configuration and stops it only if our application id is the streamer, so another app's stream is never ended by accident.
- **Administration.** The actions of the provider's `admin` entry point. A read says what a change would change ([ADR-0014](../decisions/ADR-0014-device-administration-scope.md) D3); the names are flat, without slashes.

  | Action | Read | Change |
  |---|---|---|
  | `bridge` | model, versions, address | |
  | `lights` | the lights, whether gradient and whether they can stream | |
  | `light_rename` `{id, name}` | the rename | renames the light's device |
  | `light_identify` `{id}` | what would blink | makes it blink |
  | `rooms` | rooms and zones with their lights | |
  | `entertainment` | the configurations and `in_use_by_another_app` | |
  | `entertainment_create` `{name, configuration_type?, lights[{light or service, positions?, equalization_factor?}]}` | the new configuration | creates it |
  | `entertainment_update` `{id, name?, configuration_type?, lights?}` | the change | applies it |
  | `entertainment_delete` `{id}` | what goes | deletes it |
  | `entertainment_take_over` | whose stream would stop | stops it |
  | `zone_sync` (below) | | syncs a zone with a configuration |
  | `update_status` | the bridge's software update state | |

- **Zone sync** is the `zone_sync` action (`src/sync.rs`). The node passes the body of a `POST` only, so the preview is `"dry_run": true` in it. The provider stores nothing: the caller sends the zone and keeps what comes back (the node does both, below).

  | Field | |
  |---|---|
  | `mode` | `import`, `export` or `two_way`; `off` is refused |
  | `zone` | the zone as `zones.json` has it; `import` without it makes a new one |
  | `configuration_id` | the area; `export` without it (or when it is gone) creates one |
  | `base` | for `two_way`, the `base` of the last answer |
  | `resolutions` | `{"<conflict key>": "folo" \| "hue"}` |
  | `dry_run` | answer only; the bridge isn't written to |
  | `if_seen` | the `seen` of an earlier answer: with anything else than it saw, `409 changed` and nothing is written |

  The answer holds `zone`, `base`, `configuration_id`, `conflicts`, `changes_bridge`, `applied`, `lights` (the ids of the lights the area has afterwards) and `seen`.
  - `seen` is a fingerprint (SHA-256) of all that decides what is written: the bridge, the mode, the area, both sides' name, type and lights with their positions, the zone's bounds, the `base`, the `resolutions` and the result. It is taken from the same read of the bridge that the write uses, so a preview's `seen` as the write's `if_seen` writes what was shown or nothing. What the bridge is told in the milliseconds between that read and the write can't be seen: its API has no conditional write.
  - The parts that sync are the name (the first 32 characters), the type and, for each Hue light of this instance, its one or two positions. A zone target is a Hue light when its `provider.instance` is this instance and its id is a light of the bridge. Other targets, calibration, capabilities and target names are left alone.
  - A part only one side changed since `base` follows that side. A part both changed differently is a conflict (`name`, `type` or `light:<id>`): while one is unresolved, nothing is written, `zone` is as it was sent and `base` is null. Without a `base`, a light that only one side has is kept, and any other difference is a conflict.
  - Removing a light removes its target and the target's mappings. A new target's line elements are spread evenly between the light's two positions.
  - `desk` and `custom` both read as `other`, and `monitor` as `screen`: neither counts as a change, and a `monitor` configuration stays one.
  - The managed configuration can't be synced. No sync (dry run included), `entertainment_create` or `entertainment_update` names an area `FOLO`, so that only the managed one goes by that name. Also, an export that would take more than 20 channels, hold no light, or edit the configuration being streamed to is refused.
- **Changes on the bridge** are told by `HueProvider::area_changes`: the event stream's `add`, `delete` and content `update` events of entertainment configurations (not stream starts and stops).
- **The node's sync** (`hue_sync.rs` in `folo-node`) runs the action by itself, in the controller role, for every zone whose `hue_sync.mode` isn't `off`. It uses the zone's stored `mode` and `configuration_id`.
  - **Which bridge.** The one the zone's Hue targets are on. A zone with no Hue target, or with targets on several bridges, goes to the bridge that has its area. Without a `configuration_id` such a zone (an `export` of lights on two bridges, or of no light) isn't synced.
  - **When.** Within a second of a change to the zone's name, type, bounds, targets or `hue_sync`; when the event stream tells of its area; when the stream is opened (again); and every five minutes, for events that were missed. A failed sync is tried again after 30 s, except after a failed creation (below).
  - **An area is made once.** Before an export asks the bridge for a new area, the node notes in `hue-sync.json` what the zone read as, and drops the note once the area's id is saved in `zones.json`. While the note matches the zone, the node doesn't sync it by itself: not after 30 s, on a reopened stream, at the five-minute pass or after a restart. So a lost answer, an answer without an id or a failed save makes no second area. A change to the zone tries again. If the note can't be written, no area is made. A rejected creation is noted the same way, so it also waits for a change.
  - **What it keeps.** The answer's `zone` and `configuration_id` go into `zones.json`, and `base` into `hue-sync.json` in the data folder (by zone id, with the instance and area it belongs to; a base of another isn't used). A zone edited while its sync ran keeps the edit, gets no new base and is synced again.
  - **Forgetting.** A zone set to `off` or deleted loses its base, and a restore removes the file: the next two-way sync asks about differences instead of taking the restored values for new edits.
  - **One area, one zone.** A zone can't be linked to an area that another linked zone has: `POST` and `PUT` of the zone and `zone_sync` answer `409 area_taken` with that zone's name, whichever comes first in the document. The check and the write of the zone are one step, so of two zones linked at once one is refused. A document that already has two linked zones on one area (made by an earlier version or by hand) loads, and both can be edited, but **none of them is synced** until all but one are off. The log and the zone editor say so.
  - **Conflicts** write nothing and are logged. A person settles them in the zone editor ([screens](#screens)), which uses `zone_sync` with the zone's `zone_id` (below).
- **By zone id.** A `POST` of `zone_sync` with `{"zone_id", "resolutions"?, "dry_run"?, "if_seen"?, "link"?}` syncs the stored zone as the node would: the node fills in `mode`, `zone`, `configuration_id` and `base`, and keeps the answer unless it is a `dry_run`. Any other field with `zone_id`, or one of a wrong type, is `400 bad_body`; an unknown zone is `404`.
  - `link`, `{"mode", "configuration_id"?}`, **links a zone that is off and syncs it for the first time, as one step**: no sync of the node's own comes between, which would carry no `if_seen`. The zone's `hue_sync` is stored only after a look at the bridge found what `if_seen` names and no conflict, and it is taken back when the write itself then finds a change. When the bridge fails later than that, the zone stays linked. A zone that is linked already is `400 bad_body`.

  A configuration FOLO streams to isn't edited or deleted. A request that is wrong answers `provider_error` with "invalid request", because the admin errors have no bad-request kind.
- **Tests.** The fake bridge (`tests/support/`) restores streamed lights as described above, a while after the stop unless a start cancels it, and serves the old `/api`, `/auth/v1`, the CLIP v2 resources, configuration CRUD and the event stream over HTTPS with a test authority, and a DTLS-PSK endpoint that decrypts what it is sent. `tests/openssl_server.rs` also runs the run book's `openssl s_server`; it is skipped on Windows and without the command unless `FOLO_OPENSSL_TESTS=1`, which CI's Ubuntu job sets.

## Licences of the references

| Source | Licence |
|---|---|
| Hyperion.NG | MIT |
| Q42.HueApi | MIT. Its copy of Signify's CLIP documentation must not be copied. |
| diyHue | Apache-2.0, except its `Lights/` folder (CC BY-NC 4.0), which must never be copied |
| aiohue, music-assistant/hue-entertainment | Apache-2.0 |
| hue-entertainment-pykit | MIT |

FOLO's Hue code is written independently. These projects are references only.
