# ADR-0051: Managing a source: its kept configuration, packs and consumer controllers

Status: Proposed
Date: 2026-12-24
Supersedes: [ADR-0043](ADR-0043-messages-over-the-source-link.md) D8

## Context

[RB-16](../runbooks/m7-network.md#rb-16-source-pairing-and-link) step 6 has three parts: a source keeps its last applied configuration, the controller distributes packs, and a source may have consumer controllers.

- **The configuration** is in memory only (ADR-0043 D8). A source that restarts waits for its controller to work it out and send it again before its effects can start. [Control plane](../architecture/control-plane.md#source-link) says that a source keeps it.
- **A source without its controller** goes on with the configuration it had: it listens and captures the screen for nobody. The engine opens the audio input with its first configuration and can't close it.
- **Packs:** [ADR-0038](ADR-0038-content-library.md) D22 decided that no packs go to sources in v1.
- **Consumer controllers** are named in [ADR-0008](ADR-0008-networking-pairing-and-encryption.md) D6, but no document says how they work.

## Decision

- **D1.** **Without a link to its controller, a source captures neither the screen nor sound,** and renders nothing.
  - It keeps the last configuration it took in `source-config.json` in its data folder. The file only makes the source ready: it is read and checked at the start, and given to the engine the moment the controller is linked. The controller's own `config.apply` follows and replaces it.
  - When the link ends, for whatever reason, the node stops the capture agent and starts its engine again without a configuration, which closes its audio input. There is no grace period.
  - The file is readable by its owner only: it says what plays where on this computer, and what is captured. It is node state: no schema, not in backups, and not served by the API.
  - **What a person at that computer sees:** the operating system's own signs while something is captured, where it has them. `folo status` shows the owner's id, the engine, and the worker `folo-capture`, which is `stopped` while nothing captures the screen. FOLO's own indicator comes with the tray ([RB-19](../runbooks/m8-release.md#rb-19-desktop-app)); its pages don't show a source's capture yet.
- **D2.** **It belongs to one controller.** The file holds the static public key that the link's Noise handshake proved, never one from a payload. A source uses the file only for that controller, and when that key is its owner's in `secrets.json`. A file of any other controller, or without an owner, is removed at the start.
- **D3.** **It is checked again when read,** exactly as when it arrived. A file that can't be read is logged and removed, and the node starts without it: the controller sends the configuration again.
- **D4.** **Written after 500 ms,** as the documents are, and only when it changed. The answer to `config.apply` doesn't wait for the disk. What live clients watch (`publish.signals` and `publish.levels`) isn't kept: nobody watches after a restart, and opening the UI would write the file. When the file can't be replaced it is removed: an older one might capture what the controller has turned off since.
- **D5.** **The revision** the configuration came with is kept with it, for people and logs. It isn't compared: a controller counts from 1 at each start, and the encrypted channel already gives the order.
- **D6.** **A source forgets the configuration,** in memory and on disk:
  - when its controller answers `connect` with `rejected`. Only the holder of the pinned key can say this. The source keeps the pairing and goes on trying, as before: an owner whose documents were restored can take it back with a new invite.
  - with `folo pair reset`, which removes the file before the pairing, so a crash in between leaves no configuration without an owner.
  - A lost connection forgets nothing, but ends the capture (D1).
- **D7.** **No packs are sent in v1,** as ADR-0038 D22 says. An applied scene is a complete copy, so the assigned scenes need no pack: the set to send is empty. `packs.install` and `packs.remove` keep answering `-32601`.

## Open: consumer controllers

The documents give one sentence: a source may have consumer controllers "that only receive surfaces". These questions have to be answered before anything is built. Until then a source has one controller, and the role `consumer` in `sources.json` isn't used.

1. **Which surfaces?** All that the owner assigned, or some that the owner's admin picks for each consumer? *Proposed: picked per consumer, none by default, since frames of a screen layer show what is on the screen.*
2. **How does a consumer learn what it gets?** Frames carry an index from the owner's `config.apply`, which a consumer doesn't have. It needs a message of its own that lists the surfaces with their sizes and roles, and renumbering rules. *Proposed: a notification `surfaces`, with the rules of `config.apply`.*
3. **What else does it get?** Frames only, or activity, now playing and the beat too? Activity is needed for automatic zones. *Proposed: frames and `activity`; not `media`, which is personal.*
4. **How is one added?** The owner sends the source an invite of the consumer, in a message that differs from `pair.with`, which hands the source over ([ADR-0056](ADR-0056-role-switching.md) D9). Must a person at the source agree as well? *Proposed: no; the owner has admin rights (ADR-0008 D6), and the source shows the list of its controllers.*
5. **Who can end it?** *Proposed: the owner, the consumer (by unpairing) and someone at the source; `folo pair reset` ends all.*
6. **Different rates and sizes.** The owner alone decides how a surface is rendered. *Proposed: a consumer gets what the owner asked for, and scales it.*
7. **When the owner is gone,** does the source go on rendering for its consumers from the kept configuration? That is the only known need for capture without the owner. *Proposed: no, as D1 says, until there is an indicator at the source; then for consumers that are linked, and never after an unpairing (D6).*

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Keep it in `secrets.json` with the pairing | One file, always consistent | Rewrites the private keys whenever a scene changes |
| A sixth document of the store | The writer exists | Documents are served, backed up and restored; this must be none of these |
| Keep the raw message | Nothing to check twice | Someone's older FOLO, or a damaged file, would reach the engine unchecked |
| Forget the pairing on `rejected` as well | A clean end | An owner whose documents are restored couldn't take the source back; a person at the source decides that ([ADR-0056](ADR-0056-role-switching.md)) |

## Consequences

- A source starts its effects as soon as its controller is linked, also when both restart after a power cut.
- A lost link costs a start of the engine, about as long as the reconnection takes. A source whose controller is gone for good captures nothing.
- `folo-store` gains the file, and `folo-node` a small writer for it. The source link's contract doesn't change.
