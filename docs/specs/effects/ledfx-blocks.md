# The Blocks scene (`ledfx-blocks`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A spectrum laid along the strip in solid blocks of color: blue, uv, magenta and pink in turn.

## What is not established

- The layout (one spectrum layer whose palette repeats colors to make blocks) is established. The palette, levels and response are estimates.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–15000 | level | −74 / −35 | 8 / 180 | `spectrum` | forward | gain 0.8, curve 0.7 | blue, blue, uv, uv, magenta, magenta, pink, pink |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 5.867 at most (0–255 scale), with 11% to 11% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
