# The Lava lamp scene (`ledfx-lava-lamp`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Large soft blobs of color drifting slowly along the whole strip over a glow, pushed a little faster by the music.

- Uses the `flow` motion mode ([`mode-flow`](mode-flow.md)).

## What is not established

- Established: flow blobs about a third of the strip long, drifting about 10 cells per second, with a glow of about a quarter brightness. The number of layers, bands, palettes and response are not established.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 40–300 | level | −50 / −14 | 3 / 1100 | `flow` | forward | floor 0.3, speed 10, width 38 | all eight, in table order |
| 2 | all | 2000–2500 | level | −44 / −14 | 220 / 800 | `spectrum` | reverse | gain 0.8 | magenta, navy, uv |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 18.934 at most (0–255 scale), with 0% to 0% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
