# The Scan multi scene (`ledfx-scan-multi`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Three eyes bounce along the strip over a dim glow, one each for lows, mids and highs: the lows eye is the widest and fastest, the highs eye the narrowest and slowest.

- Uses the `scan` motion mode ([`mode-scan`](mode-scan.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 250 | `scan` | forward | floor 0.1, speed 450, width 15 | blue, navy, uv |
| 2 | all | 250–3000 | level | −52 / −22 | 0 / 250 | `scan` | forward | floor 0.1, speed 400, width 12 | pink, magenta, purple |
| 3 | all | 3000–10000 | level | −64 / −34 | 0 / 250 | `scan` | forward | floor 0.1, speed 350, width 10 | purple, violet, indigo |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
