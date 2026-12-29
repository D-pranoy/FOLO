# Control plane

Status: Accepted · Implementation: Partial (the node's settings, folders, documents, identity, links, supervision, logs, command line and client API; pairing by invite and by join request; finding controllers over mDNS; the controller's configuration sent to each source, which keeps it over a restart; external and local ingest; switching roles with the handover of sources. Not built: consumer controllers, and in the switch to another controller, picking it from a list and saving the scenes as a pack)

Covers roles, ports, pairing, links, settings, supervision and status. Decided in [ADR-0003](../decisions/ADR-0003-system-roles.md), [ADR-0008](../decisions/ADR-0008-networking-pairing-and-encryption.md), [ADR-0009](../decisions/ADR-0009-client-access.md) and [ADR-0010](../decisions/ADR-0010-settings-persistence-and-migration.md).

## Roles

| Setting | Values | Default |
|---|---|---|
| `role` | `controller` or `source` | `controller` |
| `local_source.enabled` | Whether a controller runs a local source alongside itself | On for desktop installs, off in Docker |

- **Controller:** the full system; listens on the LAN.
- **Source:** links out to its owner controller (and any consumer controllers). Its local API binds to **loopback only**, for the desktop app and tray.

### Switching roles

| Path | How |
|---|---|
| UI | On controller B: System → **Join another controller**. Scan or paste controller A's invite, or pick A from the discovered list and approve on A. |
| Environment | `FOLO_ROLE=source` with `FOLO_JOIN=<invite>` (headless installs; the [controller image](platform-and-packaging.md#docker-controller) has no effect engine and refuses the role) |
| CLI | `folo --role source`, then `folo join <invite>` |

When a controller becomes a source:
1. It releases its outputs. Its controller configuration (zones, providers, scenes, library) is kept but dormant.
2. It **asks** before handing its own sources over to the new controller. The new controller issues a short-lived, multi-use handover invite, which B passes to its sources.
3. It offers to upload its scenes to the new controller as a pack.

Going back: the owner controller releases the source, or someone at the machine chooses **Leave controller**. The node returns to the controller role with its dormant configuration.

[ADR-0056](../decisions/ADR-0056-role-switching.md) has the details: a controller hands its sources over and pairs with the other one first, switches only when that worked, and then starts over within its process. The role is written to `node.toml`, so it can't be switched while a variable or a flag fixes it.

## Ports

- **Only the controller listens on the network**: one TCP port, default `8777`, carrying the HTTP API, the UI, WebSockets (live data, source links, ingest) and the unauthenticated health endpoint.
- While remote access is off, a node binds `127.0.0.1` only ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D6). A source always does.
- Sources make outbound connections only. Optional mDNS browsing uses multicast and needs no inbound TCP port.
- Third-party ingest goes to the controller, or to a source over loopback only.

## Discovery

- **Controllers advertise** `_folo._tcp` with TXT keys:
  - `id`: the controller id
  - `pk`: its static public key
  - `api`: the API version
  - `name`
- **The records** (`crates/folo-discovery`):
  - The instance name is the controller id, so it is unique and stays when the controller is renamed.
  - `pk` is in base64url, as in an invite. `api` is the client API's full version. `name` is cut to 64 characters and 250 bytes.
  - The host is the first label of the computer's own name with `.local` (`pc.local` for `pc.example.com`), which the Host check accepts. It is shared with the operating system's mDNS and other nodes on the computer, so FOLO doesn't probe for it: a conflict would rename it.
  - A node that stops withdraws its records, the computer's address among them. A search that is under way may then miss another node on that computer; the next search finds it.
  - The addresses are the computer's, and follow its changes. Loopback isn't advertised. A controller that listens on one address (`listen.address`) advertises that one, on its network only.
- **A controller advertises only while remote access and `discovery.enabled` are on** when it starts, and it listens for other machines (`crates/folo-node/src/discovery.rs`). Before that, none could connect. When mDNS fails, the node logs it and runs on: invites hold addresses.
- **Sources browse when a person asks for the list** of controllers, for 3 s each time, never constantly ([ADR-0058](../decisions/ADR-0058-picking-a-controller-to-ask.md); `crates/folo-node/src/found.rs`). `discovery.enabled` turns off every search a source makes; invites carry addresses.
  - The list has one entry per key. When the answers for a key disagree about its name, the entry has none. A name that looks like a fingerprint counts as none.
  - Names lose control characters, line breaks, invisible characters and marks that change the direction of writing.
- **An answer proves nothing,** because anyone on the LAN can send one:
  - It is ignored unless `id` is the node id of `pk`, and it has a version, a port and a private IPv4 or IPv6 (`fc00::/7`) address or an IPv4 link-local one. IPv6 link-local addresses are left out: they need a zone.
  - Its addresses are only places to dial, in the order of an invite: the `.local` name, then the IP addresses. The [source link](../specs/source-link.md#handshake)'s handshake proves the key.
  - Whoever answers decides what its `.local` name resolves to, so the name is held to the same rule as an address in the answer. The source looks it up once and dials only the private IPv4, IPv4 link-local and `fc00::/7` addresses that come back, 16 at most, and never the name itself. Refused are loopback, public, multicast, unspecified and IPv6 link-local addresses, and IPv4 ones written as IPv6; a name that leads to nothing else isn't dialled. The same goes for a found controller that a person picks from the list. It also goes for a `.local` name that a person typed for a join request. Other addresses a person gave, in an invite or for a join request, are dialled as they are.
  - A source refreshes its controller's addresses by looking for the key it pinned, never by name. Several answers can claim that key, and it tries each until a handshake succeeds. It looks when the addresses it knows have failed twice in a row, again before each later try, and keeps only the address where the handshake succeeded, before the ones it knew: the IP address and port, not a name. It dials what it found side by side, 32 at most and one address of each answer in turn, and for 10 s at most, so a few forged answers delay it by seconds. An address that proves the key and then says nothing costs up to 5 s more, which don't count against the others' 10 s, and no dial starts later than 30 s into the search. A flood of forged answers can still crowd its controller out of a search.
  - **Someone in between can cut the link.** Whoever passes the connection on to the real controller passes the handshake too, and can become the first address kept. They can't read or change anything, but they can cut or delay the link, and they can do it again from another address. The source keeps its older addresses and works against it: an address that cut two links in a row within 30 s of linking, or proved the key and then said nothing in a search, goes behind the others for 10 minutes. The other known addresses and a search then come first. This order is only in memory. A source that was paired by a request to a found controller has no older addresses, only a search (ADR-0058 D6).

## Pairing a source

Formats are in [pairing and connect](../specs/pairing-and-connect.md).

| Method | Flow |
|---|---|
| **Invite** (primary) | The controller shows a QR code and link holding its addresses, its static public key, a one-time 128-bit secret and an expiry (10 minutes). The source uses it via scan or paste in its UI, `folo join`, or `FOLO_JOIN`. |
| **Join request** | A person at the source picks a controller found over mDNS, or types what `folo identity` shows on the controller, and the source sends a join request. Both screens show a 6-digit code. An admin approves on the controller, and a person confirms the code on the source. |

A source has exactly one **owner** controller, which holds admin rights, and optionally **consumer** controllers that only receive surfaces. Only the owner can:
- change the source's configuration
- install packs on it
- pair it with other controllers
- approve its updates

Recovery: `folo pair reset` or the local UI. You must be at the machine; it can't be done remotely.

## Source link

- A WebSocket from the source to `ws://<controller>:8777/api/v1/source-link`, encrypted end to end with **Noise IK**. The source knows the controller's static key from the invite or from mDNS. Traffic is protected even though the HTTP transport is plain.
- Carries:
  - controller-to-source commands (JSON-RPC 2.0)
  - source-to-controller status, activity, metrics and update progress
  - binary surface frames
- Specified in [source link](../specs/source-link.md).
- **Central management:** the controller stores every source's configuration (inputs, assigned surfaces, scenes, packs) and pushes it by revision. A source keeps the last configuration it applied, with its owner's key, and starts from it as soon as its controller is linked. Without that link it captures neither the screen nor sound and renders nothing. It forgets the configuration when its controller refuses it as unpaired, and with `folo pair reset` ([ADR-0051](../decisions/ADR-0051-managing-a-source.md)).

## Settings layering

| Launch | Order (later wins) |
|---|---|
| **Managed** (started by the desktop app with `--managed`) | defaults → `node.toml`. The node takes no other flags, ignores inherited `FOLO_*` variables and removes them from its environment. |
| **Foreground** (CLI, service, Docker) | defaults → `node.toml` → `FOLO_*` environment → CLI flags |

- `FOLO_JOIN` isn't a setting: a foreground source without an owner uses the invite in it once at its start ([ADR-0040](../decisions/ADR-0040-pairing-by-invite.md) D6).
- Values from the environment or flags are **deployment overrides**. The UI shows them locked, with their source, and `folo status --json` lists them.
- **Variables and flags** ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D3):

  | Setting | Variable | Flag |
  |---|---|---|
  | `role` | `FOLO_ROLE` | `--role controller\|source` |
  | `listen.address` | `FOLO_LISTEN_ADDRESS` | `--address <address>` |
  | `listen.port` | `FOLO_LISTEN_PORT` | `--port <port>` |
  | `data_dir` | `FOLO_DATA_DIR` | `--data-dir <folder>` |
  | `remote_access.enabled` | `FOLO_REMOTE_ACCESS_ENABLED` | `--remote-access on\|off` |
  | `remote_access.allowed_hosts` | `FOLO_REMOTE_ACCESS_ALLOWED_HOSTS`, comma-separated | `--allowed-host <host>`, repeated |
  | `log_level` | `FOLO_LOG_LEVEL` | `--log-level <level>` |
  | `local_source.enabled` | `FOLO_LOCAL_SOURCE_ENABLED` | `--local-source on\|off` |
  | `discovery.enabled` | `FOLO_DISCOVERY_ENABLED` | `--discovery on\|off` |

  Variables take `true`, `on`, `yes` or `1` and `false`, `off`, `no` or `0` for booleans, in any case. An override the node can't read is ignored with a warning, so the layer below it stands; one out of range is clamped.
- List settings (hostnames, allowed origins) add up across sources instead of replacing each other, without duplicates, up to the setting's limit.
- `folo reload` applies hot-reloadable changes and reports those that need a restart (ADR-0034 D7):
  - applied while running: `log_level`, `remote_access.allowed_hosts`, `local_source.enabled`, `discovery.enabled` (on a source) and the documents
  - after a restart: `role`, `listen`, `data_dir`, `remote_access.enabled` and, on a controller, `discovery.enabled`
  - Variables and flags stay as the node was started with them.

## Folders

Each node has a home folder holding `node.toml`, and a data folder holding the documents, `secrets.json`, `library/` (installed and local packs), `applied/` (the bases of applied scenes) and, during a restore, `restore/` ([ADR-0038](../decisions/ADR-0038-content-library.md) D1, D11, D27). The node takes the first launch below that applies ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D1, following [ADR-0010](../decisions/ADR-0010-settings-persistence-and-migration.md) D2):

