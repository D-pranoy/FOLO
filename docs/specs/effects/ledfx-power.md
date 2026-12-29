# The Power scene (`ledfx-power`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A bass bar grows from the middle. Over it a dimmer spectrum spreads from the middle to both ends, showing each tone at its pitch, and hits from 2 to 10 kHz flash pink and magenta blobs along the strip.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 200 | `fill` | center | - | blue, navy, uv |
| 2 | all | 30–15000 | level | −72 / −32 | 0 / 250 | `spectrum` | center | gain 0.5 | all eight, in table order |
| 3 | all | 2000–10000 | hits | 3 / 12 | 0 / 90 | `spectrum` | forward | curve 1.5 | pink, magenta, pink |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
