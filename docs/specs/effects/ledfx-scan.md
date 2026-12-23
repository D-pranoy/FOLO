# The Scan scene (`ledfx-scan`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

A wide eye bounces from end to end over a dim glow, faster and brighter with the lows. Its color follows its position through the eight colors.

- Uses the `scan` motion mode ([`mode-scan`](mode-scan.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 0 / 250 | `scan` | forward | floor 0.15, speed 500, width 20 | all eight, in table order |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has no user documentation for it.
