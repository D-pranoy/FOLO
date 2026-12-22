# The Fire scene (`ledfx-fire`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Flames rising from the start of the strip, driven by the bass: sparks at the base heat the strip, the heat travels up, and the flames reach higher the louder the bass. A low glow remains in silence.

- Uses the `fire` motion mode ([`mode-fire`](mode-fire.md)), which draws from the shared random generator.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 30 / 400 | `fire` | forward | floor 0.25, speed 90, width 20 | navy, uv, violet, magenta, pink |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx has a matrix effect called Flame, a different effect; no page describes Fire.
