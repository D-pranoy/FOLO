# The Blocks scene (`ledfx-blocks`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A spectrum of the whole range in four flat color blocks, one per quarter of the strip: blue, uv, magenta and pink from low to high.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 0–0.25 | 30–142 | level | −68 / −28 | 0 / 180 | `spectrum` | forward | - | blue |
| 2 | 0.25–0.5 | 142–671 | level | −72 / −32 | 0 / 180 | `spectrum` | forward | - | uv |
| 3 | 0.5–0.75 | 671–3170 | level | −76 / −36 | 0 / 180 | `spectrum` | forward | - | magenta |
| 4 | 0.75–1 | 3170–15000 | level | −80 / −40 | 0 / 180 | `spectrum` | forward | - | pink |

The four bands are equal steps on one logarithmic scale from 30 to 15,000 Hz, so a tone lands where it would on a single spectrum. Each step up lowers the levels by 4 dB.

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on 97% to 99% of frames at 30, 61 and 144 cells. The other frames differ only by floating-point rounding (mean absolute difference below 0.001 on the 0–255 scale).

## LedFx documentation

LedFx has no user documentation for it.
