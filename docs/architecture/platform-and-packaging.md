# Platform and packaging

Status: Accepted · Implementation: Partial (the frozen effect engine, `packaging/folo-source.spec`; the headless and portable archives, `scripts/archives.py`; the systemd units and the PKGBUILD; the Docker image, not published. No desktop app, Windows service, installers, deb, rpm or AppImage)

Decided in [ADR-0017](../decisions/ADR-0017-desktop-app-tray-autostart-and-service.md) and [ADR-0018](../decisions/ADR-0018-packaging-and-supported-platforms.md). Release automation is in [ADR-0019](../decisions/ADR-0019-ci-cd-versioning-and-releases.md).

## Supported platforms

| Tier | Platforms | Meaning |
|---|---|---|
| **Tier 1** | Windows 11 x64; Ubuntu 24.04 LTS (KDE and GNOME, Wayland); Arch Linux and derivatives such as CachyOS (KDE Plasma, Wayland) | CI-tested and release-blocking |
| **Tier 2** | Windows 10 22H2; Ubuntu 22.04; Debian 12+; current Fedora; X11 sessions (no screen capture in v1) | Built and smoke-tested; best effort |
| **Docker** | linux/amd64, linux/arm64 | Controller image |
| **Later** | Windows on ARM, Android client | See the [roadmap](../roadmap.md) |

## Desktop app (Tauri v2)

- **Tray icon** whenever the app runs. Its icon shows status (ok, warning, off, updating). The menu offers Open, Lights on/off, Start at sign-in, Join a controller (source role), Updates and Quit.
  - On Linux, tray click events aren't available; only the menu works. GNOME needs the AppIndicator extension.
