# The Scan scene (`ledfx-scan`)

Status: Proposed (a draft: not yet precise enough to implement) · Implementation: Not started (clean-room rewrite)

LedFx-inspired. Read with the [shared definitions](ledfx-scenes.md), which give the columns, defaults, colors and edge cases.

## What it draws

One eye, about a fifth of the strip wide, bounces from end to end, faster the louder the bass, and stops in place when the bass is silent, where it stays as a dim glow.

- Uses the `scan` motion mode ([`mode-scan`](mode-scan.md)), driven by one bass layer: tones at 1000 and 6000 Hz don't move it.

## What is not established

- At a loud bass tone the eye moves about 500 cells per second and is about 20% of the strip wide (measured on 300 cells). The idle glow is about 0.1. Its colors, exact speed, band edges and release are not established.

The table below is the closest stack found. Do not implement from it until these points are settled.

## Best estimate

| # | Region | Band | Trigger | Levels | Att / rel | Mode | Direction | Other | Palette |
|---|---|---|---|---|---|---|---|---|---|
| 1 | all | 30–250 | level | −48 / −14 | 8 / 320 | `scan` | forward | floor 0.1, speed 605, width 1 | navy, navy, uv, pink, magenta, purple, purple, navy |

## Accuracy

On a second set of signals (a medley, a second song and kicks with gaps), at 30, 61 and 144 cells: mean absolute difference 14.540 at most (0–255 scale), with 0% to 0% of frames identical as 8-bit.

## LedFx documentation

LedFx has no user documentation for it.
