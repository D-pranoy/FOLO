# The Wavelength scene (`ledfx-wavelength`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A spectrum analyzer laid along the strip: low frequencies at the start, high at the end, each cell lit by the level at its frequency, in all eight colors along the strip.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–15000 | level | −70 / −28 | 0 / 200 | `spectrum` | forward | - | all eight, in table order |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