- **Taskbar button** while the window is open. Closing the window hides to the tray (a setting, on by default). `--minimized` starts in the tray. Only one instance runs at a time.
- **Start at sign-in** is opt-in. It is per-user (HKCU Run on Windows, XDG autostart on Linux), set explicitly rather than through the plugin's machine-wide default. It can be changed from the installer and from the UI through the app's local bridge.
- **Node management:**
  - If no node answers on loopback and none is installed as a service, the app starts its bundled node as a managed launch (`--managed`, [settings layering](control-plane.md#settings-layering)) and restarts it if it crashes.
  - The app stops the node when the app exits.
- **Hosts:** a built-in screen for adding, listing and switching controllers. Client keys are stored in the operating system's credential store.
- **Portable mode:** a `portable.ini` file next to the executable keeps all data in `.\data`, and the service option is hidden.

## Services

System services start the node with `--service`, which picks the service folders ([folders](control-plane.md#folders)). The Linux user unit runs as the signed-in user and uses that user's folders, so it does not.

- **Windows:** the node runs as a Windows service through the `windows-service` crate:
  - name `FOLO`, delayed automatic start
  - restarts after failures (5 s, three times, counter reset daily)
  - data in `%ProgramData%\FOLO`
  - The service account is decided by a verification step: a virtual service account if loopback audio capture works under it, otherwise LocalSystem.
- **Linux:** the units are in `packaging/linux/`. They run the node from `/usr/lib/folo`, restart it after a failure and leave it stopped after exit status 2 (a usage error) or 3 (another node holds the home).
  - `folo.service` is a **systemd user unit**: it runs the node with a local source and can capture audio from the user's PipeWire. It restarts after 5 s, and gives up after five starts in five minutes. Its hardening is limited to what the audio capture and the capture agent, which inherits it, can run under: no file-system or user namespaces, no ban on executable memory or on real-time scheduling.
  - `folo-controller.service` is a system unit for headless controllers, running as user `folo` with data in `/var/lib/folo`. It restarts after 10 s for as long as it fails: nobody may be there to start it, and an address it listens on can come up late.
    - The user comes from a `sysusers.d` entry, and the folder (mode 0700) from the unit's `StateDirectory=`.
    - As in the [Docker image](#docker-controller), the role is `controller` and the local source is off, set through `FOLO_*` variables in the unit. `systemctl edit folo-controller` can change them.
    - It is sandboxed: a read-only system, no home folders, no devices, no capabilities, and network sockets only.
  - The capture agent is a user unit named `app-<app-id>-capture.service`, `PartOf=` and `After=graphical-session.target`. Reserved with service mode: the node starts the agent itself until RB-19 and RB-20 decide how a unit gets the node's launch token ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D2).
- **Default for desktops is user mode** (start at sign-in, if enabled). Service mode suits headless controllers and audio-only sources, because **screen capture needs a signed-in session** ([display capture](../integrations/display-capture.md#where-capture-runs)).

## Artifacts per release

| Platform | Installable | Portable |
|---|---|---|
| Windows x64 | NSIS installer (`FOLO_<v>_x64-setup.exe`) | `FOLO_<v>_x64-portable.zip`; headless `folo_<v>_windows_x64.zip` |
| Linux x64 and arm64 | `.deb`, `.rpm`; Arch package `folo-bin` (AUR, repackaging the release tarball) | `.AppImage`; headless `folo_<v>_linux_<arch>.tar.gz` |
| Docker | `ghcr.io/d-pranoy/folo:<v>` (amd64, arm64) | n/a |
| All | `SHA256SUMS`, `latest.json`, `folo-update.json`, `.sig` files, provenance attestations | |

## Archives

`scripts/archives.py` puts the headless and portable archives together from programs that are already built, and checks them. Each holds one folder, named like the archive without its suffix:

| In the folder | Archives | What it is |
|---|---|---|
| `folo` (`folo.exe`) | all | The **launcher**, which starts the version that `launcher.json` names |
| `launcher.json` | all | The version and its program ([specification](../specs/archive-install.md#launcherjson)) |
| `portable.ini` | Windows portable | Keeps the data in `data` beside it ([folders](control-plane.md#folders)) |
| `systemd/user/folo.service`, `systemd/system/folo-controller.service`, `sysusers.d/folo.conf` | Linux | The [units](#services), for the Arch package and for installing by hand. They expect the folder's content in `/usr/lib/folo` |
| `versions/<version>/` | all | Everything of that version: the rows below |
| … `folo`, `folo-source`, `folo-capture` (`.exe` on Windows) | all | The node, with the effect engine and the capture agent it looks for beside itself |
| … `_internal/` | all | The frozen engine's modules, the metadata and licences of its packages, and the contracts' schema file |
| … `install-type` | all | The [marker](../specs/update-manifest.md#install-type-marker): `linux-headless`, `windows-headless` or `windows-portable` |
| … `LICENSE`, `THIRD_PARTY_NOTICES` | all | Licences |

- These installs update themselves: an update adds a folder to `versions/` and the launcher changes over ([archive install](../specs/archive-install.md)). Where the node may only read its folder, as `folo-controller.service` may only read `/usr/lib/folo`, an admin updates it.
- The node looks for `portable.ini` beside the launcher, so a portable install keeps its data folder over an update.
- **The check** refuses everything else. That includes files the freeze shouldn't have left in `_internal/` (the installer's files with the repository's path, `.env`, tests, sources), text files there that hold a folder of the building computer, programs and modules that aren't 64-bit ones for the archive's system and architecture, links that lead outside or through another link, names that Windows doesn't take, and libraries that are neither in the archive nor certain to be on the system ([Linux](#linked-libraries), [Windows](#windows-runtime-libraries)).
  - **What it doesn't see:** delay-loaded DLLs, libraries that a program loads while it runs (libpulse, a dependency of every package, and libEGL, which the capture agent can do without), and a system library that is there but too old, such as glibc.
  - A package that the engine starts to use is added to `PACKAGES` in the script.
  - The check doesn't look for paths inside programs: Rust puts the folder of cargo's registry into panic messages ([RB-23](../runbooks/m8-release.md#rb-23-release-pipeline) step 1).
- The same programs give the same bytes: files belong to root and carry the time in `SOURCE_DATE_EPOCH`, which a release sets to its commit's.
- The portable archive gets the desktop app with RB-19. Until then it holds the node alone.
- `SHA256SUMS` lists every file of a release, as `sha256sum -c` reads it. The script refuses to write one for a folder with folders in it.
- `scripts/notices.py check --release` must pass before an archive is published ([RB-24](../runbooks/m8-release.md#rb-24-documentation-completion) step 5): it checks that `THIRD_PARTY_NOTICES` has every licence text.

## Running a build without a package

Until the packages exist (RB-19 to RB-23), `cargo build` makes the `folo` binary and the capture agent, and no more. What the node needs:

- **The UI** is inside the binary only if `ui/dist` existed when it was built ([ADR-0035](../decisions/ADR-0035-serving-the-client-api.md) D7): run `npm ci` and `npm run build` in `ui/` before `cargo build`. Without it, `/` answers with a page that says so.
- **The effect engine**, `folo-source`, is a Python program. The node runs it from its own folder, or else from the `PATH` ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D9). `uv sync --locked --no-dev --no-editable` in the repository installs it into `.venv`; put `.venv/bin` (`.venv\Scripts` on Windows) on the node's `PATH`. Without the engine the node still runs and serves its UI, but nothing follows audio or the screen, a `studio.json` isn't imported, and the log says that the engine can't start.
- **The capture agent**, `folo-capture`, is looked up in the same two places. On Linux, capturing a real screen needs its `portal` feature ([display capture](../integrations/display-capture.md#linux-wayland)).

Release builds freeze the engine instead ([RB-23](../runbooks/m8-release.md#rb-23-release-pipeline) step 1).

## Windows installer (NSIS)

- **Install mode:** `perMachine` (Program Files), because installing a service needs administrator rights. WebView2 uses `embedBootstrapper`.
- **Prompts** (in the `NSIS_HOOK_POSTINSTALL` hook, with `/SD IDNO` defaults for silent installs):
  1. "Run FOLO as a background service? It starts with Windows, before sign-in. Screen sync works only after you sign in."
  2. "Start the FOLO app when you sign in?"
- **Flags for silent installs:** `/SERVICE=0|1`, `/AUTOSTART=0|1`. Updates (`/UPDATE`) skip the prompts and keep the earlier choices, which are stored in `HKLM\Software\FOLO`.
- **Hooks:**
  - `PREINSTALL` stops the service and any running node or worker processes, so files can be replaced.
  - `PREUNINSTALL` stops the service; it removes the service and the start-at-sign-in entry unless this is an update.
- **Firewall:** a Private-profile rule is added only when remote access is first turned on, after the user confirms in the UI.

### Windows runtime libraries

- Windows brings the Universal C Runtime, but not the Visual C++ runtime (`vcruntime140.dll`). Rust links that one by default, and a program that needs it doesn't start on a fresh Windows.
- **Provisional:** release builds have it built into the node and the capture agent, with `-C target-feature=+crt-static` in the build job's environment. The alternative is Microsoft's DLL beside them, which its terms allow, as one more file to keep current. Built in, the runtime's fixes also need a FOLO release.
- The effect engine brings the copy that Python ships, in `_internal/`, where the other programs don't find it.
- `packaging/windows/libraries.txt` lists the system's DLLs that the programs may use. `scripts/archives.py` refuses a program that needs another one which isn't beside it.

## Linux packages

- **deb and rpm:**
  - Units are installed **disabled**, to `/usr/lib/systemd/{user,system}/`.
  - The node and its workers go to `/usr/lib/folo/`.
  - `postinst` runs `systemctl daemon-reload` only (Debian policy: no interactive prompts).
  - The app's first run asks about the background service and start at sign-in.
  - Runtime dependencies: the [linked libraries](#linked-libraries), `libpulse0` (loaded for audio capture, [ADR-0031](../decisions/ADR-0031-linux-audio-capture.md); `pulseaudio-libs` in the rpm), `xdg-desktop-portal` (plus the KDE or GNOME backend), `libwebkit2gtk-4.1`, `libayatana-appindicator3`.
- **Arch / AUR:** `packaging/arch/PKGBUILD` for `folo-bin`. It repackages the signed release tarball, ships the same units and depends on the packages of the [linked libraries](#linked-libraries), `libpulse`, `xdg-desktop-portal`, `webkit2gtk-4.1` and `libayatana-appindicator`. `packaging/arch/check.sh` validates it with `makepkg` and `namcap` in an Arch container, in CI and by hand.
  - It puts the node and workers from the [archive](#archives)'s version folder in `/usr/lib/folo`, without the launcher, links `/usr/bin/folo` to the node, and writes the install type `aur`.
  - The checksums in the repository are zeros, so it refuses to build until a release's are filled in.
  - A beta's version loses its hyphen, which pacman doesn't allow: `1.2.0-beta.1` becomes `1.2.0beta.1`.
- **AppImage:** start at sign-in uses an XDG entry with the `$APPIMAGE` path, with a warning if the file moves. It links the system's libpipewire.
- Builds are compiled on Ubuntu 22.04 runners for a low glibc baseline. Provisional ([ADR-0054](../decisions/ADR-0054-the-linux-capture-agents-build-host.md), Proposed): the capture agent alone is built on Ubuntu 24.04, so screen capture needs PipeWire 1.0 and is expected to need a glibc of up to 2.39, which is not measured yet. Older systems run FOLO without it.

### Linked libraries

What the Linux programs need from the system to start, and the package that has it. `packaging/linux/libraries.txt` holds the list by library.

| Libraries | Arch | Debian, Ubuntu | Fedora | Needed by |
|---|---|---|---|---|
| glibc | `glibc` | `libc6` | `glibc` | all |
| libgcc | `gcc-libs` | `libgcc-s1` | `libgcc` | all |
| zlib | `zlib` | `zlib1g` | `zlib-ng-compat` | the effect engine |
| OpenSSL 3 | `openssl-3` | `libssl3` | `libssl.so.3()(64bit)`, `libcrypto.so.3()(64bit)` | the node, for Hue |
| PipeWire | `pipewire` | `libpipewire-0.3-0` | `pipewire-libs` | the capture agent |

- **OpenSSL:** the node links the system's OpenSSL 3 on Linux and doesn't start without it. Arch and Fedora 45 have version 4 by default, and version 3 in a package of its own (`openssl-3`, `openssl3-libs`). The rpm therefore requires the library, not a package's name.
  - A headless archive or an AppImage brings no packages along, so on those systems someone has to install OpenSSL 3 first. **Provisional** ([ADR-0054](../decisions/ADR-0054-the-linux-capture-agents-build-host.md) D6, Proposed): build OpenSSL into the node on Linux as on Windows, which removes this row.
- **Checks:** `scripts/archives.py` reads the libraries that every program in a Linux archive asks for, and refuses one that is neither in the archive nor in the list. CI does that with the programs it has built. `packaging/arch/check.sh` looks up that the Arch packages have the libraries, and a unit test compares the list with the PKGBUILD and with this table.

## Docker (controller)

Decided in [ADR-0055](../decisions/ADR-0055-controller-image.md); how to run it is in the [Docker guide](../guides/docker.md).

- The controller-only node (`cargo build -p folo-node --no-default-features`) starts no effect engine and no capture agent, and has no demo mode. It can't be a source or import a `studio.json`. It is a static musl binary in a distroless image, run as a non-root user (CI's `controller-image` job builds and runs it on both architectures; nothing is published yet). Docker Desktop and rootless Docker aren't supported.
  - volume: `/data`
  - port: `8777`
  - default `FOLO_ROLE=controller`, local source off, and `FOLO_HOME=/data` ([folders](control-plane.md#folders))
  - health check: `folo health`, which asks `/api/v1/health`
  - install-type marker: `docker`
- `docker/compose.yaml` uses host networking, which mDNS and the discovery of Hue and WLED devices need. `docker/compose.bridge.yaml` uses a bridge network and manual addresses. Both turn remote access on; the image leaves it off.
- The first start logs how to read the admin key and create invites, never the key.
