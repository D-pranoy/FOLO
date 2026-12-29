# The Lava lamp scene (`ledfx-lava-lamp`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Large soft blobs of color drift slowly along the whole strip over a clear glow. The lows brighten them and push them a little faster, rising and falling gently.

- Uses the `flow` motion mode ([`mode-flow`](mode-flow.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 150 / 900 | `flow` | forward | floor 0.4, speed 12, width 40 | all eight, in table order |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
