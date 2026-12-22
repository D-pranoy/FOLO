# The Bar scene (`ledfx-bar`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

The whole strip holds a dim color; on each beat the next color of the palette wipes in from the start, brighter.

- Uses the `wipe` motion mode ([`mode-wipe`](mode-wipe.md)) on the beat trigger.
- A beat layer's band and levels only decide how loud a beat must be and how bright it is. With this floor they barely show, so other values give nearly the same frames; the ones below are one such choice.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 80–120 | beat | −70 / −25 | 0 / 400 | `wipe` | forward | floor 0.5, gain 1.5, speed 700, width 30, beats 1 | all eight, in table order |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 0.008 at most (0–255 scale), with 97% of frames identical as 8-bit.

## LedFx documentation

LedFx's [Bar](https://docs.ledfx.app/en/latest/effects/simple/bar.html) page: "A bar that moves with the beat", over two beats, with wipe, bounce and in-out modes. The observed scene wipes a new color per beat.
