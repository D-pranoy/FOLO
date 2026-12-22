# The Bands scene (`ledfx-bands`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Six equal zones along the strip, lows to highs, each a bar filling from the zone's start with its band's level.

- The six bands split 30 to 15000 Hz in equal ratios: edge i is 30 × 500^(i/6). The thresholds step evenly from −50 / −18 to −72 / −40 dBFS.

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 0–0.166667 | 30–84.52 | level | −50 / −18 | 0 / 150 | `fill` | forward | - | blue, navy |
| 2 | 0.166667–0.333333 | 84.52–238.11 | level | −54.4 / −22.4 | 0 / 150 | `fill` | forward | - | navy, uv |
| 3 | 0.333333–0.5 | 238.11–670.82 | level | −58.8 / −26.8 | 0 / 150 | `fill` | forward | - | uv, pink |
| 4 | 0.5–0.666667 | 670.82–1889.88 | level | −63.2 / −31.2 | 0 / 150 | `fill` | forward | - | pink, magenta |
| 5 | 0.666667–0.833333 | 1889.88–5324.3 | level | −67.6 / −35.6 | 0 / 150 | `fill` | forward | - | magenta, purple |
| 6 | 0.833333–1 | 5324.3–15000 | level | −72 / −40 | 0 / 150 | `fill` | forward | - | purple, violet |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 0.001 at most (0–255 scale), with 97% to 98% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
