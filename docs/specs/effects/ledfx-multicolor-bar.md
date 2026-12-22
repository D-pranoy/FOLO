# The Multicolor bar scene (`ledfx-multicolor-bar`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

The strip stays lit at about half brightness or more; on each beat the next of the eight colors wipes across from the start.

- Uses the `wipe` motion mode ([`mode-wipe`](mode-wipe.md)) on the beat trigger.
- A beat layer's levels only decide how loud a beat must be and how bright it is; with this floor and gain, other values can give the same frames on the signals used.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | beat | −70 / −28 | 0 / 400 | `wipe` | forward | floor 0.55, gain 1.2, speed 900, width 100, beats 1 | all eight, in table order |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx lists Multicolor Bar among its beat effects, with a wipe mode that follows the beat ([configuring page](https://docs.ledfx.app/en/latest/configuring.html)).
