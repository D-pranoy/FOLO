# The Scroll scene (`ledfx-scroll`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Color streams from the middle of the strip to both ends and fades out on the way: blue shades for the lows, pinks for the mids, violets for the highs. It only shows while there is sound.

- Uses the `scroll` motion mode ([`mode-scroll`](mode-scroll.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 40 | `scroll` | center | curve 2, speed 180, width 100 | navy, blue, uv |
| 2 | all | 250–3000 | level | −52 / −22 | 0 / 40 | `scroll` | center | curve 2, speed 180, width 100 | purple, magenta, pink |
| 3 | all | 3000–10000 | level | −64 / −34 | 0 / 40 | `scroll` | center | curve 2, speed 180, width 100 | indigo, purple, violet |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

The LedFx quick start names Scroll as the effect to try first; no page describes it.
