# ADR-0054: The Linux capture agent's build host

Status: Proposed. Provisional: the lead maintainer has not decided yet. CI and the packaging scripts work under it meanwhile, and no release is built from it.
Date: 2026-12-24
Amends: [ADR-0018](ADR-0018-packaging-and-supported-platforms.md) D4, for `folo-capture` only

## Context

Linux releases are built on Ubuntu 22.04, for a low glibc baseline ([ADR-0018](ADR-0018-packaging-and-supported-platforms.md) D4). [RB-21](../runbooks/m8-release.md#rb-21-linux-packaging) step 6 found that this can't work for the whole release:

- The capture agent `folo-capture` captures a real screen only with its `portal` feature. The `pipewire` crate behind it needs the development files of PipeWire 1.0 or newer ([display capture](../integrations/display-capture.md#linux-wayland)).
- Ubuntu 22.04 has PipeWire 0.3.48, which the crate doesn't build against. Ubuntu 24.04 has PipeWire 1.0. CI's `package-capture-linux` job builds the agent there, for x64 and arm64.
- A program built on Ubuntu 24.04 may need that system's glibc, 2.39, and then doesn't start on a system with an older one.
- Of the [supported platforms](../architecture/platform-and-packaging.md#supported-platforms), both Linux ones of Tier 1 (Ubuntu 24.04 and Arch) have it. In Tier 2, Ubuntu 22.04 (glibc 2.35) and Debian 12 (2.36) don't.
- The agent is a process of its own. The node runs without it, and only screen capture is lost.

## Decision

- **D1.** Linux releases build **`folo-capture` on Ubuntu 24.04** (`ubuntu-24.04` and `ubuntu-24.04-arm`), with `cargo build --release --locked -p folo-capture --features portal`.
- **D2.** **Everything else stays on Ubuntu 22.04**: the node, the frozen effect engine and, with RB-19, the desktop app. The job that assembles the packages takes the agent from D1's job.
- **D3.** There is **one agent per architecture**, the same in every Linux artifact: deb, rpm, AppImage, the Arch package and the headless archives. None ships an agent without the `portal` feature.
- **D4.** **Screen capture on Linux needs glibc 2.39 and PipeWire 1.0** or newer. On older systems the packages install, and the node, its lights and audio work without screen capture. A package's dependencies must not stop it from installing there.
- **D5.** The user documentation says so where it lists the platforms.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Build PipeWire 1.0 on the Ubuntu 22.04 hosts, for its headers | Keeps the old glibc baseline for the agent | A build from source to maintain and trust in the release; an agent built against 1.0 would still meet the 0.3 library of those systems, which nobody has tested |
| Build everything on Ubuntu 24.04 | One host | Drops Ubuntu 22.04 and Debian 12 for the node and audio too |
| Ship the agent without `portal` on older systems | Same baseline everywhere | Two agents per architecture, one of which can capture nothing |
| Load libpipewire at run time | One agent for every system | The crate links it; a binding of FOLO's own to write and test |
| No screen capture on Linux in v1 | Nothing to build | Tier 1 names Wayland desktops, and the backend exists |

## Consequences

- **Documents:** [platform and packaging](../architecture/platform-and-packaging.md) and [RB-21](../runbooks/m8-release.md#rb-21-linux-packaging) step 6 refer to this decision, as provisional.
- **CI:** the archive that the `package-node` job assembles holds an agent built on its own host, without `portal`. It checks the layout and isn't what a release ships.
- **Verify before accepting:** the newest glibc version the released agent asks for (`objdump -T`), which may be older than 2.39 and would widen D4; and that on Ubuntu 22.04 the node reports an agent that can't start instead of failing.
- **If it is rejected,** only the host of the agent's build and D4's limit change: the archive layout, the units and the PKGBUILD stay.
