# ADR-0057: Which surfaces a source renders

Status: Proposed
Date: 2026-12-24

## Context

Two lists tie a surface to a source:

- `zones[].surfaces[].sources` in `zones.json`: the sources that drive the surface, in priority order. The compositor shows only these sources, and drops any other's frames ([pipeline](../architecture/pipeline.md)).
- `sources[].surfaces` in `sources.json`: the surfaces assigned to the source. The node built the source's `config.apply` from this list alone ([control plane](../architecture/control-plane.md#supervision)).

Only the migration, the demo home and a client's own `PUT /sources/{id}` write the second list. A zone made with `POST /zones` names its sources in the first list only, and the priority list on the Sources page changes only the first one. Such a surface was assigned to no source: no frame ever reached it, and its lights showed the background.

## Decision

- **D1.** **A source renders the surfaces that name it.** Its `config.apply` holds the surfaces of effectively active zones whose `sources` include it, whether or not `sources.json` lists them, or lists the source at all.
- **D2.** **`sources[].surfaces` keeps its meaning.** The surfaces it lists are assigned too, also when they don't name the source.
- **D3.** **Order:** the listed surfaces first, in the list's order, then the others in the order of `zones.json`. Each surface is assigned once. A home whose list is complete, such as a migrated one, gets the same configuration as before.
- **D4.** At most 64 surfaces are assigned, the limit of `config.apply` ([source link](../specs/source-link.md)). The ones past it are left out: they get no frames from this source, and the node logs a warning with the source and their number, once each time the number changes. It checks the sources that have a configuration: its own engine while it runs, and the paired ones.
- **D5.** The node writes neither list to match the other. The assignment is worked out each time the configuration is built, so creating, editing, deleting and restoring zones, pairing and unpairing need no further step.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Only the surfaces' `sources` decide, and `sources[].surfaces` gives the order or goes away | One list. Taking a source out of a surface's priority also stops its rendering, and the capture it wants | Changes the documented meaning of a field that clients may write |
| The node keeps both lists in step at every write | `sources.json` shows the whole assignment | Two documents to write for one change, in every place that writes zones, sources or a restore. A missed place brings the fault back |
| Clients write both lists | No change in the node | Every client has to know it, and a failed second write leaves a dark zone |

## Consequences

- Zones made through the API or the UI get frames without a second write.
- A new zone's `canvas.room` is rendered too, even while nothing is mapped from it, and counts towards the 64. The cut follows the order of D3, so it can fall inside a zone, and activating an earlier zone can push a later one's surfaces out. Assigning mapped surfaces first would help and is left for later.
- A source that comes second in a surface's priority renders and publishes the surface too, at 60 Hz, even while the first source always wins. With a screen switched on, it also captures for a Screen layer there.
- **A change for clients:** emptying `sources[].surfaces` no longer stops a source from rendering a surface that names it. Taking the source out of the surface's `sources`, or deactivating the zone, does.
- More surfaces can make capture wanted, so the node decides it from the effectively active zones, as it does for the engine: a zone suppressed by a target conflict captures nothing ([ADR-0036](ADR-0036-controller-output.md) D3, [ADR-0037](ADR-0037-display-capture-agent.md) D3).
- A change of priority can now renumber a source's surfaces, as activating a zone does.
- While `sources[].surfaces` lists a surface, taking the source out of the surface's `sources` doesn't stop the source from rendering it, as before. Its frames are dropped, but a Screen layer on it keeps the capture wanted.
- A source that is unpaired and pairs again under the same id gets the surfaces that still name it.
- Documents changed: [control plane](../architecture/control-plane.md#supervision), [configuration model](../specs/config-model.md).
- **Provisional, for the owner to confirm:** whether the first alternative follows, so that a surface's `sources` alone decide.