| Launch | Home | Data, by default | Logs |
|---|---|---|---|
| `--home <folder>` or `FOLO_HOME` | that folder | the home | `logs` in the data folder |
| Portable: `portable.ini` beside the executable | `data` beside the executable | the home | `logs` in the data folder |
| Service: `--service` | `%ProgramData%\FOLO` on Windows, `/var/lib/folo` on Linux | the home | `logs` in the data folder |
| User, Windows | `%LOCALAPPDATA%\FOLO` | the home | `logs` in the data folder |
| User, Linux | `$XDG_CONFIG_HOME/folo` | `$XDG_DATA_HOME/folo` | `$XDG_STATE_HOME/folo/logs`, or `logs` in the data folder when `data_dir` is set |

- **Archive installs with a launcher** keep each version in a folder of its own, `versions/<version>/`, which updates replace. There, "beside the executable" means beside the launcher: the folder that holds `versions/` and `launcher.json`. So `portable.ini` and `data` stay when the version changes.
- `data_dir` moves the data folder. The XDG variables take their XDG Base Directory defaults when unset. The Docker image sets `FOLO_HOME=/data`.
- **One node per home:** a running node holds an operating-system lock on `folo.lock` in its home, which holds its process id. The lock ends with the process, also when it crashes. Experiments beside a live node use a home and a port of their own.

