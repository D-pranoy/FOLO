# The Scan multi scene (`ledfx-scan-multi`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Three eyes bouncing independently, one each for lows, mids and highs, each dim and still while its band is silent.

- Uses the `scan` motion mode ([`mode-scan`](mode-scan.md)).

## What is not established

- Measured under single loud tones on 300 cells: the lows eye is about 15% wide and moves about 400 cells per second; mids about 12.5% and 350 to 400; highs about 10% and about 350. Exact values, especially the lows layer, are not established.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 60–100 | level | −50 / −13 | 3 / 0 | `drops` | center | gain 0.8, curve 2, speed 500, width 1 | blue, navy, navy |
| 2 | all | 250–3000 | level | −52 / −22 | 1 / 250 | `scan` | forward | floor 0.09, speed 400, width 12 | pink, magenta, magenta, purple |
| 3 | all | 3000–10000 | level | −64 / −34 | 0 / 250 | `scan` | forward | floor 0.1, speed 350, width 10 | purple, violet, indigo |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 5.323 at most (0–255 scale), with 0% to 0% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
