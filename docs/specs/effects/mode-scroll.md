# The `scroll` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/scroll.py`; the engine still draws today's ported mode)

Id `mode-scroll` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

The colour of the moment enters at the start of the line and streams toward the far end, fading as it goes.

## Inputs and parameters

`v`, `palette`, `floor`, `speed` (cells per second, 0–2000) and `width` (size, 1–100 %).

- `W = max(1, width / 100 · L)`: the trail length in cells.

## State

A trail of `L` colours, all black at first, and the distance travelled that hasn't yet moved the trail a whole cell (0 at first).

## Each frame

In this order:

1. **Fade:** multiply every trail colour by `exp(−3 · max(speed, 1) · dt / W)`. A colour that has travelled `W` cells is down to about 5 %.
2. **Move:** add `speed · dt` to the distance. Take its whole part `m`, keeping the fraction. Move the trail `m` cells toward the far end; what passes the end is gone.
3. **Enter:** let `C = v · palette(v)`. The `m` cells vacated at the start (all `L` when `m ≥ L`) become `C`. Cell 0 becomes the larger of its colour and `C`, channel by channel.

The output is the trail, combined with the [backdrop](modes-common.md#glow).

## Edge cases

- **Speed 0:** nothing moves. Cell 0 holds the largest value of each channel it has been given, fading as at speed 1.
- **Speed below 1:** the trail moves at that speed but fades as at speed 1.
- **Several cells a frame:** all the vacated cells get the same colour at full strength.
- **Silence:** `C` is black, and the trail streams out and fades.

## Reference values

One-colour white palette, `floor` 0, `L` 40, speed 100, size 100, `dt` 0.01 s: a single frame at `v = 1` followed by frames at `v = 0` shows one lit cell, moving one cell a frame, at 255, 236, 219, 203, 188.