## Command line

`folo` without a command runs the node, as `folo run` does. Every command takes `--home <folder>` and `--service`, so it finds the same home as the node it is about. `folo health`, `folo status` and `folo reload` reach a running node through its loopback API, at `127.0.0.1` and the port that `node.toml`, `FOLO_LISTEN_PORT` and `--port` give, in that order ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D5).

| Command | What it does | Exit status |
|---|---|---|
| `folo run [flags]` | Runs the node until it is stopped | 0 after a clean stop; 1 on a failure; 3 when another node holds the home |
| `folo run --demo [--port <port>] [--log-level <level>]` | Runs the node in [demo mode](../process/testing-policy.md#demo-mode) until it is stopped: a temporary home, synthetic inputs and fake devices | as `folo run`; 2 with any other flag |
| `folo health` | Whether the node on this machine answers `/api/v1/health`, for a container's health check ([ADR-0055](../decisions/ADR-0055-controller-image.md) D3) | 0 when it does; 1 when it doesn't |
| `folo status [--json]` | The [status](#status-and-health), from the running node or, when none runs, from the home's files | 0 while a node runs; 1 when it doesn't answer; 3 when none runs |
| `folo reload` | Applies `node.toml` and the documents to the running node, and lists what needs a restart | 0 when reloaded; 1 on a failure; 3 when no node runs |
| `folo config import [<studio.json>]` | Imports a legacy `studio.json`, from the given file or else as a first run would. It takes the home's lock, so the node must be stopped. | 0 when imported; 1 on a failure; 3 while the node runs |
| `folo token show\|rotate` | Prints the master admin key, or replaces it and prints the new one ([ADR-0044](../decisions/ADR-0044-client-access-in-detail.md) D2), whether or not the node runs. | 0 when printed; 1 on a failure, or when there is no key yet |
| `folo join [<code>]` | Gives the running source an invite, from standard input without a code or with `-`, and says how it went (ADR-0040 D6, ADR-0041 D6) | 0 when paired, or while the source keeps trying; 1 when refused or on a failure; 3 when no node runs |
| `folo controllers [--json]` | The controllers that the running source finds over mDNS, with their fingerprints. The names prove nothing (ADR-0058 D3). | 0 when it searched, also without a find; 1 on a failure; 3 when no node runs |
| `folo ask [<fingerprint>]`, `folo ask --address <address> --public-key <key>` | Asks a controller to let the running source in without an invite: found by its fingerprint, picked from a list without one, or given in full. Shows the 6-digit code, and asks a person to type `yes` if the controller shows the same one; needs a terminal for its input and output (ADR-0058 D7). `folo ask --cancel` ends a request that was left open. | 0 when paired, or cancelled with `--cancel`; 1 when refused, stopped or on a failure; 3 when no node runs |
| `folo identity [--json]` | The running controller's name, fingerprint, public key and addresses, for a person at a source (ADR-0058 D8) | 0 when printed; 1 on a failure; 3 when no node runs |
| `folo flash-warning [--limiter on\|off]` | Prints the photosensitivity warning and whether the light output waits for its answer. With `--limiter` it answers the warning on the running node ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md) D11). | 0 when printed or answered; 1 on a failure; 3 when no node runs |
| `folo pair reset` | Makes a source forget its controller, that controller's configuration and any waiting invite; it keeps its identity. The node must be stopped. | 0 when it isn't paired any more; 1 on a failure; 3 while the node runs |

