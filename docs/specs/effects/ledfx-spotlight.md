# The Spotlight scene (`ledfx-spotlight`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Short still spots, about 7 to 9% of the strip wide, appear at random places on onsets and fade out over more than a second, in the eight colors.

- Uses the `drops` motion mode ([`mode-drops`](mode-drops.md)) with speed 0.

## What is not established

- The number of layers, their bands, levels, triggers and the color order are not established. Established: still spots, width about 7 to 9%, a fade whose level falls by about half every 0.5 s.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 0.05–0.95 | 20–6000 | level | −48 / −13 | 0 / 800 | `drops` | forward | gain 0.7, curve 0.8, speed 0, width 9 | indigo, magenta, navy, indigo, magenta, violet, magenta, purple |
| 2 | all | 20–16000 | hits | 4.5 / 9.5 | 0 / 650 | `drops` | forward | gain 0.5, curve 0.8, speed 0, width 6 | uv, purple, violet, uv, pink, magenta, purple, purple |
| 3 | all | 20–20000 | hits | 2 / 9.5 | 0 / 700 | `drops` | forward | gain 0.9, curve 0.8, peak on, speed 0, width 7 | pink, magenta, purple, uv, pink, uv, purple |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 7.303 at most (0–255 scale), with 4% to 4% of frames identical as 8-bit.

## LedFx documentation

LedFx's [Spotlight](https://docs.ledfx.app/en/latest/effects/simple/spotlight.html) page: it "spawns short, fading light cones at random positions", with a spot width (percent of the strip), a fade time in seconds, and a spawn rate that rises with musical activity. It describes spots even without music; FOLO's scene was not observed to draw in silence.
