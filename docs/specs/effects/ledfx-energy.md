# The Energy scene (`ledfx-energy`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Three bars, one each for lows, mids and highs, over the whole strip. Each grows from the middle outwards with its band's level; where they overlap, the brighter color wins per channel. A long low note fills the strip blue to uv; mids are pink to purple; highs purple to indigo.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 90 | `fill` | center | - | blue, navy, uv |
| 2 | all | 250–3000 | level | −52 / −22 | 0 / 90 | `fill` | center | - | pink, magenta, purple |
| 3 | all | 3000–10000 | level | −64 / −34 | 0 / 90 | `fill` | center | - | purple, violet, indigo |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
