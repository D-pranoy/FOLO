# The `scan` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/scan.py`; the engine still draws today's ported mode)

Id `mode-scan` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

An eye bounces between the two ends, faster and brighter with the level.

## Inputs and parameters

`v`, `palette`, `floor`, `speed` (cells per second, 0–2000) and `width` (size, 1–100 %).

- `W = max(1, width / 100 · L)`: the eye's length in cells, not rounded.
- `R = L − W`: how far it can travel.
- `e = min(max(W / 4, 0.5), 2)`: the length of its soft edges.

## State

The position `p` of the eye's start, from 0 to `R` (0 at first), and its heading (first toward the far end).

## Each frame

1. **Move** `p` by `speed · v · dt` along the heading.
2. **Bounce:** if `p ≥ R`, set `p = R` and head back to the start. Else, if `p ≤ 0`, set `p = 0` and head to the far end. The rest of that frame's distance is dropped.
3. **Draw:** with the eye's centre at `m = p + W / 2`, cell `i` has the coverage `q = min(max(0.5 + (W / 2 − d) / e, 0), 1)` with `d = abs(i + 0.5 − m)`.
4. **Colour:** the whole eye has one colour, `palette(m / L)`. Cell `i` is `palette(m / L) · q · k`, with `k` the [lifted level](modes-common.md#glow).

## Edge cases

- **`v = 0`:** the eye stands still; it is black without glow, and shows at `floor` with it.
- **`R = 0`** (size 100 %, or one cell): the eye doesn't move.
- **Very high speed:** it alternates between the two ends, one frame each.

## Reference values

White palette, `L` 20, size 20 (`W` 4), speed 20, `dt` 0.1 s, `v = 1`: the first frame lights cells 2–5 at 255, and each frame moves it 2 cells. At speed 3 and size 33 (`W` 6.6) the first frame has cell 0 at 158 (`p` 0.3).
