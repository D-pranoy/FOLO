# The Strobe scene (`ledfx-strobe`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

The whole strip flashes on each low onset, sweeping out from the middle within a frame or two, a new color of the eight each time, and dies away quickly. Small pink sparks appear at random cells on onsets.

- Uses the `wipe` motion mode ([`mode-wipe`](mode-wipe.md)) for the flash and `drops` with speed 0 for the sparks.
- The sparks are the less certain layer: they account for almost all of the remaining difference below.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 25–150 | hits | 3 / 11 | 0 / 60 | `wipe` | center | speed 2000, width 100 | all eight, in table order |
| 2 | all | 2000–10000 | hits | 4 / 13 | 0 / 60 | `drops` | forward | speed 0, width 3 | pink, magenta |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 0.022 at most (0–255 scale), with 63% to 100% of frames identical as 8-bit.

## LedFx documentation

LedFx lists a Strobe among its beat effects on its [configuring page](https://docs.ledfx.app/en/latest/configuring.html); nothing describes its look.
