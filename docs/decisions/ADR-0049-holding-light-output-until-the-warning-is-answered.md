# ADR-0049: Light output is held until the photosensitivity warning is answered

Status: Proposed
Date: 2026-12-24

> The lead maintainer has not accepted this decision. It is built provisionally with the recommended answer, so that it can be reviewed as a whole. The points marked **provisional** are the ones to confirm first.

## Context

[ADR-0033](ADR-0033-flash-limiter-off-by-default.md) D4 shows the photosensitivity warning "on the first run, before any light is driven", because the flash limiter is off by default and the warning is how people learn that it exists.

The interface alone can't keep that promise:

- **The node drives the lights without a browser.** A node with zones and scenes, imported or made over the API, drives them from its start, whether or not anyone opened the interface.
- **The answer is in one browser's storage.** Another browser asks again, and a cleared one forgets. The node never learns whether anyone saw the warning.
- **So is the choice to limit every zone.** It reaches a zone made later only while that browser is open.

Setups that already run, nodes without a screen, sources, the demo, test patterns and restored backups each need an answer of their own.

## Decision

This adds to ADR-0033 D4 and D6, and changes neither.

### The hold

- **D1.** **The node keeps the answer** to the warning: whether it was given, when, and whether the flash limiter was chosen for all zones. It is in `flash-warning.json` in the data folder.
- **D2.** **A controller holds its light output until the warning is answered.** Held, it sends no frame to any provider, so it starts no target. Everything else works, so a setup can be finished first: providers connect, describe, are paired and administered, the engine renders, and the live channel shows the targets' colours.
- **D3.** **Requests that light something are refused while it is held,** with `409 output_held`: a zone's `identify` and `test`, and the Hue administration action `light_identify`. Nothing is queued: a pattern doesn't start by itself after the answer. The rest of administration stays: WLED's `power`, `brightness` and `segments` and Hyperion's `components`, `source` and `instances` need `admin`, and FOLO sends no colours with them, but they can bring back an effect of the device's own.
- **D4.** **When in doubt, it is held.** A `flash-warning.json` that can't be read, or that holds anything unexpected, counts as unanswered, and the log says so. No file is unanswered too.
- **D5.** **The hold ends once and doesn't come back.** No request withdraws an answer, and only an import that stops halfway does (D15). Answering again changes the choice only.

### Which nodes start out held

- **D6.** **A new node is held,** and so is one that imports a legacy `studio.json` on its first start. That is a first run, and the legacy studio never showed the warning.
- **D7.** **A setup from before the hold is held too, once (provisional).** "Before any light is driven" may have passed there, but the node can't tell: that it drove lights would need evidence that a node wrote, and no earlier version wrote any.
  - **What there is proves less.** An identity and a zone with a target are also what a home has whose import was only looked at, with its provider off, whose zones were imported after the update, or that is a source. `led-counts.json` says that a Hyperion was reached, not driven. Guessing would light such a home with no answer.
  - **Who goes dark:** every controller set up with an earlier build of the rebuild, at its first start with this version, whatever it drives. That is people who run it from a checkout; nothing has been released. Sources and the legacy studio aren't touched.
  - **What they see:** the lights stay off after the update's restart. The interface opens at the warning, and every page says that the light output is off until it is answered. The log and `folo status` say the same. Zones show as active and providers as connected, so a client that doesn't read `flash_warning` sees nothing wrong. One answer brings the lights back, with every zone as it was.
  - **The other choice** is a reminder in place of the hold: the output goes on, and the interface asks. The demo runs that way (D19), so it takes little to change. It needs either the guess above, or a version before this one that notes when it has driven a light.
- **D8.** **A held node says why.** The log has a warning at each start, `folo status` has a line, and every page of the interface shows it, each with what to do.

### Answering

- **D9.** **`POST /system/flash-warning` with `{limiter}`** answers it, and `GET` reads the answer. `limiter` has no default: the choice is made, never assumed.
  - **`true`** turns the limiter on in every zone, and in each zone that is added from then on. The limiter is on, and saved, before the output is released, so no unlimited frame comes in between.
  - **`false`** leaves every zone's limiter as it is. Zones added later keep the default.
- **D10.** **Answering needs `admin`.** It changes every zone's limiter, which a `control` key can't (ADR-0044 D3), and it releases the lights for everyone in the home. A `control` client reads the state and can say that an admin has to answer. Clients on the node's machine need no key, as everywhere.
- **D11.** **Without a screen:** `folo flash-warning` prints the warning and its state, and `folo flash-warning --limiter on|off` answers it on the running node. In Docker that is `docker exec <container> folo flash-warning ...`, or the interface from another machine.
- **D12.** **No setting, variable or flag of `folo run` answers it (provisional).** A copied compose file or image would answer for people who never saw the warning.

### The limiter never turns off by itself (ADR-0033 D6)

