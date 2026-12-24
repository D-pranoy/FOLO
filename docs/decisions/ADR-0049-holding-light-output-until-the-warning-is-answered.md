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
- **D3.** **Requests that light something are refused while it is held,** with `409 output_held`: a zone's `identify` and `test`, and the Hue administration action `light_identify`. Nothing is queued: a pattern doesn't start by itself after the answer.
- **D4.** **When in doubt, it is held.** A `flash-warning.json` that can't be read, or that holds anything unexpected, counts as unanswered, and the log says so. A node that can't write the file on its first start doesn't start.
- **D5.** **The hold ends once and doesn't come back.** No request withdraws an answer, and only a failed import does (D15). Answering again changes the choice only.

### Which nodes start out held

- **D6.** **A new node is held,** and so is one that imports a legacy `studio.json` on its first start. That is a first run, and the legacy studio never showed the warning.
- **D7.** **A setup that already ran isn't switched off by an update (provisional).** A node that finds no `flash-warning.json`, but has an identity from an earlier start and a zone with a target, has driven lights before. "Before any light is driven" has passed there, and an update that nobody watches would leave a home dark. Its output goes on, and the interface shows the warning until it is answered.
  - A new node writes the file before it makes its identity, so a node with an identity and without the file comes from an earlier version.
  - An earlier node without targets never drove a light: it is held.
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
- **D14.** **A restore never turns one off.** A zone that is limited now stays limited when the backup has it, by its id, without. A restored zone that isn't there now is limited when the choice is "all zones".
- **D15.** **Every import follows the same rule** as a restore: `folo config import`, and the one a start makes by itself when the node has no zones yet. That start can come after the answer, which a person may give before there is any zone. When the imported zones can't be limited, the answer is forgotten and the output is held again.
- **D16.** Turning a zone's limiter off stays possible, by an admin, in that zone. The node doesn't turn it on again. A document edited by hand and reloaded is taken as it is written.

### The other cases

- **D17.** **Backups don't hold the answer, and a restore doesn't change it.** A backup restored on another machine may be another home, so that node asks. The same node keeps its answer.
- **D18.** **A source drives no lights,** so it holds nothing, and its answer is `409 not_a_controller`. Its first run still shows the warning. A source that becomes a controller is held until it is answered there.
- **D19.** **The demo isn't held,** because it reaches simulated devices only. The warning is unanswered in it, so the interface shows it.
- **D20.** **The interface uses the node's answer.** While the warning is unanswered it opens at the warning, whatever the browser remembers, and once it is answered no other browser asks. The browser no longer keeps the limiter choice. A choice kept by an earlier build isn't taken over: that node asks (D7).

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Relax ADR-0033 D4 to "when the interface is first opened" | Nothing to build | Lights are driven before anyone saw the warning, always on a node without a screen |
| Hold running setups too, after the update | One rule for every node | Turns a home's lights off in an unattended update, for people who have lived with them |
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
- Someone who removes `flash-warning.json` from a set-up node by hand gets D7's reminder in place of the hold.
- Documents that change: [client API](../specs/client-api.md), [configuration model](../specs/config-model.md), [control plane](../architecture/control-plane.md), [providers](../architecture/providers.md), [user interface](../architecture/ui.md), [capabilities](../architecture/capabilities.md), [security](../architecture/security.md), [testing policy](../process/testing-policy.md) and [run from source](../guides/run-from-source.md).
- To verify: no provider gets a frame while held; the first frame after an answer with the limiter is limited; each start of D6 and D7; that a damaged file holds; that no restore, import, answer, scene apply or Reset all turns a limiter off, nor a zone write without the field or with an old revision.
