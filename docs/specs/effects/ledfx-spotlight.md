# The Spotlight scene (`ledfx-spotlight`)

Status: Accepted · Implementation: Done (`scripts/rewritten_scenes.py`)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Still spots appear at random places on onsets and fade out: wide ones in all eight colors for the lows, narrower ones in pink to violet for the highs.

- Uses the `drops` motion mode ([`mode-drops`](mode-drops.md)).

## Layers

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | hits | 2 / 10 | 0 / 700 | `drops` | forward | speed 0, width 8 | all eight, in table order |
| 2 | all | 2000–10000 | hits | 3 / 12 | 0 / 500 | `drops` | forward | speed 0, width 5 | pink, magenta, violet |

The layer order matters: both layers draw from the shared random generator, the lows first.

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), this stack gives the same 8-bit frames as the recording on every frame at 30, 61 and 144 cells.

## LedFx documentation

LedFx's [Spotlight](https://docs.ledfx.app/en/latest/effects/simple/spotlight.html) page: it "spawns short, fading light cones at random positions", with a spot width (percent of the strip), a fade time in seconds, and a spawn rate that rises with musical activity. It describes spots even without music; FOLO's scene was not observed to draw in silence.
