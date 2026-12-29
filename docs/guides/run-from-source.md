# Run FOLO from source

Status: Accepted

How to run the rebuild's node (`folo`) with the new UI from a checkout of `v1`, and how to bring over the settings of the FOLO studio. There are no installers yet ([M8](../runbooks/m8-release.md)).

**Where this stands:**
- The new UI is partial ([RB-11](../runbooks/m4-interface.md) has the status). The studio (`studio.py`) stays the complete interface until the UI reaches parity. Where the UI has no screen yet, the other guides give [the request to send](api-requests.md).
- The Hyperion, WLED and Hue outputs are tested against fake devices. Read the [live-device safety rules](../process/testing-policy.md#live-device-safety-rules) before pointing the node at real lights.

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning.

## What you need

| Tool | Notes |
|---|---|
| Git | |
| [uv](https://docs.astral.sh/uv/) | Installs Python 3.13 and the locked packages |
| [rustup](https://rustup.rs/) | The version is pinned in `rust-toolchain.toml` |
| [Node.js](https://nodejs.org/) 22.12 or newer | Builds the UI |
| Windows: Visual Studio C++ build tools and [Strawberry Perl](https://strawberryperl.com/) | The build compiles its own OpenSSL. The Perl that comes with Git can't do it: set `OPENSSL_SRC_PERL` to Strawberry's `perl.exe` |
| Linux: a C compiler, `pkg-config`, OpenSSL's development files and `libpulse0` | `libpulse0` is for audio capture |

## Build

Build the UI first: the node embeds `ui/dist` when it is compiled.

```
uv sync
cd ui
npm ci
npm run build
cd ..
cargo build -p folo-node -p folo-capture
```

On Linux, `folo-capture` needs its `portal` feature to capture the screen ([display capture](../integrations/display-capture.md)); the command above builds it without.

## Run

> **Before the first run, read [Move from `studio.json`](#move-from-studiojson).** A first run imports the first `studio.json` it finds, in the node's home and then in the folder you start it from. Started from the root of a studio checkout, as below, that is your live file, and with Hyperion on in it the node drives your strip as soon as the photosensitivity warning is answered.

`uv run` puts the effect engine (`folo-source`) on the `PATH`, where the node looks for it. Give the node a home folder of its own, outside the checkout:

```
uv run cargo run -p folo-node -- --home <folder> --port 8778
```

Open http://127.0.0.1:8778/. A node drives no light until you answer the photosensitivity warning there, or with `folo flash-warning --limiter on` (or `off`). The node listens on loopback only. Stop it with Ctrl+C: it releases the lights it was driving.

**After an update, your lights may stay off once.** The first version that holds its output asks on every setup, also on one that has driven your lights for a while, because nothing tells it that somebody has read the warning ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) D7). Zones still show as active and devices as connected. The page opens at the warning, and the log and `folo status` say the same. Answer it once and the lights come back, with every zone as it was.

`--port 8778` keeps it clear of the studio, which uses 8777. Without `--home` the node uses your user folders ([control plane](../architecture/control-plane.md)).

```
uv run cargo run -p folo-node -- status --home <folder> --port 8778
```

## Move from `studio.json`

The node reads a studio configuration once and writes its own documents. It never changes `studio.json`. The steps, what you get and how to go back are in [Move from the studio](../operations/migrate-from-studio.md).

**Before you start:**
- **Close the studio.** The studio and the node would both drive the same strip.
- **The import turns Hyperion on when the studio had it on,** so the node drives the strip as soon as the photosensitivity warning is answered, or as soon as it runs when it was answered before. To look first, import a copy of `studio.json` in which `hyperion.enabled` is `false`.
- **A first run imports by itself:** a node with no documents takes the first `studio.json` it finds in its home, then in the folder you start it from. Started from the root of a studio checkout, that is your live file.

The imported zone has the flash limiter **off**, unless you chose it for all zones when you answered the photosensitivity warning, or the zone it replaces had it on. If anyone needs it, use [the safe order](../operations/migrate-from-studio.md#the-safe-order-with-the-lights-off-first) instead.

To import on purpose, with the node stopped, and after a [checked backup](../operations/backup-and-restore.md#check-a-backup) if the node has settings already:

```
uv run cargo run -p folo-node -- config import <path to studio.json> --home <folder>
```

## Lights

The migrated zone drives Hyperion. Add other devices on the page's **Devices** section:
- [Set up WLED and Hyperion](wled-and-hyperion.md)
- [Set up Philips Hue](hue.md)
- [Zones, scenes and presets](zones-and-scenes.md)

To try FOLO without any lights, run `uv run cargo run -p folo-node -- run --demo`. It makes up its own music and devices, listens on port 8778, and can't reach real ones ([demo mode](../process/testing-policy.md#demo-mode)).

## If something is wrong

| What you see | Check |
|---|---|
| `/` says the build has no UI | Run `npm run build` in `ui`, then build the node again |
| The status shows no `folo-source` | Start the node with `uv run`, so the engine is on the `PATH` |
| Exit status 3 | Another node holds that home folder |
| The port is taken | The studio or another node is running: pick another `--port` |
| A dark strip | [Troubleshooting](troubleshooting.md#a-dark-strip-and-everything-else-works) |
