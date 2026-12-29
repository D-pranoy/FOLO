# Configuration model

Status: Draft · Implementation: Partial (JSON Schemas, generated types, clampers and the v1 migration; the node reads and writes the documents)

The controller's persistent model. Validation **clamps values to their limits and never rejects** a document, except for structural errors. Hand-written or stale input therefore always results in a working configuration, matching today's `sanitize_config()` behaviour.

**Machine-readable form:** JSON Schemas in `specs/schema/` (draft 2020-12), one file per document plus `common.json`. Limits are `minimum`/`maximum`, `maxLength` and `maxItems`; every field has a `default`. The [clamping rules](#clamping-rules) say how the clampers apply them. This page and the schemas must agree; a test compares the tables here with the schemas.

## Documents

Each document has `schema_version` (2), `revision` and `server_id`. Writes are atomic (temporary file, fsync, replace) and debounced.

`node.toml` lives in the node's home, and the other documents in its data folder ([control plane](../architecture/control-plane.md#folders)). A document with a [structural error](#clamping-rules) stops the node from starting, with an error naming the file, which is left as it is. A missing document starts from its defaults ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D11).

| Document | Contents | Schema |
|---|---|---|
| `node.toml` | Host settings: role, listen address and port, data paths, remote access, log level. Overridable by `FOLO_*` and CLI flags ([control plane](../architecture/control-plane.md#settings-layering)). | `node.json` |
| `zones.json` | Zones, targets, surfaces, mappings | `zones.json` |
| `show.json` | The active scene per zone, the scenes with their layers, the default scene and the remembered role bindings. A surface's master and background are surface fields in `zones.json`. | `show.json` |
| `providers.json` | Provider instances (Hyperion, WLED, Hue) and their settings | `providers.json` |
| `sources.json` | Paired sources, their owner or consumer role, assigned surfaces, inputs and their settings | `sources.json` |
| `clients.json` | Client keys (stored hashed), names, scopes, last use | `clients.json` |
| `library/` | Installed packs and the local "My presets" pack, unpacked in `library/<author>/<name>/` ([pack format](pack-format.md), [ADR-0038](../decisions/ADR-0038-content-library.md) D1) | `pack.json` |
| `applied/` | The base of each applied scene, `<SHA-256 of the scene id, hexadecimal>.json`, for "re-apply, keeping my changes" (ADR-0038 D11, D15) | `show.json` (`Scene`) |
| `led-counts.json` | The last LED count of each Hyperion instance, and the targets that are deliberately partial (ADR-0039 D4); in a backup when the node has one | `zones.json` |
| `hue-areas.json` | The id of the entertainment configuration FOLO created on each Hue bridge, by lowercase bridge id ([Hue](../integrations/hue.md#implementation-notes)). Node state, not a configuration document: no schema, and not in backups. | none |
| `hue-sync.json` | What each linked zone last synced with its Hue area: the two-way merge's `base`, and the note of an area being made ([Hue](../integrations/hue.md#implementation-notes)). Node state, like `hue-areas.json`: no schema, not in backups, and removed by a restore. | none |
| `source-config.json` | On a source, the last configuration its owner controller sent, with that controller's public key ([ADR-0051](../decisions/ADR-0051-managing-a-source.md)). Node state: owner-only permissions, no schema, not in backups. | none |
| `flash-warning.json` | The answer to the photosensitivity warning: `state` (`held`, `answered`, or `demo` in the demo's home: unanswered, with nothing held), `limiter` and `answered_at` ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) D1). Node state: no schema, not in backups, and unchanged by a restore. One that is missing or can't be read holds the light output. | none |
| `updates.json` | The update policy, the approved, skipped and failed versions of each node, the source link each source speaks, and on a source its channel ([ADR-0052](../decisions/ADR-0052-approving-and-ordering-updates.md) D11). Node state, like `hue-areas.json`: no schema, not in backups, and kept by a restore. | none |
| `secrets.json` | Provider credentials, identity keys. Owner-only permissions; never exported or returned. | `secrets.json` |

## Entities (summary)

**Ids** are strings of 1–64 characters, other than `.` and `..`: HTTP clients remove those from a path ([RFC 3986](https://www.rfc-editor.org/rfc/rfc3986#section-5.2.4), section 5.2.4), so an item with such an id couldn't be named there. A missing, empty, `.`, `..` or duplicate id gets a new one: 8 lowercase hexadecimal characters, as today. **Names** are up to 64 characters (scene and layer names up to 40, as today).

**Zone:** `id`, `name`, `type` (`music | screen | desk | room | custom`, default `custom`), `bounds {x, y, z}` in metres (0.1–1000, default 4 × 4 × 2.5), `reference {kind, position, orientation}`, `targets[]`, `surfaces[]`, `mappings[]`, `flash_limiter {enabled}`, `hue_sync {mode, configuration_id?}`, plus:

| Field | Range / values | Default |
|---|---|---|
| `reactive` | `on`, `auto`, `off` | `on` |
| `ambient.color` | `#RRGGBB` | `#4B00FF` |
| `ambient.style` | `solid`, `breathe` | `solid` |
| `ambient.level` | 0–1 (linear output scale) | 0.35 |
| `ambient.idle_after` | 1–600 s | 5 |
| `ambient.on_pause` | boolean: in `auto`, switch after 0.3 s of silence when the player is paused | true |
| `beat_offset_ms` | −200…200 (beats fire earlier when positive) | 0 |
| `album_colors` | boolean: layers take colours from the active source's album art | false |
| `active` | boolean: the zone drives its targets; at most one active zone drives a given target ([activation](../architecture/spatial-model.md#zone-activation-rules)) | true |

- `reference.kind`: `tv`, `listening`, `desk` or `none` (default); `position {x, y, z}` in metres (−1000…1000); `orientation {yaw, pitch, roll}` in degrees (−180…180); `size {width, height}` in metres (0.01–1000, default 1.2 × 0.68, a TV's screen).
- `flash_limiter.enabled` defaults to false ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)). Older files' `exempt_reason` is dropped.
- `hue_sync.mode`: the zone's [sync with a Hue area](../integrations/hue.md#zone-sync) ([ADR-0013](../decisions/ADR-0013-hue-provider-and-zone-sync.md) D7): `off` (default), `import`, `export` or `two_way`. How a bridge is streamed to (`managed` or `linked`) is the Hue provider's `streaming_mode`, not this field. Earlier drafts listed `managed` and `linked` here; a stored one reads as `off`, like any value outside the list.

**Target:**
- `id`, `name`
- `kind`: `point | line | grid | display`, where display is reserved and never executed
- `provider {instance, address}`: the provider instance's id, and the address range on it: `start` (0–65535), `count` (1–65535) and, for Hue, `channels` (channel ids 0–255, up to 20)
- `geometry`, by kind. It carries the same `kind`; geometry of another kind is replaced by the default for the target's kind.
  - point: `position`
  - line: `path` (up to 64 points; one with fewer than 2 leaves the line unplaced, reachable by manual mappings only) + `count` (1–2000), or explicit `positions` (up to 2000)
  - grid: `plane {origin, u, v}`, `width` and `height` (1–256 each), `wiring {order: row | column, serpentine, start: top_left | top_right | bottom_left | bottom_right}`
  - display: `rect {origin, u, v}`, `resolution {width, height}` (1–16384), `warp {kind: none | homography | mesh, matrix?, mesh?}`, `mask?`
- `capabilities {discovered, overrides}`, each a descriptor ([capabilities](../architecture/capabilities.md)) whose fields are all optional in `overrides`:
  - `color_model`: `onoff`, `dimmer`, `cct`, `rgb` (default), `rgbw`, `rgbcct`, `xy`
  - `addressing`: `single`, `zoned`, `pixel` (default)
  - `delivery`: `streaming` (default) or `state`
  - `limits {max_rate_hz (0.1–1000), latency_ms (0–5000), cct_min_k, cct_max_k (1000–20000), gamut {red, green, blue} as CIE xy, min_brightness (0–1)}`
- `calibration`:

| Field | Range / values | Default |
|---|---|---|
| `gamma` | 0.1–5 | 1 |
| `white_balance {r, g, b}` | 0–1 each | 1, 1, 1 |
| `brightness_min` | 0–1 | 0 |
| `brightness_max` | 0–1 | 1 |
| `color_order` | `rgb`, `rbg`, `grb`, `gbr`, `brg`, `bgr` | `rgb` |
| `latency_ms` | 0–5000 | 0 |
| `white` | `off`, `accurate`, `brighter`: the white channel of RGBW and RGB+CCT targets | `accurate` |
| `onoff {threshold, hysteresis, min_interval_ms}` | 0–1, 0–1, 0–60000 | 0.5, 0.1, 1000 |

**Surface:** `id`, `kind` (`strip | canvas`), `resolution {width, height}` (strip: 1–2000 × 1; canvas: up to 1024 × 1024, published at most 128 × 72), `placement` (`none`, a `path` of up to 64 points (one with fewer than 2 leaves the strip unplaced, reachable by manual mappings only), or a `plane {origin, u, v}`), `role` (for example `strip.main`; up to 64 characters), `background` (`#RRGGBB`, default `#000000`), `master` (0–1, default 1), `sources` (source ids in priority order) `blend_sources` (blend every active source instead of picking one; default false) and `cells_width?` (1–2000: the strip length that the `cells` of its layers and manual mappings are written for, when that isn't its width; [ADR-0039](../decisions/ADR-0039-following-a-changed-led-count.md)).

**Mapping:** `id`, `surface`, `target` (ids), `method` (`plane | path | manual`, default `manual`), `kernel {type: nearest | bilinear | area, radius (0–1: the area kernel's half-size as a fraction of the element's spacing, [spatial model](../architecture/spatial-model.md#sampling-kernels); default 0.5)}`, `edge` (`clamp` (default) or `none`), `priority` (0–100, default 0), `blend` (`max` (default) or `alpha`), plus manual `ranges[]`: `{cells: {start, count}, elements: {start, count}, reversed}` and `elements_count?` (1–2000: the target's count that `elements` are written for, when that isn't its count).

**Show:** `active {zone: scene id}`, `scenes[]` (up to 256), `default_scene` (up to 130 characters: a pack item `author/pack:item`, a built-in id `fx:*` or `genre:*` read through the alias table, or a bare id, which names a scene of the show, else an item of `local/my-presets`; empty applies `folo/core:default`) and `bindings[]?` (up to 256 remembered role overrides: `zone`, `scene` (a reference, up to 130 characters), `roles {role: surface id}`), as [content](../architecture/content.md#applying-a-scene) applies them ([ADR-0038](../decisions/ADR-0038-content-library.md) D13, D19).

**Scene:** `id`, `name`, `tags` (up to 16 of up to 24 characters), `provenance? {pack (up to 65 characters), version, item, hash?}` (`hash`: the SHA-256 of the item's file as applied), `layers_by_role {role: Layer[]}` (up to 64 layers per role), `macros[]` (up to 8: `id`, `name`, `value` 0–1 (default 0.5), `targets[] {layer, param, min, max}`).

**Layer:** `id`, `name`, `effect {id, version}`, `params` (validated against the effect's JSON Schema; the `audio-visualizer` and post-processing effects' are below), `region`, `blend`, `axis`, `enabled` (default true), `solo` (default false), `lane` (UI row: −1…15, −1 places it automatically).
- The built-in effects, with their names, inputs and minimum element counts, are listed in the show schema (`x-folo-effects`), which [`/effects`](client-api.md#resources) serves with their parameter schemas ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D3).
- `region`: `{kind: cells, start, end}` (absolute cells, 0–1999), `{kind: relative, start, end, snap?}` (0–1 along a strip; `snap` is `cover`, also when absent, or `nearest`, as the [pipeline](../architecture/pipeline.md#surfaces-and-layer-stacks) resolves them) or `{kind: rect, x, y, width, height}` (0–1 of a canvas). Default: the whole surface (`relative`, 0–1).
- `blend`: `max` (default, today's behaviour), `add`, `alpha` or `multiply`.
- `axis`: how a 1D effect runs on a canvas: `linear_x` (default), `linear_y`, `radial` or `angular`.

**Audio visualizer parameters** (today's segment fields, unchanged):

| Field | Range / values | Default |
|---|---|---|
| `freq_lo`, `freq_hi` | 10–24000 Hz; `freq_hi` ≥ `freq_lo` × 1.01 | 60, 250 |
| `trigger` | `level`, `hits`, `beat` | `level` |
| `beats` | 0.5, 1, 2, 4 (the beat trigger flashes every this many beats, aligned to the bar) | 1 |
| `threshold` | level and beat: −120…−1 dBFS; hits: 0…39 dB above the 1 s average | −60 / 3 |
| `ceiling` | level and beat: −119…0 dBFS; hits: 1…40 dB; at least `threshold` + 1 | −25 / 10 |
| `gain` | 0.1–8 | 1 |
| `curve` | 0.2–5 | 1 |
| `attack` | 0–2000 ms | 15 |
| `release` | 0–5000 ms | 200 |
| `floor` (idle glow) | 0–1 | 0 |
| `mode` | fill, pulse, spectrum, shift, scroll, drops, scan, wipe, flow, fire | fill |
| `direction` | forward, reverse, center, edges | forward |
| `speed` | 0–2000 elements/s (moving modes) | 120 |
| `width` | 1–100 % of the region (moving modes) | 20 |
| `peak` | boolean (fill) | false |
| `palette` | 1–16 colours `#RRGGBB` | `["#FFFFFF"]` |

**Post-processing parameters** (the effects that change what is below them in the stack, [pipeline](../architecture/pipeline.md#effects)):

| Effect | Field | Range / values | Default |
|---|---|---|---|
| `brightness` | `brightness` | 0–4 (a multiplier) | 1 |
| `brightness` | `saturation` | 0–4 (0 grey, 1 unchanged) | 1 |
| `mirror` | `keep` | `first`, `second` | `first` |
| `blur` | `radius` | 1–16 cells | 1 |
| `trail` | `fade` | 10–5000 ms | 300 |

**Screen parameters** (the `screen` effect: it draws a canvas from a captured screen, [display capture](../integrations/display-capture.md#the-screen-effect), [ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D8):

| Field | Range / values | Default |
|---|---|---|
| `mode` | `area` (the whole picture), `edge` (its border, spread inward) | `area` |
| `edge_depth` | 0.02–0.5 (how deep the border reaches, as a share of the picture's width and height; edge mode) | 0.15 |
| `margins` | `top`, `bottom`, `left` and `right`: 0–0.45 each (the shares of the picture to leave out, after the black bars) | 0 |
| `brightness` | 0–4 (a multiplier) | 1 |
| `saturation` | 0–4 (0 grey, 1 unchanged) | 1 |
| `smoothing` | 0–2000 ms (the time constant; 0 shows each frame as it is) | 150 |
| `bars` | `follow` (leave out the black bars the capture agent found), `ignore` | `follow` |

**Limits carried over:** 64 layers per surface, 16 lanes, 2000 elements per strip surface, 60 saved presets, 16 tags of up to 24 characters.

**Source** (in `sources.json`): `id`, `name`, `role` (`owner` or `consumer`: this controller's relation to the source), `public_key` (base64url), `surfaces` (surface ids assigned to it first, in this order; it also renders every surface that names it in the surface's `sources`, [ADR-0057](../decisions/ADR-0057-surfaces-a-source-renders.md)) and `inputs`:

| Field | Range / values | Default |
|---|---|---|
| `audio.device` | `default` (follows the default output), an output name (loopback), or `in:<input name>` | `default` |
| `audio.app` | An app's executable name, lowercase; empty for none (Windows only in v1) | empty |
| `audio.app_mode` | `only`, `except` | `only` |
| `audio.gain` | −24…24 dB | 0 |
| `audio.auto_level` | boolean | false |
| `media.enabled` | boolean: read media sessions (Windows) or MPRIS (Linux) | true |
| `screens[]` | Screen inputs, with the settings below (one enabled in v1) | none |

`audio.device` is up to 300 characters and `audio.app` up to 260, as today.

**Screen input settings** (an entry of `screens[]`; the capture agent takes the black-bar and profile settings, [display capture](../integrations/display-capture.md#black-bar-detection)):

| Field | Range / values | Default |
|---|---|---|
| `id` | The selected screen's id, up to 128 characters | empty |
| `enabled` | boolean | false |
| `black_bars.preset` | `auto` (detect them), `off`, `21:9`, `4:3` (forced) | `auto` |
| `black_bars.mode` | `default` (every side), `letterbox` (top and bottom only), `osd` (finds the horizontal bars first) | `default` |
| `black_bars.threshold` | 0.01–0.5 (how dark a pixel counts as black, as a share of full scale) | 0.05 |
| `profile` | `video`, `game` (ignores the screen's edges and adopts changes faster) | `video` |

**Provider instance:**
- `id`, `kind` (`hyperion | wled | hue`), `name`, `enabled` (default true), `rate_hz` (1–100, default 40)
- `settings`, by kind. It carries the same `kind`; settings of another kind are replaced by the defaults for the instance's kind.

| Kind | Settings | Defaults |
|---|---|---|
| Hyperion | `host` (up to 255 characters), `port` (1–65535), `priority` (1–253), `origin` (up to 20 characters, [Hyperion's limit](../integrations/hyperion.md)) | `localhost`, 19444, 100, `FOLO` |
| WLED | `host`, `transport` (`ddp` or `dnrgb`), `timeout_s` (1–255, the [realtime timeout](../integrations/wled.md) in seconds) | empty, `ddp`, 2 |
| Hue | `bridge_id` (up to 32 characters), `address`, `streaming_mode` (`managed` or `linked`) | empty, empty, `managed` |

- `output`: the output interface, `element` (default); `raster` is reserved.

**Client** (in `clients.json`): `id`, `name`, `scope` (`control` (default) or `admin`), `key_hash` (the client key's hash; the key itself is never stored), `created` and `last_used` (Unix seconds; 0 for never).

**Ingest token** (in `clients.json`, `ingest_tokens[]`, up to 64): `id` (its source id in a surface's `sources`), `name`, `kind` (`surfaces` (default) or `local`), `surfaces` (up to 16 it may draw on, each `{zone, surface}`; none for `local`), `key_hash`, `created` and `last_used` (Unix seconds; 0 for never) ([ADR-0050](../decisions/ADR-0050-external-surface-ingest.md)).

**Secrets** (`secrets.json`): `identity {public_key, private_key}` (X25519, base64url), `master_key_hash`, `providers {instance id: {app_key?, client_key?, bridge_id?, certificate_sha256?, pin?, token?}}` for Hue, WLED and Hyperion credentials (`certificate_sha256`: the confirmed Hue certificate the keys were given under, the only one they are sent to but one that Signify signed for the same bridge; `bridge_id`: that bridge), `pinned_certificates {Hue bridge id (lowercase): SHA-256 fingerprint in lowercase hex}` for confirmed bridge certificates, and `capture {restore_token?}`: the Linux portal's single-use restore token for the capture agent ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D14), absent until the portal gives one. On a source, `pairing {invite?, owner? {id, name, public_key, addresses[]}, was_controller?}`: the invite it is still trying, the controller it is paired with ([ADR-0040](../decisions/ADR-0040-pairing-by-invite.md) D5), and whether it was a controller before ([ADR-0056](../decisions/ADR-0056-role-switching.md) D5), absent until it joins.

**Node settings** (`node.toml`, described by `node.json`):

| Field | Range / values | Default |
|---|---|---|
| `role` | `controller`, `source` | `controller` |
| `listen.address` | an IP address or host name | `0.0.0.0` |
| `listen.port` | 1–65535 | 8777 |
| `data_dir` | a path; empty for the platform default ([ADR-0010](../decisions/ADR-0010-settings-persistence-and-migration.md)) | empty |
| `remote_access.enabled` | boolean | false |
| `remote_access.allowed_hosts` | more host names and addresses for the Host check, besides the computer's own ([security](../architecture/security.md#rules)), up to 32 | none |
| `log_level` | `error`, `warn`, `info`, `debug`, `trace` | `info` |
| `local_source.enabled` | boolean | true |
| `discovery.enabled` | boolean: a source looks for controllers over mDNS, and a controller advertises itself there ([discovery](../architecture/control-plane.md#discovery)) | true |

## Clamping rules

Python (the effect engine) and Rust (the node) clamp documents with the same algorithm, driven by the schemas. A shared corpus checks that they agree.

- **Structural errors** reject a document: its root isn't a JSON object, or its `schema_version` is newer than the implementation reads. A missing `schema_version` counts as the current one.
- **Objects:** properties the schema doesn't define are dropped. A missing property, or one whose JSON type is wrong, takes its default; a missing object is built from its properties' defaults.
- **Numbers** must be JSON numbers (booleans and strings are the wrong type). Integer fields round to the nearest integer, ties to even. Values outside the range are clamped to it.
- **Strings** longer than `maxLength` are cut to it (counting code points). Colours must match `#RRGGBB` and are upper-cased; anything else takes the default.
- **Enums and booleans:** a value outside the list, or anything but `true` or `false`, takes the default. For example, `beats` other than 0.5, 1, 2 or 4 becomes 1, as `sanitize_segment()` does today.
- **Arrays:** items are clamped one by one. Items of the wrong type are dropped. Items past `maxItems` are dropped. An array that ends up shorter than its `minItems` takes its default.
- **Maps** (`layers_by_role`, `providers` in secrets): each value is clamped.
- **Tagged unions** (`kind`): an unknown kind takes the default of the union; geometry and provider settings follow their owner's `kind`.
- **Ids:** missing, empty, `.`, `..` or duplicate ids within a list get a new id. The version-1 rules (`sanitize_config()`) do the same.
- **Cross-field rules** (`x-folo-rules` in the schemas), as `sanitize_segment()` does today:
  - `band`: `freq_lo` and `freq_hi` are swapped when reversed; `freq_hi` is raised to `freq_lo` × 1.01 (at most 24000, with `freq_lo` then set to `freq_hi` / 1.01); both are rounded to 2 decimals.
  - `thresholds`: `threshold` and `ceiling` take the hits limits and defaults when `trigger` is `hits`, else the level limits; `ceiling` is raised to `threshold` + 1; both are rounded to 1 decimal.
  - `range`: `start` and `end` are swapped when reversed.
- **Params:** a layer's `params` are clamped with its effect's parameter schema when the effect is known (`audio-visualizer`, `brightness`, `mirror`, `blur`, `trail`); otherwise they are kept for the effect to validate.

**Version 1** (today's `studio.json`) keeps its own rules, which are looser about types: `sanitize_config()` in `folo_source/migration/v1.py` is the reference, `specs/schema/studio-v1.json` describes its limits, and the node's Rust port (`folo-protocol`, module `v1`) must give the same output on the RB-01 corpus.

## Migration from the current `studio.json` (version 1)

Performed by the effect engine's migration tool (RB-05):

| v1 | v2 |
|---|---|
| `led_count`, `segments[]` | Zone "Default" (id `default`), type `custom`; strip surface `main` (role `strip.main`) with resolution = `led_count`, fed by the local source; each segment becomes an audio-visualizer layer with region = [start, end], in the active scene `current` |
| `hyperion {host, port, priority, fps}` | Hyperion provider instance `hyperion` (`enabled` carried over, `fps` as `rate_hz`, the default origin), plus a line target `strip` with `led_count` elements and a manual 1:1 mapping `main-strip`, identity adapters |
| `master`, `background` | Surface `master` and `background` |
| `audio.device`, `audio.app`, `audio.app_mode`, `audio.gain`, `audio.auto_level` | Local source (`local`, owner) audio input settings |
| `reactive`, `ambient.{color, style, level, idle_after}` | Zone "Default" `reactive` and `ambient` |
| `beat.offset` | Zone "Default" `beat_offset_ms` |
| `now_playing.enabled` | Local source `media.enabled` |
| `now_playing.cover_colors` | Zone "Default" `album_colors` |
| `now_playing.pause_ambient` | Zone "Default" `ambient.on_pause` |
| Segment `trigger` `beat`, `beats` | Layer parameters, unchanged |
| `presets[]` | Scene items in the local "My presets" pack, with the preset's id, name and tags and its `led_count` for scaling. `desc` has no place in a scene and isn't carried over. |
| `default_preset` | `default_scene`: a saved preset's id (its scene's id in "My presets"); a built-in id (`fx:*`, `genre:*`) as it is, for the alias table; anything else, none |

The migration keeps a backup (`studio.json.v1.bak`) and can be run more than once with the same result:
- **Input:** the file is read as `sanitize_config()` reads it. A file that isn't JSON is refused. The ids `sanitize_config()` has to make for missing or repeated ones come from the file's contents, so they are the same every time.
- **Output:** `zones.json`, `show.json`, `providers.json` and `sources.json` in the output folder, and the pack in `library/local/my-presets/` (`folo-pack.json` and `scenes/preset-NNN.json`, in the presets' order). Each is clamped, written atomically as indented UTF-8 JSON, with `revision` 0. Scene files of presets that are gone are removed.
- **Backup:** the first run copies the file beside it; later runs leave that copy alone.
- **Flash limiter:** the zone's flash limiter is off, as for any zone, so it keeps today's look ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)).
