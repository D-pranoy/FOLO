# ADR-0046: The same target id on two provider instances is two targets

Status: Proposed
Date: 2026-12-23

## Context

[ADR-0036](ADR-0036-controller-output.md) D4 says two targets are shared when they have the same id, whatever their provider instances. The controller's output also told targets apart by id alone.

A target's id is what its provider calls it, and providers reuse names: every WLED device's strip is `strip` ([WLED](../integrations/wled.md)). Two WLED devices in zones of their own therefore counted as one shared light, and the later zone was switched off. A migrated Hyperion strip, also `strip`, clashed with a WLED one in the same way.

## Decision

Supersedes ADR-0036 D4.

- **D1.** **A target is identified by its provider instance and its id.** Two targets are shared when they are on the same provider instance and have the same id, **or** overlapping addresses there: overlapping LED ranges, or at least one Hue channel in common. Two instances that happen to reach the same physical device still aren't detected.
- **D2.** Targets with no provider instance yet share by id among themselves only.
- **D3.** The controller keeps patterns, the flash limiter's history on a take-over, and the targets it starts by the same pair. The live topic `target:<id>` has no instance: when driven targets of two instances have the same id, it shows the one of the zone that comes first in `zones.json`.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Unique ids from the providers (`<instance>/strip`) | One id everywhere, the live topic included | Breaks stored and migrated zones, and the id is what providers look a target up by |
| A separate field for the provider's own name of a target | Zone ids are free to be unique | A contract change, and every client that makes targets has to fill it in |
| Relax the zone check only | Smallest change | The output would still mix the two up: one device's sender would not start its target |

## Consequences

- Two WLED devices, or a migrated Hyperion strip and a WLED one, run side by side in zones of their own.
- Within one zone a mapping still names its target by id alone, so one zone can't hold two targets with the same id. Two WLED strips in one zone, and a topic that names the instance, need a contract change.
- The spatial model and the client API say the new rule.
