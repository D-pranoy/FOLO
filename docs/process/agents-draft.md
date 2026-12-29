# Draft: AGENTS.md for the rebuilt system

Status: Draft

This is the text that replaces the studio parts of `AGENTS.md` when [RB-11](../runbooks/m4-interface.md#rb-11-user-interface) step 15 retires `web/` and `studio.py`. Until then, `AGENTS.md` is the guide.

**When step 15 lands:**
1. Copy everything below the line into `AGENTS.md`, and make its links relative to the repository root (`../architecture/…` becomes `docs/architecture/…`, `../../crates` becomes `crates`).
2. Keep from the old file, as they are: "Source of truth", "Reviewing documents with EGM", "Outside the repo", "Files" and the machine-specific notes.
3. Settle the points marked **Open**.
4. Check every command and path against the code again, and delete this file.

It is short on purpose. What a part does and why is in the architecture and specification documents; this guide says where things are, how to run them, and what must not break.

---

# AGENTS.md

## What this is

**FOLO** ("Fear of lights out") drives Philips Hue, WLED and Hyperion lights from sound and screens. It has four programs:

| Program | Language | Where | Does |
|---|---|---|---|
| `folo`, the node | Rust | `crates/` | Zones, scenes, devices, sources, the API; serves the UI. Runs as a controller or as a source |
| `folo-source`, the effect engine | Python | `source/folo_source/` | Audio, beat, now playing, effects. The node starts it |
| `folo-capture`, the capture agent | Rust | `crates/folo-capture*` | Reads the screen for screen sync. The node starts it on demand |
| The UI | Svelte, TypeScript | `ui/` | Built into the node |

Read first: [architecture overview](../architecture/overview.md), then the document of the part you change. The [roadmap](../roadmap.md) and the status lines of the [run books](../runbooks/README.md) say what is built.

## Commands

Python runs through uv, Rust through the toolchain pinned in `rust-toolchain.toml`, and the UI needs Node.js 22. On Windows, Rust needs Visual Studio's C++ build tools, and `OPENSSL_SRC_PERL` must point to Strawberry Perl's `perl.exe`.

**Run it**

| Task | Command |
|---|---|
| Set up | `uv sync`, then `npm ci` in `ui/` |
| Build the UI into the node | `npm run build` in `ui/`, then `cargo build -p folo-node -p folo-capture` |
| **Demo mode:** made-up music, screen and devices. Nothing real can be reached. Use this for development | `uv run cargo run -p folo-node -- run --demo` (port 8778) |
| A node with settings of its own | `uv run cargo run -p folo-node -- --home <folder> --port 8778` |
| Status, reload | `… -- status [--json] --home <folder> --port 8778`, `… -- reload --home <folder> --port 8778` |
| The UI's development server | `npm run dev` in `ui/` |

`uv run` puts `folo-source` on the `PATH`, where the node looks for it after its own folder. The flags, variables, folders and exit statuses are in the [control plane](../architecture/control-plane.md#command-line).

In Windows PowerShell, set a variable first (`$env:FOLO_E2E = "1"`) and then run the command.

**Check it**

| Task | Command |
|---|---|
| Python: lint, format, types, tests | `uv run ruff check .`, `uv run ruff format .`, `uv run pyright`, `uv run pytest` |
| Rust: format, lint, tests | `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` |
| UI: lint, types, unit tests, browser tests | `npm run lint`, `npm run check`, `npm test`, `npm run e2e`, in `ui/` |
| The node with the real engine | `FOLO_E2E=1 cargo test -p folo-node`, with `folo-source` on the `PATH` |
| Contracts and drift of generated code | `uv run python scripts/contracts.py check`, then `npm run check:types` in `ui/` |
| The API against its contract | `uv run python scripts/conformance.py api --node target/debug/folo` (starts a node in demo mode) |
| The client library against a node | `FOLO_NODE=<folo binary> uv run pytest tests/test_client_library.py` |
| The built-in packs, the third-party notices | `uv run python scripts/packs.py check`, `uv run python scripts/notices.py check` |
| The clean-room gate | `FOLO_RELEASE_GATE=1 uv run pytest tests/test_clean_room_gate.py` |

**Regenerate.** Generated files are committed and never edited by hand. CI fails when they are out of date.

| After changing | Run |
|---|---|
| `specs/` | `uv run python scripts/contracts.py generate` |
| How something renders, on purpose | `uv run python scripts/make_golden.py [--only …]`, and say why in the pull request |
| Projection images | `cargo test -p folo-geometry` with `FOLO_BLESS=1` |
| `ui/src/styles/tokens.css` | `npm run tokens` in `ui/` |
| A rewritten built-in scene (`scripts/rewritten_scenes.py`) | `uv run python scripts/build_packs.py generate`. Until step 15 this reads the other scenes from `web/studio.js`. After it, edit `packs/` by hand and run `uv run python scripts/packs.py stamp`; `scripts/packs.py check` finds what is out of date |

Tests that need something from the system are skipped without it. A variable turns the skip into a failure, as CI does: `FOLO_PULSE_TESTS`, `FOLO_DBUS_TESTS`, `FOLO_PIPEWIRE_TESTS`, `FOLO_EGL_TESTS`, `FOLO_OPENSSL_TESTS`.

## Safety rules

- **Never test on someone's lights, bridge or live configuration without their consent.** Use demo mode, or a home folder and a port of your own. The full rules are in the [testing policy](testing-policy.md#live-device-safety-rules).
- **A first run imports `studio.json`** from the home or the folder it is started in, and drives the strip that file names as soon as someone has answered the photosensitivity warning. Don't start a node with a new home in a folder that holds a real one.
- **Flashing light can cause seizures.** The flash limiter is off by default. Turn it on for every test on real lights. Never weaken it, and never let a change switch it off by itself ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md) D6).
- **The photosensitivity warning** is ADR-0033 D5's text, word for word, wherever it appears in full: in the UI, the README and the guides.
- **Before a step that deletes or overwrites** someone's settings: a backup, and a check that it can be read. Never delete a `studio.json`.
- **Fakes first.** Each provider has a fake device in its `testing` module: `FakeHyperion`, `FakeDevice` for WLED, `FakeBridge` for Hue. The effect engine and the capture agent have made-up inputs too: `folo-source --demo`, and `folo-capture --backend synthetic` or `replay:<file>`.
- **Discovery reaches the network.** Tests use fake browsers. The conformance run leaves the request out.
- **Never press play, pause, next or previous** on a person's real player in a test.
- **Secrets** (`secrets.json`, `master-key`, invites, client keys, launch tokens, the portal's restore token) never go into a log, an error, an answer or a test's output.
- **Screen pictures** never go to a log, a file, the API or another machine. Only the small canvas of a zone is published.

## How it fits together

```
folo-source ──surfaces, signals──► folo ──► compositor → ambient light → projection → adapters → Hyperion, WLED, Hue
folo-capture ──screen frames─────► folo ──► folo-source (the Screen effect)
a source node ──Noise link───────► folo (controller)
the UI and other clients ◄──API, live channel──► folo
```

### The node (`crates/`)

| Crate | Holds | Document |
|---|---|---|
| `folo-node` | The program: command line, run, API, live channel, output task, pairing | [control plane](../architecture/control-plane.md), [client API](../specs/client-api.md) |
| `folo-settings`, `folo-store`, `folo-identity` | `node.toml` with variables and flags; the documents and secrets; the node's key and id | [configuration model](../specs/config-model.md) |
| `folo-supervisor` | Starts and watches the engine and the capture agent; the node's end of every source's link; what each source is told to draw (`config.rs`) | [supervision](../architecture/control-plane.md#supervision) |
| `folo-pairing`, `folo-discovery` | Invites, join requests and the Noise handshake; mDNS | [source link](../specs/source-link.md), [pairing](../specs/pairing-and-connect.md) |
| `folo-library` | Packs, applying scenes, backups | [content](../architecture/content.md), [pack format](../specs/pack-format.md) |
| `folo-controller`, `folo-compositor`, `folo-geometry`, `folo-adapters` | The output, step by step. No clock and no tasks: every call takes the time | [pipeline](../architecture/pipeline.md#controller-stages), [spatial model](../architecture/spatial-model.md), [capabilities](../architecture/capabilities.md) |
| `folo-provider`, `folo-provider-hyperion`, `-wled`, `-hue` | The provider interface with its sender; the devices | [providers](../architecture/providers.md), [integrations](../integrations/hue.md) |
| `folo-capture-core`, `-windows`, `-linux`, `folo-capture` | Screen capture | [display capture](../integrations/display-capture.md) |
| `folo-update`, `folo-update-apply` | Versions, the manifest and its checks; downloading, applying and rolling back, with the launcher of the archives | [updates](../architecture/updates.md) |
| `folo-protocol`, `xtask` | Generated types, the clamper, frames; the generator | [specifications](../specs/README.md) |

In `folo-node`, `server.rs` has the routes and the request checks, `api.rs` the documents, `output.rs` the output task, `live.rs` the live channel, `source_links.rs` the controller's side of pairing and `join.rs` the source's, `switching.rs` the role switch, `flash_warning.rs` the held output, `ingest.rs` the frames of other programs and `updates/` the update service.

### The effect engine (`source/folo_source/`)

| Folder | Holds |
|---|---|
| `inputs/` | Audio (WASAPI on Windows, PulseAudio on Linux), media sessions, the screen, generators |
| `signals/` | The beat tracker |
| `effects/` | The effects and their registry |
| `surfaces/` | A surface's stack of layers |
| `runtime/` | The executor, the engine as the node runs it, logs, stopping |
| `publish/` | Frames, and the link to the node |
| `contracts/` | Generated models and the clamper |
| `migration/` | The `studio.json` reader and its migration |

### The UI (`ui/src/lib/`)

`api/` is the client and the live channel, `stores/` the documents and the edit flow, `logic/` pure functions with tests, `canvas/` and `render/` the drawing. `pages/`, `panels/`, `zones/`, `devices/`, `sources/`, `system/` and `wizards/` are the screens. `access/` is signing in, scopes, client devices and remote access, and `hosts/` the list of other controllers. `wizards/screen/` is the screen-sync wizard (`#/sources/screen/<source>`) and the zone banner; they read `SourceLive.screen` only and never subscribe to `surface:` or `target:` topics ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D9). Read [user interface](../architecture/ui.md) and [visual design](../specs/visual-design.md) first.

### Contracts (`specs/`)

JSON Schemas, OpenAPI and AsyncAPI. Python, Rust and TypeScript types and the Python client library (`clients/python/`) are generated from them. The prose in `docs/specs/` and these files must agree, and tests compare them.

## What must not break

- **Clamp, never reject.** A document's values are clamped to their limits. Only a structural error refuses it. The Python and the Rust clamper must agree on `tests/corpus/`.
- **Parity.** A migrated setup sends Hyperion the same bytes as the studio did. The golden files hold this. A speed-up must not change a byte.
- **Documents are replaced, never changed in place.** The engine and the output cache by object and revision.
- **One writer.** Write documents through `Store::update`, so that revisions and `If-Match` work.
- **The order of the join request's messages** ([ADR-0045](../decisions/ADR-0045-join-request-verification.md)). Each side fixes its number before it learns the other's. No key is kept before both people have confirmed.
- **Only changed frames are sent,** plus a keepalive inside the device's timeout. A release must be harmless when nothing runs.
- **A device that is slow or gone** holds up only itself: no blocking work on async threads or under the output's locks.
- **The UI is quiet at rest.** Draw only on new data, input or a resize. No CSS animation at rest. Only `Panel` blurs, and never one inside another.
- **Clean-room.** Never open LedFx's source for this project. What the moving modes and the LedFx-inspired scenes draw is written in their [specifications](../specs/effects/README.md) only, not here.

## Conventions

- **Documents first:** change the decision, specification or architecture before the code, in the same pull request ([workflow](workflow.md)). An accepted ADR isn't edited; a new one replaces it.
- **Branches and commits:** `<type>/<short-topic>`, Conventional Commits, squash merge.
- **A new API route** goes into `specs/openapi.yaml` and the [client API](../specs/client-api.md) first. A new route that changes something needs `admin` unless the scope list says otherwise.
- **A new setting** needs its variable and flag in the [control plane](../architecture/control-plane.md#settings-layering); a test checks this.
- **Colours:** the built-in looks use Deep Night: `#0033CC`, `#000080`, `#4B00FF`, `#FF3399`, `#FF00FF`, `#800080`, `#8F00FF`, `#4B0082`. Lows are blue, mids pink, highs violet.

## When something is wrong

- `folo status` shows the engine, the capture agent, the folders and the log file. The log is JSON lines, with the workers' lines in it.
- **"the effect engine (folo-source) can't start":** start the node with `uv run`.
- **`/` says the build has no UI:** build `ui/` first, then the node.
- **A dark strip:** go through [troubleshooting](../guides/troubleshooting.md#a-dark-strip-and-everything-else-works). A new home stays dark until someone has answered the photosensitivity warning (`folo flash-warning`).
- **Hyperion shows another source:** see the priorities in Devices, or in `serverinfo`.

## Not tested on real hardware

The run books' status lines say which live verification is open. Until a run book says otherwise, treat every provider, the flash limiter, screen capture and Linux audio as tested on fakes only.
