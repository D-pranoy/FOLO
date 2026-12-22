# The Marching scene (`ledfx-marching`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Many short dashes of color marching along the strip, interfering with each other, faster while the music plays.

## What is not established

- Established: a moving pattern of short dashes, several per strip, over a dim glow. The layers, modes and every value below are not established.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 20–250 | level | −52 / −10 | 40 / 80 | `flow` | forward | floor 0.15, gain 0.8, curve 0.7, speed 0, width 1 | violet, indigo |
| 2 | all | 250–3000 | level | −56 / −22 | 220 / 0 | `drops` | forward | floor 0.09, speed 5, width 100 | pink, navy, purple |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 17.791 at most (0–255 scale), with 0% to 0% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
