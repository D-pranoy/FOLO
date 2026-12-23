# ADR-0038: The content library and the built-in packs

Status: Accepted. The orchestrator accepted it after review, on the lead maintainer's delegation.
Date: 2026-10-26
Amends: [ADR-0021](ADR-0021-content-packs.md) D3 (distribution to sources, see D22)

## Context

RB-09 turns content into data: installed packs, scenes applied to zones by role, the studio's built-in looks as packs, Reset all on the controller, and backup and restore ([RB-09](../runbooks/m3-controller-core.md#rb-09-content-library)). [ADR-0021](ADR-0021-content-packs.md) fixes the model (data-only packs, roles, copies with provenance), [ADR-0023](ADR-0023-legacy-code-and-licensing.md) D3 the clean-room rewrite of the LedFx-inspired content, and [ADR-0035](ADR-0035-serving-the-client-api.md) D2 puts backup and restore here. The documents leave open what an implementation has to choose:

- **The library service:** where packs live, what install, list, remove and export do, which errors they give, how big a pack may be, what happens when an id is taken, and how a pack id travels in a URL (it contains a `/`, and the API's paths take `{id}`).
- **Applying:** which scene a zone gets, what the copy carries, how roles are matched to a zone's surfaces, where a user's choice of surface is remembered, and what "re-apply, keeping my changes" merges against when the old version is gone.
- **The built-ins:** today they are JavaScript builders in `web/studio.js` (`GENRE_PRESETS`, `EFFECTS`, `LEDFX_EFFECTS`, `REACTIVE`, `PRESETS`, `CATEGORIES`, `layoutRanges()`, `part()`), exported for the goldens at 30, 61 and 144 LEDs by `scripts/export_builtins.mjs` into `tests/golden/builtins.json`. Nothing says how they become data that gives the same LEDs at every length.
- **Reset all** runs in the browser today for a default preset, and in `/api/reset` otherwise ([current system](../architecture/current-system.md)).
- **Distribution:** [content](../architecture/content.md#distribution) says the controller pushes packs to sources, checked by hash, and the [source link](../specs/source-link.md) has `packs.install` and `packs.remove`, but no document says what a source does with a pack.
- **The rewrite gate** is a line in the release checklist, with nothing that tracks it.
- **Backup and restore** have routes in `specs/openapi.yaml` and no format.

Facts that shape the answer:

- **The builders round to the nearest LED; the engine doesn't.** `part()` and `layoutRanges()` place a segment from fraction `f` to `t` of an `n`-LED strip at `round(f·n)` to `max(start, round(t·n) − 1)` (JavaScript's `Math.round`, halves up). The engine resolves a `relative` region to `⌊f·N⌋` to `⌈t·N⌉ − 1` ([pipeline](../architecture/pipeline.md#surfaces-and-layer-stacks)). Measured over the 46 built-ins at every length from 1 to 2000 LEDs, the engine's rule places 146,078 of 352,000 segments differently; the builders' rule, written as data, places all of them exactly.
- **An applied scene is self-contained.** `config.apply` sends each source the full scenes of its surfaces, layers and parameters included ([source link](../specs/source-link.md#controller--source-json-rpc-methods)), and v1 packs hold data only. A source never needs a pack to render.
- **The engine picks layers by role.** It renders, for each surface, the layers its zone's active scene lists under that surface's `role` (`layers_by_role[surface.role]`, `runtime/executor.py`).
- **The migration already writes a pack:** `library/local/my-presets/` in the data folder, a manifest and `scenes/preset-NNN.json` ([configuration model](../specs/config-model.md#migration-from-the-current-studiojson-version-1)), and `default_scene` keeps a saved preset's bare id or a built-in id (`fx:*`, `genre:*`).
- **Lengths that don't fit.** A pack id is up to 65 characters (`author/name`, 32 each), but `Scene.provenance.pack` is limited to 64. An item reference (`author/pack:item`, the item id up to 64) is up to 130, but `default_scene` is a 64-character `Ref`.

## Decision

**Where packs live**

- **D1.** **Three places, one version each.**
  - **Built-in packs** (`folo/core`, `folo/genres`, `folo/effects`) are committed in `packs/folo/<name>/` and embedded in the node at build time, as the UI is ([ADR-0035](ADR-0035-serving-the-client-api.md) D7). They are never written to disk, can't be removed or edited, and change only with the node.
  - **Installed and local packs** live unpacked in the data folder, at `library/<author>/<name>/`: `folo-pack.json`, the item files and the previews, as the migration already writes `local/my-presets` ([control plane](../architecture/control-plane.md#folders)).
  - A pack id is installed in one version at a time. The node creates `local/my-presets`, empty, only when its folder doesn't exist.
  - **The library's size:** at most 100 installed and local packs, and 128 MB in canonical form all together. An install past either gets `409 library_full`.
- **D2.** **Ids and references.**
  - A pack id is `author/name` (`[a-z0-9-]`, 1–32 characters each). The authors `folo` (the built-in packs) and `local` (packs the node keeps for this user) are reserved: nothing installs under them.
  - An item id is 1–64 characters; a missing or empty one is a structural error (D4). An item is referred to as `author/name:item`, its **reference**, at most 130 characters.
  - **Reading a reference**, wherever one is taken (an apply's path, `default_scene`, a category), in this order: text matching `^[a-z0-9-]{1,32}/[a-z0-9-]{1,32}:.+$` is a pack item, split at the first `/` and then the first `:`; then an id in the alias table (D19); then the id of a scene of `show.json`; then `local/my-presets:<id>`. A show scene whose id looks like a reference or an alias is reachable only through `active`.
  - In a URL path a pack id or a reference is percent-encoded, so `folo/core` is `folo%2Fcore` ([RFC 3986, section 2.1](https://www.rfc-editor.org/rfc/rfc3986#section-2.1)); the node decodes the segment after routing, and length limits apply to the decoded text.
- **D3.** **Reading the library at start.** The node validates every pack folder as an install does (D4, D5), and checks that the folder's path is the manifest's `id`. A folder that fails is left as it is, skipped, and logged as an error with its path and the reason; the node starts anyway, because packs are content, not configuration ([ADR-0034](ADR-0034-the-node-process.md) D11 still holds for the documents). When that folder is `local/my-presets`, item writes to it answer `409 pack_unreadable` until it is repaired; the node never writes over it.

**Installing, listing, removing, exporting**

- **D4.** **Structural validation** rejects a pack as a whole, with `422 structural_error` and the offending path and reason in `details`:
  - **The archive:** not a zip archive; a method other than stored or deflate; encryption; more entries or bytes than D6 allows, counted on the bytes actually decompressed, not on the sizes the archive declares.
  - **Entry names:** directory entries are ignored. Every other entry is `folo-pack.json`, `<folder>/<name>.json` in one of the five item folders, or `previews/<name>.<png|jpg|webp|gif>`: flat, no subfolders. `<name>` matches `[a-z0-9][a-z0-9_-]{0,63}`, so names are lowercase, ASCII and free of `..`, `:`, backslashes, trailing dots and spaces, and can't collide by case or Unicode normalisation; Windows' reserved names (`con`, `prn`, `aux`, `nul`, `com1`–`com9`, `lpt1`–`lpt9`) are refused. A name that appears twice, or an entry that is a link, is an error.
  - **The manifest:** `folo-pack.json` missing, not a JSON object, at most 1 MB, or one of its required fields ([pack format](../specs/pack-format.md#manifest-folo-packjson)) missing or of the wrong JSON type; `id` outside the pattern or with a reserved author; `version` not a semantic version.
  - **Files:** `files` doesn't list exactly the other entries, or a hash doesn't match its entry's bytes.
  - **Items:** an item file isn't a JSON object, has no `id` or an empty one, or has a `schema_version` newer than the node reads; two items of the pack share an `id`; or `contents[type]` doesn't list exactly the ids of the files in that type's folder. File names don't follow ids, which may hold any character (the migration writes `scenes/preset-NNN.json`).
  - **Previews:** a `previews` entry names an item the pack doesn't have, or a file it doesn't contain; a preview isn't the image type its extension says.
- **D5.** **Clamping and the canonical form.**
  - Every item is clamped with its type's schema, like a document ([configuration model](../specs/config-model.md#clamping-rules)), and so are the manifest's other fields. Ids the clamper must make (a layer's missing id, say) are the first 8 hexadecimal characters of the SHA-256 of `<pack id>:<item id>:<n>`, `n` counting from 1 in clamping order, so the same pack always clamps to the same result.
  - **Canonical JSON** is the item's clamped value serialised by the JSON Canonicalization Scheme ([RFC 8785](https://www.rfc-editor.org/rfc/rfc8785)): sorted keys, no whitespace, ECMAScript number formatting, UTF-8. Python and Rust implementations give the same bytes for the same value. An item's **hash** is the SHA-256 of its canonical JSON. It is what `Provenance.hash` and `LibraryItem.hash` hold, whichever program wrote the file, so a pack written by the migration, by `build_packs.py` or by the node hashes alike.
  - The library writes clamped items and a manifest whose `files` lists their file hashes; files on disk may be indented, and `files` checks their bytes. That **canonical form** is what the library holds, lists, exports and hashes.
- **D6.** **Limits:**
  - the archive at most 10 MB (the install route's body limit), at most 1,000 entries and 32 MB uncompressed in all
  - the manifest and each item file at most 1 MB, `hints` included; at most 500 items per pack, all types counted
  - previews PNG, JPEG, WebP or GIF, by their content, at most 2 MB each
  - a local pack's scenes: at most 60 in `local/my-presets`, as today's saved presets
- **D7.** **Compatibility.** `folo` and the ranges in `requires` are version requirements as Rust's `semver` crate reads them ([`VersionReq`](https://docs.rs/semver/1/semver/struct.VersionReq.html)), with spaces between comparators read as commas (`>=1.0 <2` is `>=1.0, <2`). The node's version is compared without its pre-release part, so `1.0.0-rc.1` meets `>=1.0`. A pack whose `folo` the node's version doesn't meet gets `422 incompatible`; one whose `requires` names a pack that isn't installed, or installed in a version the range excludes, gets `422 missing_dependency` with those packs in `details`. The `folo` check is skipped for `local/*` packs (the node wrote them) and by a development build (version `0.0.0`), which logs a warning.
- **D8.** **Conflicting ids.**
  - A pack whose author is `folo` or `local` gets `409 reserved_id`. Local packs travel between nodes through backup and restore (D26); to share presets as a pack, its id must first name its author.
  - A pack with the id of an installed pack replaces it when its version is **newer**. The same or an older version gets `409 already_installed` with both versions in `details`, unless the request carries `replace=true`, which installs it anyway.
  - Items of different packs never conflict: references carry their pack. Scenes already applied are copies and stay as they are (D11); their provenance's hash tells the UI that the pack's item changed.
- **D9.** **Removing and exporting.**
  - `DELETE` of a built-in pack or `local/my-presets` gets `409 protected_pack`; of a pack another installed pack requires, `409 required_by` naming them.
  - Export answers the canonical form as a `.folopack`: `folo-pack.json` first, then the other entries in byte order of their paths, each item as its canonical JSON (the manifest's `files` hashes rewritten to match), deflated, dated 1980-01-01 00:00, without extra fields or directory entries. The **pack hash** is the SHA-256 of that archive. It is the same for the same content on one node build, which is all its uses need.
- **D10.** **Editing local packs.** Packs whose author is `local` are editable through their items, without `If-Match` (the last writer wins):
  - `PUT` writes an item, clamped, into its existing file or, for a new item, into `<folder>/item-NNN.json` with the lowest free number, and updates the manifest's `contents` and `files`. An id that another type of the pack already uses gets `409 id_taken`.
  - `DELETE` removes it.
  - Items of other packs are read-only (`409 read_only_pack`). Saving a preset is a `PUT` of a scene item to `local/my-presets`.

**Applying**

- **D11.** **What an apply writes.** `POST /scenes/{ref}/apply` with `{zone, roles, keep_changes}`:
  - **A scene of `show.json`** (D2's third reading) is only made the zone's active scene: nothing is copied, bound or merged, and `roles` must be empty and `keep_changes` false (else `400 bad_body`). Switching between a user's scenes never changes them.
  - **A pack item** (a reference or an alias) is copied: into the zone's active scene **in place** (same id and position) when no other zone has that scene active, else into a new scene with a new id, appended, which then becomes the zone's active scene. `show.json`'s limit of 256 scenes gives `409 list_full`.
  - **What the copy holds:** the item's name, tags and macros, its layers bound to the zone's surfaces (D12) and scaled (D14), and `provenance {pack, version, item, hash}` (D5's item hash).
  - **The base for later merges:** the node keeps the copy as written in `applied/<h>.json` in the data folder, where `<h>` is the hexadecimal SHA-256 of the scene's id, so no id reaches a file name. It removes that file when the scene leaves `show.json`, and when a write of the show removes the scene's provenance.
  - **The write:** one write of `show.json` (with `If-Match`, when sent), so the document gets its next revision, `config_changed` goes out, and the engine gets the new configuration. The previous content is not kept: undo is the client's, by writing back the show it had.
- **D12.** **Role binding.** The scene's roles are taken in byte order of their names. Each role binds to at most one surface, and no two roles bind to surfaces that share a `role`, because the engine finds layers by surface role and two lists can't share one key.
  1. **Overrides first,** for every role: the surface the request's `roles` names, else the one remembered for this scene and zone (D13), when it exists in the zone.
  2. **Then automatically,** for each role still unbound:
     1. **The same role:** the first surface, in `zones.json` order, whose `role` equals it.
     2. **The same kind:** for a role `strip.<name>` a strip surface, for `canvas.<name>` a canvas surface; among those, the one whose cell count is nearest the scene's `led_count` (when it is not 0), else the one with the most cells; ties in `zones.json` order. Other prefixes (`points.<name>` and the like) match only by step 2.1.
     3. **Fallbacks:** the item's `fallbacks[role]`, by steps 2.1 and 2.2; then, for a `strip.*` role, the surface with role `canvas.room`, else the zone's first canvas surface. Strip layers on a canvas run along `linear_x`: their regions select columns over every row ([pipeline](../architecture/pipeline.md#surfaces-and-layer-stacks)).
  3. **Capability:** a surface qualifies in step 2 only with at least as many cells as the largest `min_elements` among the role's layers' effects in the catalog.
  4. **Taken:** a surface whose `role` another role already bound to (an override included) is passed over; an override naming one is ignored and the role is reported as skipped.
  5. **No match:** the role is skipped, and the answer lists it.

  The copy lists each bound role's layers under **the bound surface's** `role`, which is how the engine finds them. Surfaces of the zone that share that role show the same layers, as they would today. Surfaces have no tags: the name after a role's dot plays that part.
- **D13.** **Remembered overrides** live in `show.json`, in `bindings`: a list of `{zone, scene, roles: {role: surface id}}`, at most 256, where `scene` is the item's reference as resolved (an alias becomes its pack reference). An apply whose `roles` names surfaces stores them for that scene and zone, merged into what was there; a role given as `""` returns to automatic and is removed; an entry with no roles left is removed. Entries whose zone no longer exists are dropped at the next write of `show.json`.
- **D14.** **Scaling and regions.**
  - A layer region `relative` gains `snap`: `cover` (today's rule, also when `snap` is absent) or `nearest`, which places the region at `min(R(start × N), N − 1)` to `min(max(first, R(end × N) − 1), N − 1)` cells, where `R(x)` is `⌊x⌋ + 1` when `x − ⌊x⌋ ≥ 0.5` and `⌊x⌋` otherwise (halves up, as JavaScript's `Math.round`). The built-in scenes use it (D17).
  - `cells` regions of a scene whose `led_count` is not 0 are scaled to the bound surface's width `W` when it differs, as the studio scales saved presets today (`scaleSegments()`): with `r = W / led_count`, `start' = min(W − 1, R(start × r))` and `end' = min(W − 1, max(start', R((end + 1) × r) − 1))`.
  - `rect` regions and `relative` ones aren't changed.
- **D15.** **Re-apply, keeping my changes:** `keep_changes: true` with a pack item merges into the zone's active scene, which must carry provenance of the same pack and item and have its `applied/` file, else `409 no_base`. **Base** is the `applied/` file, **mine** the scene as it is now, **theirs** the item as an apply would write it now, with the same bindings.
  - **Values:** the scene's `name`, its `tags`, and, for each layer (matched by id within its role) and each macro (matched by id), each of their fields and each key of a layer's `params`. A list (a palette, `tags`, a macro's `targets`) is one value, and so are `region` and `effect`.
  - **A value** mine left as it was in base takes theirs; a value mine changed keeps mine.
  - **Layers and macros:** one only in theirs is added; one in base that mine removed stays removed; one only in mine is kept; one theirs removed is removed when mine left it as it was in base, and kept when mine changed it. Layers are ordered as theirs orders them, then mine's own in their order; macros likewise.
  - **The result** is written as D11 writes a copy (in place, or a new scene when another zone has it active), with **theirs'** provenance, and **theirs** becomes the new base, so the next merge compares with what the pack gave.
- **D16.** **Macros** are evaluated by clients: moving a knob writes the parameters it drives (`min + value × (max − min)`) with the scene. The node and the engine don't read `macros`.

**The built-in packs**

- **D17.** **What they hold:**

  | Pack | Items |
  |---|---|
  | `folo/core` | The 9 palettes (`PRESETS`), the 25 reactive presets as reactions (`REACTIVE`, each with its group), and the scene `default`: today's reset segments (bass, mids and highs in thirds) |
  | `folo/genres` | The 14 genre presets, as scenes |
  | `folo/effects` | The 14 effects and the 18 LedFx-inspired effects, as scenes |

  - **Ids:** a scene's item id is its built-in id without the prefix (`genre:edm` is `folo/genres:edm`, `fx:ledfx-bar` is `folo/effects:ledfx-bar`); palettes and reactions take the slug of their name (`deep-night`, `kick-punch`). Ids never change once released; renaming changes names only.
  - **Scenes** have one role, `strip.main`, `led_count` 0, and one layer per builder segment, in the builder's order, with ids `1`, `2`, …: an `audio-visualizer` layer whose region is `relative` with `snap: nearest` and the builder's fractions, and whose parameters are the segment's.
  - **Items gain** `description` (the builders' `desc`; the LedFx-inspired ones start with "LedFx-inspired.", [ADR-0023](ADR-0023-legacy-code-and-licensing.md) D3) and `hints`, an object for clients that the node and the engines ignore: `tempo`, the preview animation and its length, a reaction's group, and `source: "LedFx"` for the badge.
  - **Categories:** the manifest gains `categories` (id, name, description, references), and `folo/core` carries today's eight (`CATEGORIES`). Two are filled by rule, not by references, as the studio does: `mine` lists the scenes of `local/*` packs, and scenes no category lists go under "More", which the UI adds. The seven bands and six colour ranges are editor settings, not content, and stay in the UI.
  - Version `1.0.0`, authors "FOLO contributors"; a change to a pack's items raises its version. The built-in packs are MIT only once the GPL-3.0-derived ports listed in the [effect specifications](../specs/effects/README.md#the-clean-room-rewrite-gate) have been rewritten clean-room (D23, D24). Until then, those ports are excluded from MIT-licensed built-ins or distributed under GPL-3.0; they are never covered by an MIT declaration. The current split is MIT for `folo/core` and `folo/genres`, and GPL-3.0 for `folo/effects` until the clean-room rewrite gate clears, when it returns to MIT.
- **D18.** **Generated from the JavaScript, while it exists.** `scripts/export_builtins.mjs --trace` records, for each built-in and each segment, the fractions the builder used and the segment, plus the palettes, reactive presets, categories and descriptions. `scripts/build_packs.py generate` writes `packs/folo/` from it, clamped and in the canonical form; `build_packs.py check` regenerates into a temporary folder and fails on any difference, in CI's contract job. When the UI's switch-over removes `web/` ([RB-11](../runbooks/m4-interface.md)), `packs/folo/` becomes the source and the generator goes.
- **D19.** **The alias table** is `packs/aliases.json`: the 46 built-in ids (`fx:*`, `genre:*`) and their references, embedded in the node with the packs. It never loses an entry. A bare id is read as D2 says: a scene of `show.json`, else `local/my-presets:<id>` (which is what the migration wrote for saved presets).
- **D20.** **Equivalence.** The built-in scenes are equivalent to the builders when:
  - **Frames:** rendered as a `strip.main` surface of 30, 61 and 144 cells, with the [golden](../process/testing-policy.md#golden-files) signals and the settings `tests/golden_cases.py` gives each built-in case, they reproduce `tests/golden/renderer/builtin-*.png` byte for byte. No golden is regenerated.
  - **Layers:** at every length from 1 to 64 and at 100, 144, 255, 256, 300, 512, 1000, 1024, 1999 and 2000, the scene's layers, clamped and with regions resolved to cells, equal the builder's segments run through `sanitize_config()` and the RB-05 migration's conversion to layers, field for field, ids aside.
  - **Reactions and palettes** equal `REACTIVE` (range and response fields) and `PRESETS`.
  - **Scaling:** a scene with `cells` regions and a `led_count` scales as `scaleSegments()` does, checked against it at the same lengths. No built-in scene has `cells` regions, and the scaling code arrives with applying ([RB-09](../runbooks/m3-controller-core.md) code change 4), so this check is made there: `tests/corpus/scale_segments.json` holds what `scaleSegments()` answers (made by `scripts/export_builtins.mjs --scale`, kept current by a Node-backed test), and the node's scaling reproduces every row.
  - **Where it runs:** the builders' output comes from `export_builtins.mjs`, run by the test. CI's contract job, which has Node 22, runs `FOLO_NODE_TESTS=1 uv run pytest tests/test_builtin_packs.py`; elsewhere, without Node, the Node-backed tests are skipped.

  `folo/core:default` is the exception: its thirds are `relative` with `snap: nearest`, so when the length isn't a multiple of 3 its boundaries round to the nearest LED where today's `default_config()` rounds down (`led_count // 3`): at 32 LEDs, 0–10, 11–20 and 21–31 instead of 0–9, 10–19 and 20–31.
- **D21.** **Reset all** is `POST /show/reset {zones}` (empty, or an empty body: every zone). For each zone it applies `default_scene` as an apply without `roles` does, using the remembered bindings, and sets the `master` of the zone's surfaces to 1 and their `background` to `#000000`, as the studio does today. An empty `default_scene`, or one that resolves to nothing, applies `folo/core:default`, logging a warning in the second case. Zone settings (reactive mode, ambient light, beat offset, album colours) and `default_scene` stay as they are. It writes `show.json` (`If-Match` names its revision), then `zones.json` when a surface changed; the two writes aren't one transaction, and a failure between them leaves master and background as they were, which a second reset repairs.

**Distribution**

- **D22.** **No packs go to sources in v1.** This amends [ADR-0021](ADR-0021-content-packs.md) D3's "distributed from the controller to sources by hash" for v1. An applied scene reaches its source whole in `config.apply` (Context), so the set of packs a source needs is empty. `packs.install` and `packs.remove` stay in the contract with their behaviour fixed for the content that will need them ([ADR-0021](ADR-0021-content-packs.md) D6): the controller sends the canonical archive inline (base64) with its pack hash; the source checks the hash before anything else and answers `-32000` with `hash_mismatch` when it differs, keeps packs in its own `library/` as D1 says, and answers `{}`; `packs.remove` of a pack it doesn't have answers `{}`. `url` is reserved. Until then a source answers both with `-32601`, as the [source link](../specs/source-link.md#messages-inside-the-noise-channel) requires for methods it doesn't implement.

**The clean-room rewrite gate**

- **D23.** **Tracking.** [Effect specifications](../specs/effects/README.md) lists every LedFx-inspired item: the six moving modes of the audio visualizer (`scroll`, `drops`, `scan`, `wipe`, `flow`, `fire`) and the 18 LedFx-inspired scenes, each with its specification file and a status: `ported` (today), `specified` (its specification is written) or `rewritten` (reimplemented from it).
  - A specification describes behaviour from observation and from LedFx's documentation, never from LedFx's code or from FOLO's port of it. It goes in `docs/specs/effects/<id>.md`, and its pull request says who wrote it by role (not by name) and that they followed this rule.
  - **The rewrite is isolated:** the implementer (a person, or an agent session) works in a checkout without `source/folo_source/effects/visualizers.py`'s mode code, `web/` and the scenes being rewritten (a sparse checkout, or a branch where they are removed), with no web access, and given the specification as the only description of the behaviour. Its pull request states that. A model's training may still have seen LedFx's public source; a maintainer reviews each rewrite for structure that follows LedFx rather than the specification.
  - Its goldens are regenerated, which is a behaviour change a maintainer approves.
- **D24.** **The gate is a test.** `tests/test_clean_room_gate.py` checks that the list names exactly the scenes tagged `LedFx` in the built-in packs and the moving modes in the engine, and that a row past `ported` has its specification file. With `FOLO_RELEASE_GATE=1` it also fails unless every row is `rewritten`.
  - **A public binary** is any build of FOLO published outside CI's own artifacts: release assets, packages, the AUR package and every container image, `edge` included.
  - Every workflow that publishes one runs the gate test with `FOLO_RELEASE_GATE=1` before publishing, and stops when it fails: `release.yml` and `docker.yml` ([RB-22](../runbooks/m8-release.md), [RB-23](../runbooks/m8-release.md)). Until every row is `rewritten`, nothing is published.

**Backup and restore**

- **D25.** **Format.** A backup is a zip archive (`application/zip`, named `folo-backup-<UTC date and time>.zip`) holding `folo-backup.json` and the files it lists. The manifest is `BackupManifest` in the contract: `format` (1), `created` (Unix seconds), `node_version`, `schema_version` (2) and `files {path: sha256}`.
- **D26.** **Contents.**
  - **In:** `zones.json`, `show.json`, `providers.json` and `sources.json`; every installed and local pack, in its canonical form, under `library/<author>/<name>/`; and the `applied/` files.
  - **Out:** `secrets.json` (identity keys, provider credentials), `clients.json` (client keys belong to one controller: clients pair again), `node.toml` (host settings belong to the machine) and the built-in packs (they come with the node).
  - The library's limits (D1) keep a backup within the restore limits below.
- **D27.** **Restore** (`POST /system/restore`, at most 256 MB):
  - **Checks first, as a whole:**
    - the archive: methods, links and directory entries as D4 says; at most 10,000 entries and 512 MB uncompressed in all, counted on the bytes decompressed
    - paths: only `folo-backup.json`, the four documents, `library/<author>/<name>/<a pack entry as D4 names them>` and `applied/<64 hexadecimal characters>.json`
    - the manifest and its hashes, every document clamped without a structural error, and every pack as an install checks it, with its folder equal to its manifest's `id`. A pack under `folo/` is a structural error, and the library's limits (D1) apply.
    - A failure gets `422 structural_error` (or `422 incompatible` for a newer `format` or `schema_version`), and nothing changes.
  - **Then replace:** the four documents become the backup's, each with the revision after the one it has now and this node's `server_id`; the library's installed and local packs become exactly the backup's; `applied/` likewise. Secrets, clients and `node.toml` stay as they are, so provider credentials and paired sources carry over only on the node that made the backup.
  - **Atomically:** the node writes everything to `restore/` in the data folder with a `restore.pending` marker, then moves each file into place and removes the marker. A node that starts with the marker present finishes the moves first.
  - **Then:** `config_changed` for each document, `event {kind: library, state: restored}`, the new configuration to the engine, and `204`.

**API and scopes**

- **D28.** **Routes.** The library's routes and their errors are in the [client API](../specs/client-api.md#library): `/library/packs` (list, install with `?replace`), `/library/packs/{pack}` (manifest, remove), `/library/packs/{pack}/export`, `/library/packs/{pack}/items/{type}/{item}` (read; write and delete in local packs), `/library/packs/{pack}/previews/{file}`, `/library/items` (every item of a type, with its pack, for the gallery), `/scenes/{ref}/apply`, `/show/reset`, `/system/backup` and `/system/restore`.
  - Install takes `application/zip` up to 10 MB and restore up to 256 MB; both are exempt from the JSON rule, and `application/zip` isn't a type a page can send without a preflight, so the rule's protection holds ([security](../architecture/security.md#rules)). Every other mutating request keeps the JSON rule and the 1 MB limit, with an empty body where it takes none.
  - An install, a removal, an item write and a restore send `event {kind: library, id, state}` on the live channel (`id` the pack's id, empty for a restore), so clients reload the gallery.
- **D29.** **Scopes** (enforced from RB-15): installing, replacing and removing packs, backup and restore need `admin`; reading the library, applying, Reset all and writing items of local packs need `control`.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Built-in scenes with `cells` regions at one length and `led_count` scaling | No new region field | Scaling rounds twice, so it misses the builders at most lengths |
| One scene per built-in per LED count | Exact | Unbounded data, and nothing for lengths not listed |
| Change `relative` to round to the nearest cell | No new field | Changes every existing layer's output, and the goldens with it |
| Built-in packs written to the data folder on first run | One code path with installed packs | They'd drift from the node's version, and a user could edit what an update overwrites |
| Packs kept as `.folopack` files, not unpacked | Export is a copy | Every read unzips; the migration already writes an unpacked folder |
| Reject an install whose id is taken | Simplest | Updating a pack would need a remove first, losing nothing but adding a step that fails halfway |
| Several versions of a pack side by side | Old provenance resolves | Two copies of everything; the `applied/` file already gives the merge its base |
| Store the merge base inside the scene | No extra files | Doubles `show.json` for every applied scene |
| A pack id in two path segments (`/library/packs/{author}/{name}`) | No percent-encoding | Every route grows a parameter, and references (`author/pack:item`) still need encoding |
| Push packs to sources by provenance now | Matches the content page's wording | Sends data no source reads; v1 scenes are complete in `config.apply` |
| Categories, bands and colour ranges all in the UI | No manifest change | The menu's grouping of content would live outside the content, so a pack couldn't add to it |
| Backup including `secrets.json` | A restore carries pairing over to new hardware | A backup file becomes a credential; the identity keys must never leave the node ([security](../architecture/security.md)) |
| Restore merging with what is there | Keeps local additions | No clear answer for conflicts; a backup should give back exactly what it saved |
| Hash item files' bytes | No canonicalisation | Python and Rust write different bytes for the same item, so provenance would flag unchanged items |
| Applying a show scene copies it like a pack item | One rule | Switching between a user's scenes would overwrite the one the zone had |
| Installs under `local/` | Presets shared as they are | A newer `local/my-presets` from elsewhere would replace the user's own without asking |
| The gate in `release.yml` only | One place | `edge` images from `v1` are public binaries too |

## Consequences

- **Contracts, additive:**
  - **Configuration** (`schema_version` stays 2): `snap` on `relative` regions; `hash` in `Provenance`, whose `pack` grows to 65 characters; `bindings` in `show.json`; `default_scene` up to 130 characters; `description` and `hints` on every pack item; `categories` in the manifest; references in looks and categories at most 130 characters. The new fields have no default and are left out when absent, so existing documents, the migration's output and the clamp corpus's existing entries don't change; the corpus gains entries for them, appended.
  - **Client API** 1.4.0: the routes of D28 and their schemas (`ItemType`, `LibraryItem`, `ApplyResult`, `SceneApplied`, `ShowResetRequest`, `BackupManifest`), `keep_changes` in `SceneApplyRequest`, `editable` and `hash` in `PackInfo`, path parameters long enough for references, and the live channel's `event` ids up to 65 characters, for `event {kind: library}` with a pack id. `applyScene`'s answer changes from the show to `SceneApplied`, which is additive in practice because the route has only ever answered `501`. The node routes the new paths to `501` until RB-09's changes land; the JSON rule's exemption for the zip routes comes with them.
  - **Source link:** none; `packs.install` and `packs.remove` keep their shapes.
- **Documents:** [pack format](../specs/pack-format.md) (Accepted), [content](../architecture/content.md), [client API](../specs/client-api.md), [configuration model](../specs/config-model.md), [pipeline](../architecture/pipeline.md) (`snap`), [source link](../specs/source-link.md) (distribution), [effect specifications](../specs/effects/README.md) (new), [UI parity checklist](../specs/ui-parity-checklist.md) (where the content goes), [workflow](../process/workflow.md) and [M8](../runbooks/m8-release.md) (the gate in the publishing workflows), [ADR-0021](ADR-0021-content-packs.md) (its status line), [M3](../runbooks/m3-controller-core.md) (RB-09's changes).
- **Code follows** in the changes listed in [RB-09](../runbooks/m3-controller-core.md#rb-09-content-library). Applying needs RB-08's zones only for their surfaces, which the documents already hold.
- **Reset all without a default** moves a boundary by one LED at lengths that aren't a multiple of 3 (D20).
- **The first public binary**, `edge` images included, waits on 24 specifications and rewrites (D24), which change the goldens of the six moving modes and of the scenes that use them.
- **Residual licence risk:** an agent's training data may include LedFx's code; the isolated checkout and the maintainer's review (D23) reduce it, they don't remove it.
- **Not covered by CI:** installs of packs made by other tools than FOLO's export, restore across node versions (only one format exists), and the UI's gallery, which arrives with RB-11.

## Settled in the library service (RB-09 code change 3)

The service's implementation needed these choices, which D1 to D10 leave open. They are decisions of the implementation, confirmed by review of the pull request that landed it.

- **Reading at start checks structure and clamps, not compatibility.** A pack folder is validated as an install does (D4, D5) but its `folo` range and `requires` aren't checked, so a node downgrade or a removed dependency never hides a pack the user has.
- **An item `id` longer than 64 characters is a structural error,** because the clamper would truncate it and the id is the item's identity (references, `contents`).
- **Ranges that don't parse.** A `folo` that isn't a version requirement is a structural error (outside a development build, which skips the check); a `requires` entry that doesn't parse counts as not met (`missing_dependency`).
- **Ids made while clamping the manifest** use the item id `""`: the first 8 hexadecimal characters of the SHA-256 of `<pack id>::<n>`.
- **The order of an install's checks** is the archive and structure, `reserved_id`, `incompatible`, `missing_dependency`, `already_installed`, `library_full`.
- **`PUT` of an item** sets the item's `id` to the one in the path, whatever the body says; a path id of 0 or more than 64 characters is `400 bad_body`. An item of a type the path doesn't name is `404 not_found`.
- **A folder that failed its checks** is remembered by id: item writes to it answer `409 pack_unreadable` when it is a `local/*` pack, and every read answers `404`. A folder under `library/folo/`, or whose id is a built-in pack's, is skipped as a failure.
- **Removing an item** also removes its entry in the manifest's `previews`, and the preview file when no other item uses it.
- **Writes go through `library/.staging/`;** a replaced folder waits in `library/.trash/` until its replacement is in place, and a node that starts finds an interrupted replacement and puts the old folder back.
- **Events** are numbered in memory (the newest 256); a live connection is sent those after it connected.
- **The zip exemption** is for the method and path of each zip route (today `POST /library/packs`); a zip route sent anything else is `415 zip_required`, and every other mutating request keeps the JSON rule.
- **Sizes are checked on what is stored.** The library writes indented files, so a file that fits 1 MB as it came in can exceed it once stored; an install or item write whose stored file is over 1 MB, or whose canonical form is over 32 MB, is `422 structural_error`, and nothing is written. The library's 128 MB is counted in canonical form, item writes included (a write past it is `409 list_full`).
- **A newer version** is one whose SemVer precedence is higher: build metadata (`+a`, `+b`) doesn't make a version newer.
- **Pack ids that are Windows device names** (`con`, `aux`, …) as an author or a name are not valid pack ids, because the id is a folder path.
- **Removals and replacements leave different traces:** a removed pack's folder waits in `.trash/gone~…` and recovery deletes it; a replaced one waits under its own id and recovery puts it back when the replacement never arrived. Files are flushed to disk before the swap.

## Settled in applying and Reset all (RB-09 code change 4)

Applying needed these choices, which D11 to D15 and D21 leave open. They are decisions of the implementation, to be confirmed in review of the pull request that landed it.

- **A request's `roles` that names a surface the zone doesn't have** is `400 bad_body` and nothing is written or remembered. A remembered override that names a surface the zone has since lost is ignored, and its role is bound automatically.
- **An override naming a surface whose `role` another role has already bound** skips its role, as D12.4 says, and the role isn't tried again automatically.
- **Bodies are read strictly,** as the schemas' `additionalProperties: false` says: an unknown field or a wrong type is `400 bad_body`. An empty body is every zone for Reset all and a missing `zone` for an apply.
- **`bindings` is limited to 256 entries:** an apply that would add an entry past it is `409 list_full`.
- **The base is the copy clamped as a `Scene`,** so the stored base compares equal to the scene the show holds when the user changed nothing; a merge's theirs is clamped the same way, and it becomes the new base.
- **A merge keeps a role mine has even when it has no layers left,** and drops a role only in base that is in neither mine nor theirs.
- **The bases are kept after the show write.** A base that can't be written is logged and the apply stands; a later `keep_changes` on that scene answers `409 no_base`. Every write of `show.json` through the API (an apply, Reset all, `PUT /show`) removes the bases of scenes that left or lost their provenance, and the bindings of zones that no longer exist.
- **`keep_changes` into a scene another zone has active** writes a new scene, as D15 says, merged against the base of the scene it came from.
- **Writes of `show.json` that touch `applied/` are serialised** by one lock held from the show write through the base write and the prune, so one write's older view of the show never removes another's base. A base that can't be written removes the one it would replace, so a stale base is never merged against.
- **A zone that was deleted holds no scene:** its `active` entry doesn't stop an apply from writing in place.
- **`roles` holds at most 64 roles of at most 64 characters,** as `ApplyResult` does.
- **An apply that binds no role** (every role skipped, or the item has none) is refused with `409 no_surface` (`details.zone`, `details.skipped`) and writes nothing: the show keeps its revision and no base is written, so a zone's own scene is never replaced by one with no layers. This amends D11 and D12.5's "skipped roles are reported" for the case where none binds. In Reset all, a zone where the default scene binds no role is left as it is (its scene, `master` and `background`) and the others are reset; its entry in `results` has no `roles`, the roles it skipped in `skipped`, and the scene it already had active (empty if none). When no zone binds, Reset all answers `409 no_surface` (`details` of the first such zone) and writes nothing. The maintainer decided this in review of the pull request that landed applying; no new ADR is needed.
- **Orphan bases** left by an edit of `show.json` outside the API (a hand edit and `folo reload`) are removed by the next API write of the show.
- **Zones are read before the show's lock is taken,** so a zone edited at the same moment as an apply may be bound as it was; the next apply binds the new zone.
- **A failed `zones.json` write in Reset all** answers the error although `show.json` was written (D21's second reset repairs it).
- **A reference over 130 characters,** or one that names nothing, is `404 not_found` with `details.what` `scene`.
- **Reset all with a scene of the show as `default_scene`** makes it active in each zone (D11) and still restores `master` and `background`.

## Settled in backup and restore (RB-09 code change 5)

Backup and restore needed these choices, which D25 to D27 leave open. They are decisions of the implementation, to be confirmed in review of the pull request that landed it.

- **A backup holds all four documents;** one missing is `422 structural_error`. A document in a backup is at most 32 MB decompressed (D27 gives only the totals); a base or a pack's JSON file keeps its 1 MB, a preview its 2 MB.
- **The manifest is read strictly,** as its schema's `additionalProperties: false` says: a field it doesn't define, a missing one or a wrong type is `422 structural_error`. A `format` or `schema_version` above what this node reads is `422 incompatible`, judged before the rest of the manifest because a newer format may shape it differently; `details` are `what` (`format` or `schema_version`), `found` and `supported`. A document whose own `schema_version` is newer is `incompatible` the same way.
- **Packs are checked as an install checks them,** apart from the conflict and room checks, which compare against a library that is about to be replaced: the node's version against the pack's `folo` range, and `requires` against the backup's own packs and the built-in ones (`422 incompatible`, `422 missing_dependency`). The library's 100 packs and 128 MB (D1) are `422 structural_error`, as D27 says. A pack under `local/` is accepted, because local packs travel by backup (D26).
- **Paths are classified entry by entry** while the archive is read, so an entry that isn't `folo-backup.json`, a document, `library/<author>/<name>/<a pack entry>` or `applied/<64 lowercase hexadecimal characters>.json` ends the read at once, naming the path. That covers traversal (`..`, a leading `/`, a backslash), `secrets.json`, `clients.json`, `node.toml` and anything under `library/folo/`.
- **`restore/` holds the four documents, `library/` and `applied/`;** `restore.pending` is written beside it, in the data folder, once `restore/` is complete. The moves are the documents (a rename over the old file), then `library/` and `applied/` (the old folder removed, the new one renamed in), then the marker, then `restore/`. A move already made is not there any more, so the same code finishes an interrupted restore at start, before the first-run check and before the documents are read; a `restore/` without a marker never completed and is removed. A node whose recovery fails does not start.
- **The documents' revision is taken when they are moved:** the store holds its write lock and its documents from then until it has the new ones in memory, so each takes the revision after the one it had and no other write comes between. Applying's lock on writes of `show.json` is held as well, so no base is written meanwhile. The library is locked while its folder is swapped.
- **A failure before the marker leaves everything as it was** and removes `restore/`. From the marker on the restore is binding: a move that can't be made is logged and leaves the marker, the answer is still `204`, and the node goes on with the backup's state in memory (so a later write can't undo the moves already made) while the next start finishes the moves. Until then the library's folder on disk may be partly the old one. The files and directory entries of `restore/` are flushed before the marker is written.
- **One restore runs at a time,** before any other lock is taken, because the archive, the packs and the staged copies are held in memory together. A backup that would exceed a restore's 10,000 entries or 512 MB is refused when it is made (`409 library_full`).
- **Bases are accepted by their file name only;** their content isn't parsed or compared to the name, because applying already treats an unreadable base as absent. A pack installed while a restore runs is discarded by it, and a show that names packs the backup lacks is kept as it is: provenance only records where a copy came from.
- **An unfinished `restore/` that can't be removed at start** is logged and does not stop the node; a failure to finish moves behind a marker does.
- **A backup is read from the node as it is,** the documents from memory (so pending writes are included), the packs in their canonical form and the bases from `applied/` that are named as bases and at most 1 MB. Its `created` is the Unix time when it was made, `node_version` this node's version, and the file name the UTC date and time as `folo-backup-YYYYMMDDTHHMMSSZ.zip`.
- **Restore keeps the node's `local/my-presets`** by making it again, empty, when the backup has no such pack, because the node always has one (D1).
- **The restore body limit is 256 MB** on the route; the decompressed limits protect against an archive that declares false sizes, because they are counted on the bytes read.
- **Not covered by CI:** a restore interrupted by a real crash (the tests lay out `restore/` and its marker as a crash leaves them), and the 512 MB total on a real archive of that size (the counting is tested with smaller limits).

## Settled in the scene rewrites (RB-09 code change 8)

Putting a rewritten scene (D23) in a pack that is generated from the builders (D18) needed these choices. They are decisions of the implementation, to be confirmed in review of the pull request that landed it.

- **A rewritten scene's source is `scripts/rewritten_scenes.py`,** written by hand from its specification. `build_packs.py` takes the scene from there and nothing from the builder: not its layers, name, description or hints. The packs stay generated, so `build_packs.py check` still covers them.
- **D20 no longer applies to it.** Its layers are compared with the table of its specification (`tests/test_rewritten_scenes.py`), not with the builder's. Its `tests/golden/renderer/builtin-*.png` are rendered from the rewritten scene.
- **The studio keeps its own builders** until the switch-over removes `web/` ([RB-11](../runbooks/m4-interface.md)), so `tests/golden/builtins.json` still exports them. The studio's looks and the packs' rewritten scenes may differ from then on.
- **The rewritten scenes have no `tempo` hint:** their specifications give none, and hints are optional (D17).
- **`folo/effects` rises by a patch version** with each rewrite pull request (D17).

## Settled in the mode rewrites (RB-09 code change 8)

These are decisions of the implementation, to be confirmed in review of the pull request that landed it.

- **The rewritten moving modes are a package of their own,** `source/folo_source/effects/moving/`, one file per mode, written from the mode specifications alone. It takes a layer's target, smoothed level, time step and settings, and gives its cells; it reads no audio and no configuration.
- **Writing a mode and connecting it are separate changes.** Connecting it replaces the ported code in `source/folo_source/effects/visualizers.py`, which the implementer may not open (D23). Until then the engine draws the ported mode and its row in the list stays `specified`. All six are connected, and the ported code is gone; `visualizers.py` keeps the list of their names (`MOTION_MODES`) for the gate. A layer's moving state also starts over when its mode changes.
- **Each mode is tested against the reference values and rules of its specification** (`tests/test_moving_*.py`). The renderer goldens change only when a mode is connected.
