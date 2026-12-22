# ADR-0039: Following a changed LED count

Status: Accepted
Date: 2026-12-22

## Context

The legacy studio polls Hyperion's LED count and rescales its segments, so a longer strip is rendered with more cells. It rewrites the segments each time: a count that drops for a while and comes back leaves them coarser than they were set.

The node followed the count by rewriting each line target's count and the element ranges of its mappings, and left surfaces and scenes alone, so a longer strip got no more cells. Scenes are shared between zones by role, so their `cells` regions can't be rewritten for one zone's strip.

The lead maintainer decided that a changed count rescales surfaces and scenes.

## Decision

- **D1.** When Hyperion's LED count changes, the node gives each line target that covered the whole strip the new count (`geometry.count` and the address `count`), and each strip surface that only such targets read, through manual mappings, the new width.
- **D2.** The node rewrites no range and no region. A surface gets `cells_width`, the length its layers' and mappings' `cells` are written for, and a mapping gets `elements_count`, the count its `elements` are written for. Both are removed when the strip has that length again.
- **D3.** Positions are stretched where they are read, with the studio's arithmetic: manual ranges when the controller plans them, and `cells` regions in a copy of the scene, per surface, in `config.apply`. A scene applied to such a surface is scaled to its `cells_width`.
- **D4.** Only a change is followed. The node keeps the last count of each Hyperion instance in `led-counts.json` in its data folder. A target that covers another number of LEDs than that count, and not the present one either, is deliberately partial and stays. The zones are written to disk before the count is. The first describe of an instance follows every target. An instance split by hand (a target starts past LED 0) is left alone.
- **D5.** `led-counts.json` is an optional entry of a backup (this adds to [ADR-0038](ADR-0038-content-library.md) D26 and D27). A restore puts it back with the zones, also one finished at the next start. A backup without it empties the file.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Rewrite ranges and regions, as the studio does | The stored numbers are LED numbers | A passing drop coarsens them for good; a shared scene fits one zone only |
| Copy the scene for the zone and rewrite the copy | No new field | Ends the sharing for good, and still coarsens |
| Keep originals beside the rewritten numbers | The stored numbers are LED numbers | Two copies to keep in step with every edit |

## Consequences

- After a change, `cells` and `elements` of that surface and mapping are written in the old length's numbers. A client that edits them shows them against `cells_width` and `elements_count`, or removes both fields and writes present numbers.
- A restore keeps a deliberately partial target partial. Without the counts, as after restoring a backup that lacks them, the next describe follows every target.
- A node without D5 refuses a backup that holds the file.
- `relative` and `rect` regions, and canvases, are unchanged.
