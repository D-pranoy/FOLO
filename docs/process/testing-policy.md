# Testing policy

Status: Accepted

Decided in [ADR-0024](../decisions/ADR-0024-testing-strategy-and-device-safety.md).

## Test layers

| Layer | What | Where |
|---|---|---|
| Unit | Pure logic in every language | Every PR |
| Golden | Renderer frames from synthetic audio (seeded); migration outputs; projection images; packet bytes (HueStream, DDP, DNRGB); black-bar detection | Every PR |
| Contract | OpenAPI and AsyncAPI conformance against the Rust and Python implementations (the generated API requests use a fixed seed on a PR and a random one on `v1`); Python and Rust clamping agree on a shared corpus | Every PR |
| Integration | The node with fakes: Hyperion JSON server, WLED UDP receiver, Hue bridge double (REST plus `openssl s_server` DTLS-PSK), multi-node source links | Every PR |
| End to end | Playwright against a node in demo mode (synthetic audio, fake providers); Chromium and WebKit; phone, tablet and desktop sizes with touch emulation | Every PR, once the UI exists |
| Packaging | Install, upgrade and uninstall matrices (Windows NSIS; deb, rpm and Arch in containers); update dry-runs | Release builds and nightly |
| Live verification | Real devices and real sessions, by maintainers | Before each milestone closes and before releases |

## Demo mode

`folo run --demo` starts a controller with:
- a synthetic audio input (deterministic music-like signal), a fake media session, and a synthetic screen input (the capture agent's synthetic backend)
- **fake providers** on free loopback ports: a Hyperion with 120 LEDs, a WLED strip with 60, and a Hue bridge with a lamp and a gradient strip
- a **seeded configuration** in a new temporary home, removed when the node stops: the music zones "Living room" (Hyperion) and "Shelf" (WLED), and the screen zone "TV" (Hue)

**It can't reach a real setup:**
- Discovery finds the fakes and sends nothing to the network. A provider at any other address is refused, also one on this computer.
- It listens on `127.0.0.1` only, on port 8778 unless `--port` says otherwise. `--log-level` is the only other flag it takes; `--home` and the rest are usage errors, and the `FOLO_*` variables are ignored.

**The photosensitivity warning** is unanswered in the demo, but holds nothing back: only simulated devices are driven ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) D19).

**The effect engine's half** is `folo-source --demo`, which the node passes on. A synthetic player stands in for the audio capture and the media sessions, so nothing of the computer's own sound, apps or players is read, listed or controlled, and no sound plays:
- three songs with known tempos (120, 92 and 140 BPM), one after another, with the same samples and packets on every run
- each song has a title, an artist, an album and a cover with its own colours
- play/pause, next and previous act on that player; while it is paused no audio comes, as from an output's loopback
- the inputs listed are "Demo speakers", "Demo microphone" and the app "Demo Player"; another source is reported as `waiting`

Demo mode is used for end-to-end tests, the conformance harness and the client library's tests against a node (`scripts/conformance.py api --node`), documentation screenshots and UI development. The harness also leaves out `discoverProviders`, whose requests look for devices on the network.

## Live-device safety rules

1. **Never** test against someone's live configuration or devices without their consent. Use a separate home folder (`--home`, which holds its own settings and data) and a separate port (`--port`) for experiments.
2. **Announce** what will change on a device or bridge (pairing, entertainment configurations, segments, settings) before doing it.
3. Start at **low brightness** with **one target at a time**. Turn the flash limiter on: it is off by default ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)).
4. **Release** devices afterwards: stop streams, clear priorities, restore settings you changed. Confirm the user's configuration is untouched.
5. Hue: stop Hue Sync (or any other streaming app) before a streaming test. Never take over another app's stream without the device owner's confirmation.
6. Bridges and controllers can only be changed while their owner can observe the result.

## Testing without sound or devices

- **Beat tracker:**
  - Synthesise songs with known beat times: kick, snare, hats, a bass line and a chord per bar; 60–180 BPM; four-on-the-floor, rock, swung hip-hop, tempo drift, breakdowns.
  - Feed the analyzer and tracker the same 480-frame packets, and score fired beats against the true ones (±70 ms) plus bar starts.
  - Music without a steady beat (pads, random piano notes, speech-like bursts) must **never lock**.
- **App capture:** play an inaudible tone (18.5 kHz at −70 dBFS) from a process with a distinctive name. "Only" that app must show the tone, and "except" that app must show silence (−120 dB).
- **In the UI:** replace the audio input with a fake that streams synthetic songs at real-time pace (no sound plays). Check the tempo pill, the Music panel and beat layers.
- **Speed-ups must not change output:** run the old and new implementations on the same packets with seeded randomness, and compare frames, levels and spectra, including silence, gains up to +54 dB and every mode.
- **CPU comparisons** need long or repeated runs (`time.process_time()` ticks in 15.6 ms steps on Windows).
- **Player controls:** never press play/pause, next or previous on someone's real player during tests. Use a fake media session.

## Golden files

- Regenerate goldens only when behaviour is meant to change, and say why in the PR.
- Review image goldens (stacked frames rendered as PNGs) visually.
- **Renderer goldens** (`tests/golden/renderer/`) are v1 configurations rendered through the engine's surface renderer. The five with the ambient light also use `tests/ambient_light.py`, the reference the controller's light (`folo-compositor`) is checked against.
- **Projection images** (`tests/golden/projection/`) are written by the Rust tests, not by `scripts/make_golden.py`, only while `FOLO_BLESS=1` is set; without it they are compared.
- Synthetic inputs and recorded fixtures are committed. Recordings of real audio or screens are never committed.
