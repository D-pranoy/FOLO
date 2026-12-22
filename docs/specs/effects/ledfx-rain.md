# The Rain scene (`ledfx-rain`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Drops appear at random cells on onsets and spread as ripples in both directions, fading as they go: blue and uv ripples for low onsets (widest and fastest), pink and magenta for mids, violet and purple for highs (thinnest and slowest).

- Uses the `drops` motion mode ([`mode-drops`](mode-drops.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | hits | 3 / 11 | 0 / 500 | `drops` | forward | speed 40, width 4 | blue, uv |
| 2 | all | 250–3000 | hits | 3 / 11 | 0 / 450 | `drops` | forward | speed 30, width 3 | pink, magenta |
| 3 | all | 3000–10000 | hits | 4 / 13 | 0 / 350 | `drops` | forward | speed 20, width 2 | violet, purple |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has a matrix effect called Digital Rain, a different effect; no page describes Rain.
