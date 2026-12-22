# The Scroll scene (`ledfx-scroll`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

Three streams born at the middle of the strip that travel outwards and fade: blue tones for lows, pink for mids, violet for highs. The newest color sits at the center and older ones move toward both ends.

- Uses the `scroll` motion mode ([`mode-scroll`](mode-scroll.md)).
- Under a steady tone the lows and mids travel about 180 cells per second from the middle. The highs travel several times faster.

## What is not established

- The highs layer's speed, the lows layer's width and release, and all three level pairs are estimates.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −40 / −14 | 5 / 30 | `scroll` | center | speed 180, width 97 | blue, navy, blue, uv |
| 2 | all | 250–3000 | level | −50 / −23 | 3 / 35 | `scroll` | center | speed 180, width 100 | navy, uv, pink |
| 3 | all | 3000–10000 | level | −59 / −28 | 35 / 60 | `scroll` | center | gain 0.8, curve 1.2, speed 700, width 100 | purple, purple, violet, indigo |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 2.392 at most (0–255 scale), with 18% to 24% of frames identical as 8-bit.

## LedFx documentation

The LedFx quick start names Scroll as the effect to try first; no page describes it.
