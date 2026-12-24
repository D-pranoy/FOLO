# ADR-0054: The Linux capture agent's build host, and OpenSSL in the node

Status: Proposed. Provisional: the lead maintainer has not decided yet. CI and the packaging scripts work under it meanwhile, and no release is built from it.
Date: 2026-12-24
Amends: [ADR-0018](ADR-0018-packaging-and-supported-platforms.md) D4, for `folo-capture` only; [ADR-0013](ADR-0013-hue-provider-and-zone-sync.md) D2, for OpenSSL on Linux

## Context

Linux releases are built on Ubuntu 22.04, for a low glibc baseline ([ADR-0018](ADR-0018-packaging-and-supported-platforms.md) D4). [RB-21](../runbooks/m8-release.md#rb-21-linux-packaging) step 6 found that this can't work for the whole release:

- The capture agent `folo-capture` captures a real screen only with its `portal` feature. The `pipewire` crate behind it needs the development files of PipeWire 1.0 or newer ([display capture](../integrations/display-capture.md#linux-wayland)).
- Ubuntu 22.04 has PipeWire 0.3.48, which the crate doesn't build against. Ubuntu 24.04 has PipeWire 1.0. CI's `package-capture-linux` job builds the agent there, for x64 and arm64.
- A program built on Ubuntu 24.04 may need that system's glibc, 2.39, and then doesn't start on a system with an older one.
- Of the [supported platforms](../architecture/platform-and-packaging.md#supported-platforms), both Linux ones of Tier 1 (Ubuntu 24.04 and Arch) have it. In Tier 2, Ubuntu 22.04 (glibc 2.35) and Debian 12 (2.36) don't.
- The agent is a process of its own. The node runs without it, and only screen capture is lost.

The node has a library problem of its own:

- `folo-provider-hue` uses OpenSSL for the DTLS stream to a bridge and for the check of the bridge's certificate. It is compiled in on Windows; on Linux the node links the build host's, OpenSSL 3 (`libssl.so.3`, `libcrypto.so.3`), and doesn't start without it.
- Arch and Fedora 45 have OpenSSL 4 by default. Both still offer version 3, as `openssl-3` and `openssl3-libs`, but nothing installs it by itself. A package can depend on it. A headless archive and an AppImage can't.

## Decision

- **D1.** Linux releases build **`folo-capture` on Ubuntu 24.04** (`ubuntu-24.04` and `ubuntu-24.04-arm`), with `cargo build --release --locked -p folo-capture --features portal`.
- **D2.** **Everything else stays on Ubuntu 22.04**: the node, the frozen effect engine and, with RB-19, the desktop app. The job that assembles the packages takes the agent from D1's job.
- **D3.** There is **one agent per architecture**, the same in every Linux artifact: deb, rpm, AppImage, the Arch package and the headless archives. None ships an agent without the `portal` feature.
- **D4.** **Screen capture on Linux needs PipeWire 1.0 and a recent glibc**: at most 2.39, to be measured on the released agent. On older systems the packages install, and the node, its lights and audio work without screen capture. A package's dependencies must not stop it from installing there.
- **D5.** The user documentation says so where it lists the platforms.
- **D6.** **OpenSSL is compiled into the Linux node**, with the `openssl` crate's `vendored` feature, as on Windows. Until this is accepted and built, the node links the system's OpenSSL 3 and every package declares it ([linked libraries](../architecture/platform-and-packaging.md#linked-libraries)).

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Build PipeWire 1.0 on the Ubuntu 22.04 hosts, for its headers | Keeps the old glibc baseline for the agent | A build from source to maintain and trust in the release; an agent built against 1.0 would still meet the 0.3 library of those systems, which nobody has tested |
| Build everything on Ubuntu 24.04 | One host | Drops Ubuntu 22.04 and Debian 12 for the node and audio too |
| Ship the agent without `portal` on older systems | Same baseline everywhere | Two agents per architecture, one of which can capture nothing |
| Load libpipewire at run time | One agent for every system | The crate links it; a binding of FOLO's own to write and test |
| Keep linking the system's OpenSSL 3 (D6) | The distribution's security updates reach the node without a FOLO release; a smaller binary | The archives and the AppImage don't start on Arch or Fedora 45 until someone installs a compatibility package, which the distributions will drop one day |
| Put `libssl.so.3` beside the node (D6) | No change to the build | As late with security updates as D6, with a library search path to maintain as well |
| No screen capture on Linux in v1 | Nothing to build | Tier 1 names Wayland desktops, and the backend exists |

## Consequences

- **Security updates of OpenSSL (D6)** then need a FOLO release on Linux, as they already do on Windows. The exposure is small: the node uses it only with Hue bridges on the local network; other TLS goes through rustls. Dependabot and cargo-deny watch `openssl-src`. A build needs Perl and `make`, which the Ubuntu runners have.
- **Documents:** [platform and packaging](../architecture/platform-and-packaging.md) and [RB-21](../runbooks/m8-release.md#rb-21-linux-packaging) step 6 refer to this decision, as provisional.
- **CI:** the archive that the `package-node` job assembles holds an agent built on its own host, without `portal`. It checks the layout and isn't what a release ships.
- **Verify before accepting:** the newest glibc version the released agent asks for (`objdump -T`), which may be older than 2.39 and would widen D4; and that on Ubuntu 22.04 the node reports an agent that can't start instead of failing.
- **If D1 to D5 are rejected,** only the host of the agent's build and D4's limit change: the archive layout, the units and the PKGBUILD stay.