A usage error exits with status 2.

**First run:** a node whose data folder has no `zones.json` imports the first `studio.json` it finds, in its home and then in its working directory, with `folo-source migrate-v1` (ADR-0034 D10, [ADR-0010](../decisions/ADR-0010-settings-persistence-and-migration.md) D5).

**Held light output:** a controller drives no light until the photosensitivity warning is answered, once, also one that was set up with an earlier version ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md), proposed): in the interface, with `folo flash-warning --limiter on|off`, or over the [client API](../specs/client-api.md#the-photosensitivity-warning). It logs a warning at each start until then. No setting, variable or flag answers it. In Docker, run the command with `docker exec`.

## Supervision

- The desktop app supervises a managed node, or a service manager (Windows service, systemd) supervises the node.
- The node supervises `folo-source`: it checks a heartbeat, restarts it with backoff, and stops it when disabled. Source logs appear in the controller's log viewer.
  - **Link:** the node starts it with the URL of its loopback source link and a launch token in its environment, and the engine connects back with that token. Its `status` messages, at least once a second, are the heartbeat ([source link](../specs/source-link.md#the-local-link), [ADR-0032](../decisions/ADR-0032-local-source-link.md)).
  - **Logs:** `folo-source` writes them to stderr as JSON lines, one object per record: `ts` (UTC, RFC 3339 with milliseconds), `level` (`debug`, `info`, `warning`, `error` or `critical`), `logger`, `msg`, and `exc` with the traceback when there is one. `folo-source --dump-crashes`, for finding a crash in native code, adds the Python traceback of every thread as plain lines. It is off by default and the node never sets it: on Windows it also reports native errors that were handled, so a report alone does not mean the engine crashed.
  - **Stopping:** it shuts down cleanly on SIGINT, SIGTERM and Windows console control events (Ctrl+C, Ctrl+Break, closing its console), and joins its threads with timeouts. Once a stop has begun no input starts: a `config.apply` that is starting them is waited for, within the same time limit, and answered with an error. The media input ends before the audio input; one that takes more than half of the time left does not hold up the rest.
- **Starting the engine** ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D9):
  - The node runs `folo-source` from its own executable's folder, or else from the `PATH`, with its own environment minus the `FOLO_*` variables, plus the link's URL and launch token.
  - It runs in the controller role while `local_source.enabled` is on. In the source role it always runs, and it has a configuration only while the owner controller is linked; when that link ends, the node starts the engine again without one, which closes its inputs ([ADR-0051](../decisions/ADR-0051-managing-a-source.md)).
  - **Restarts:** when it exits without being asked to, or is hung (5 s without a message or without reading one, or 30 s without linking after it starts or its link ends), the node starts a new one after 1 s, doubling up to 60 s, each delay cut by up to 25% at random. The delay starts over once the engine has stayed linked for 60 s. A hung engine is killed first.
  - **Stopping:** the node sends `restart {component: engine}`, which ends the engine with status 0, and kills it if it hasn't exited after 5 s.
- **The engine's configuration** is the `config.apply` the node builds from its documents. It sends it after the handshake, and again when a document it comes from changes or a zone is activated or deactivated:
  - `inputs`: the inputs of the source `local` in `sources.json`, or the defaults when there is none
  - `surfaces`: the surfaces in that source's `surfaces`, in that order, then the others that name the source in their own `sources`, in the order of `zones.json` ([ADR-0057](../decisions/ADR-0057-surfaces-a-source-renders.md)), at most 64, indexed from 0, **of effectively active zones only**: a zone that is inactive ([activation](spatial-model.md#zone-activation-rules)) has no surface assigned and nothing rendered, so a client can't preview it ([ADR-0036](../decisions/ADR-0036-controller-output.md) D6). Activating or deactivating a zone renumbers the later surfaces: the node drops the engine's frames it holds by index when the surfaces move, takes no surface frame from then until the engine answers the newest `config.apply` (an error answer counts), and the engine sends none under the old numbering after answering it. Each carries its zone's `beat_offset_ms` and `album_colors`, its role, and its zone's active scene in `show.json`.
  - `scenes`: the scenes those surfaces render
  - `publish`: each surface at its resolution (canvases at most 128 × 72), at 60 Hz, as `rgb8` and without LZ4 on loopback; the `spectrum` and `beat` signals and the surfaces' `levels`, while a live client subscribes to them ([client API](../specs/client-api.md#topics-and-delivery))
  - `revision`: the count of configurations the node has sent since it started
- **The node's log** ([ADR-0034](../decisions/ADR-0034-the-node-process.md) D8):
  - It writes JSON lines in the engine's format to stderr and to `folo.log` in its log folder (see [folders](#folders)). The file rotates at 10 MiB, and four older files are kept (`folo.log.1` to `folo.log.4`).
  - The engine's stderr lines go into the node's log as they are. A line that isn't a JSON object is logged at `error` with the logger `folo-source`.
  - `log_level` filters the engine's lines as well as the node's own: `warning` counts as `warn` and `critical` as `error`.
- **Stopping the node:** SIGINT, SIGTERM, Windows console control events and the service manager's stop all stop it cleanly. It stops its workers, releases its outputs ([providers](providers.md#lifecycle)), writes its pending documents and releases its home's lock.
- **The capture agent** `folo-capture` always runs in the signed-in user's session ([display capture](../integrations/display-capture.md#where-capture-runs), [ADR-0037](../decisions/ADR-0037-display-capture-agent.md)):
  - **Starting:** when the node itself runs in that session, it starts the agent while capture is wanted: an enabled screen input of the source and an enabled `screen` layer in the active scene of one of its assigned surfaces. It runs it from its own executable's folder, or else from the `PATH`, with its own environment minus the `FOLO_*` variables, plus the capture link's URL and a launch token (`FOLO_CAPTURE_LINK`, `FOLO_CAPTURE_TOKEN`). On Linux it starts it in a transient scope named after the app id when `systemd-run` works, and directly otherwise (ADR-0037 D16). A source node does the same, by the configuration its controller sent. In service launches the desktop app is to start it at sign-in ([RB-19](../runbooks/m8-release.md#rb-19-desktop-app)).
  - **Link:** the agent dials the node's `/api/v1/capture-link` and the node answers its requests ([source link](../specs/source-link.md#the-capture-link)). The node forwards the agent's screen frames unchanged to the engine, and shows its status, without the restore token, as `SourceLive.screen` and as the worker `folo-capture` in the node's status.
  - **Supervision:** the agent sends its status at least once a second. A hung agent (5 s without a message) is killed and started again with the engine's restart policy; it exits after 30 s without its node.
  - **Stopping:** when capture isn't wanted any more, the node sends `capture.stop` and `restart {component: capture}`, and kills the agent if it hasn't exited after 5 s.
  - **Listing:** the node asks a linked agent for `screens.list`, or runs `folo-capture screens --json` when none is linked, and merges the screens into the source's input listing.
  - **Service launches:** a node started with `--service` runs outside the user's session and starts no agent: `SourceLive.screen` is `unavailable` while capture is wanted, and the screen list is empty. `folo status` lists the worker `folo-capture` (`stopped` while capture isn't wanted).
  - **The restore token** (Linux) is kept in `secrets.json`: the node passes it in `capture.start` and stores the new one the agent returns.
- **Media sessions** (now playing) also belong to the user's session. In Windows service mode, the effect engine runs outside it, so now playing reports `unavailable` in v1 ([ADR-0028](../decisions/ADR-0028-studio-features-carried-into-the-rebuild.md)).

## Status and health

- `folo status --json` prints the node's status, `NodeStatus` in the [client API](../specs/client-api.md), which `GET /api/v1/system/status` serves on loopback:
  - whether a node runs
  - id, version, role
  - home, data and log paths, listen address
  - managed or foreground launch, and the launch that chose the folders
  - the deployment overrides with their sources
  - pairing state, supervised workers, providers
  - the photosensitivity warning: whether it is answered, and whether the light output is held until it is
- `GET /api/v1/health` needs no authentication and reveals no configuration.
