# ADR-0046: The same target id on two provider instances is two targets

Status: Proposed
Date: 2026-12-23

## Context

[ADR-0036](ADR-0036-controller-output.md) D4 says two targets are shared when they have the same id, whatever their provider instances. The controller's output also told targets apart by id alone.

A target's id is what its provider calls it, and providers reuse names: every WLED device's strip is `strip` ([WLED](../integrations/wled.md)). Two WLED devices in zones of their own therefore counted as one shared light, and the later zone was kept inactive. A migrated Hyperion strip, also `strip`, clashed with a WLED one in the same way.

## Decision

Supersedes ADR-0036 D4. Its other decisions stand.

- **D1.** **Across zones, a target is identified by its provider instance and its id. Within a zone, its id alone still names it.** Two targets are shared when they are on the same provider instance and have the same id, **or** overlapping addresses there: overlapping LED ranges, or at least one Hue channel in common. Two instances that happen to reach the same physical device still aren't detected.
- **D2.** Targets with no provider instance yet share by id among themselves only.
- **D3.** The controller keeps patterns, the flash limiter's history on a take-over, and the targets it starts by the same pair. The live topic `target:<id>` has no instance: when driven targets of two instances have the same id, it shows the one of the zone that comes first in `zones.json`. When that zone stops driving it, the topic shows the other device's target.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Unique ids from the providers (`<instance>/strip`) | One id everywhere, the live topic included | Breaks stored and migrated zones, and the id is what providers look a target up by |
| A separate field for the provider's own name of a target | Zone ids are free to be unique | A contract change, and every client that makes targets has to fill it in |
| Relax the zone check only | Smallest change | The output would still mix the two up: one device's sender would not start its target |

## Consequences

- Two WLED devices, or a migrated Hyperion strip and a WLED one, run side by side in zones of their own.
- Zones the old check kept inactive only because of a shared id come on after the update, since their stored flag is still active. Nobody has to press anything for that, and it can surprise people in homes that work today:
  - **A zone that works today can go dark.** The zone that comes on may come earlier in `zones.json` and share a light with it, and the first one in the file keeps a shared light. Example: A and B each have a WLED `strip`, on two devices, and B and C share a Hue channel. Today A holds B back, so C runs. Afterwards B runs and holds C back.
  - **One WLED device can be driven twice.** If it is set up both through Hyperion and directly, both targets may be called `strip`, and until now that shared id kept one of the two zones off by luck. Afterwards both zones send to the same LEDs, which will probably flicker. FOLO can't see that the two are one device (D1), so the person has to turn one zone off.
  - **A screen can start to be captured.** When the zone that comes on has a Screen layer and its screen input is on, capture starts with it, on Linux perhaps with the system's question for consent.
- The release notes have to say these three things.
- Within one zone a mapping still names its target by id alone, so one zone can't hold two targets with the same id. Two WLED strips in one zone, and a topic that names the instance, need a contract change.
- The spatial model, the client API and the capabilities document say the new rule.

## Proposal: tell people once, after the update

Not decided and not built. Today only the log names a zone that is held back: the Zones page shows the stored switch, so such a zone says "On" while its lights are off.

- **What changed can be worked out at the start,** without knowing how the last start went: the node runs the check on `zones.json` with the old rule and with the new one. The zones whose result differs are those that come on or go dark.
- **Told once:** the node stores that the person has seen it, and gives the list to the UI until then. The UI shows a card: "After the update, these zones are on: ... These are off, because another zone uses the same light: ...", with a link to each zone.
- **Cost:** small in the node (the old rule kept as one function, one stored mark), but it needs a new field in the client API and a card in the UI, and the old rule can go again some versions later.
- **What it can't tell:** that a strip is driven twice, since FOLO doesn't know it is one device. The card can only ask people to look, when a zone that comes on has a WLED target and another a Hyperion one.
