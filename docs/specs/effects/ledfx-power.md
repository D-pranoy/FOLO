# The Power scene (`ledfx-power`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A bass bar that grows from the middle, with flashes on hits above it: a pink pulse for mid onsets and short marks for high onsets.

## What is not established

- Only the bass bar is established. The hit layers' bands, modes, levels and colors are not: the observed flashes cover the whole strip and fade over roughly 100 to 200 ms, with a few single-cell marks.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 200 | `fill` | center | - | blue, navy, uv |
| 2 | all | 3500–12000 | hits | 1 / 9.5 | 0 / 90 | `spectrum` | center | gain 0.8, curve 2 | magenta, pink |
| 3 | all | 3000–3500 | hits | 3.5 / 12 | 0 / 100 | `drops` | edges | gain 0.8, curve 2, speed 120, width 20 | pink, magenta |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 4.833 at most (0–255 scale), with 9% to 10% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