- **D13.** No answer turns a limiter off.
- **D21.** **A zone write that doesn't say, doesn't turn one off.** `PUT /zones/{id}` replaces the zone, and the default of `flash_limiter.enabled` is false. So a body without a `true` or `false` there keeps the zone's own.
- **D22.** **Turning a limiter off takes the current revision (provisional).** Zone writes have a conflict rule, `If-Match`, but it is optional, and the interface sends none: the last writer wins. An old page or a script that writes back a zone it read before the limiter was turned on would turn it off, with nobody deciding that.
  - So `PUT /zones/{id}` with `flash_limiter.enabled: false` for a zone whose limiter is on is refused with `412 revision_mismatch`, unless `If-Match` names the current revision of the zones.
  - Nothing else about zone writes changes: turning a limiter on, and every other field, still work without `If-Match`.
  - The interface sends a zone's limiter only when the person switched it. When it is refused it keeps the person's other edits, shows the limiter as on, and says so.
- **D14.** **A restore never turns one off.** A zone that is limited now stays limited when the backup has it, by its id, without. A restored zone that isn't there now is limited when the choice is "all zones". The limiters are compared under the lock that keeps other zone writes out, so one turned on while a restore is being prepared stays on too.
- **D15.** **Every import follows the same rule** as a restore: `folo config import`, and the one a start makes by itself when the node has no zones yet. That start can come after the answer, which a person may give before there is any zone. The output is held again before an import writes anything, and released once the imported zones are limited and saved. So an import that fails halfway, is killed or loses power leaves the lights off, and the warning is asked again. An import that fails without changing the zones puts the answer back.
  - **Over zones that can't be read,** damaged or from a newer version, an import keeps every limiter it can still read. When it can't read them all the zones are imported, the output stays held, and the command says why.
  - **After an import that stopped halfway,** a limiter that was on in one zone only may be gone with that zone. The output is held, so a person answers again before any light, but "Continue without it" doesn't bring that limiter back.
- **D16.** Turning a zone's limiter off stays possible, by an admin, in that zone. The node doesn't turn it on again. A document edited by hand and reloaded is taken as it is written.

### The other cases

- **D17.** **Backups don't hold the answer, and a restore doesn't change it.** A backup restored on another machine may be another home, so that node asks. The same node keeps its answer.
- **D18.** **A source drives no lights,** so it holds nothing, and its answer is `409 not_a_controller`. Its first run still shows the warning. A source that becomes a controller is held until it is answered there.
- **D19.** **The demo isn't held,** because it reaches simulated devices only. The warning is unanswered in it, so the interface shows it.
- **D20.** **The interface uses the node's answer.** While the warning is unanswered it opens at the warning, whatever the browser remembers, and once it is answered no other browser asks. Someone who can't answer may leave it to an admin, which counts as unanswered: nothing is stored, and no section opens until there is an answer. The browser no longer keeps the limiter choice. A choice kept by an earlier build isn't taken over: that node is held and asks (D7). A zone added there before the answer has no limiter until the answer turns it on.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Relax ADR-0033 D4 to "when the interface is first opened" | Nothing to build | Lights are driven before anyone saw the warning, always on a node without a screen |
| A setup from before the hold goes on, with a reminder | No home goes dark in an unattended update | Rests on a guess about which homes those are (D7), and lights some that nobody ever answered for |
| Hold only until the limiter is on | No question to answer | Turns the limiter on by default, which ADR-0033 decided against |
| The answer in `node.toml`, a variable or a flag | Easy for Docker | Copied with the file, so it answers for people who never saw the warning |
| The answer in `zones.json` | No new file | Goes into backups and through every zone write; a restore would answer for another home |
| `If-Match` on every zone write | One rule, and no edit is ever lost to an older page | Breaks every client that writes zones without it, for fields where the last writer may win |
| Refuse to turn a limiter off in `PUT /zones/{id}`, with a request of its own for it | The clearest | A new request, and a zone no longer round-trips |
| Let `control` keys answer | Anyone in the home can start the lights | They would change every zone's limiter, which they may not |

## Consequences

- A new node with zones stays dark until someone answers. Scripts that set up a node, and tests that drive a provider, have to answer first.
- The contract gets `FlashWarning`, `FlashWarningAnswer`, the two requests, and `flash_warning` in the state and the node's status. The client API goes to 1.10.0.
- A client that turns a limiter off has to send `If-Match`. One that writes whole zones without it is refused where it would have turned a limiter off, and works as before otherwise.
- An unattended update to this version leaves a home dark until someone answers. The release notes have to say so, before the update.
- An older build neither holds the output nor limits new zones. A zone made while such a build runs on the home stays without the limiter after updating again, also when it was chosen for all zones. The release notes have to say that too.
- Documents that change: [client API](../specs/client-api.md), [configuration model](../specs/config-model.md), [control plane](../architecture/control-plane.md), [providers](../architecture/providers.md), [user interface](../architecture/ui.md), [capabilities](../architecture/capabilities.md), [security](../architecture/security.md), [testing policy](../process/testing-policy.md) and [run from source](../guides/run-from-source.md).
- To verify: no provider gets a frame while held; the first frame after an answer with the limiter is limited; each start of D6 and D7: a new node, an import on a first start, a setup from before; that a damaged file holds; that an import killed after it wrote the zones leaves the output held; that no restore, import, answer, scene apply or Reset all turns a limiter off, nor a zone write without the field or with an old revision.
