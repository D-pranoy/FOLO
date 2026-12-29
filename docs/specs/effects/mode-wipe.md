# The `wipe` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/wipe.py`; the engine still draws today's ported mode)

Id `mode-wipe` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

Each hit sweeps the next palette colour across the line, from alternating ends, eased out. Below size 100 % a bar travels instead.

## Inputs and parameters

Hits, `v`, `palette` (its colours one at a time, not interpolated), `floor`, `speed` (cells per second, 0–2000) and `width` (size, 1–100 %).

## State

The number of hits `n` (0 at first) and the sweep's progress `p` from 0 to 1 (0 at first). A sweep is running from the first frame, before any hit.

## Each frame

1. **Hit:** on a [hit](modes-common.md#hits), add 1 to `n` and set `p = 0`.
2. **Advance:** `p = min(1, p + speed · dt / L)`, on the hit frame too. The eased front is at `F = L · (1 − (1 − p)²)`.
3. **Colours:** with `K` palette colours, the sweep's colour is colour number `n mod K` and the previous one is `(n − 1) mod K` (the last colour when `n` is 0).
4. **Direction:** when `n` is even, distances are measured from the start of the line; when odd, from its far end.
5. **Draw,** treating cell `j` (counted in that direction) as the span `[j, j + 1]`:
   - **Size 100 %:** the share of the cell inside `[0, F]` is `s`. The cell is `previous · (1 − s) + current · s`.
   - **Size below 100 %:** with `W = max(1, width / 100 · L)`, `s` is the share of the cell inside `[F − W, F]`. The cell is `current · s`; the rest of the line is black.
6. Multiply by the [lifted level](modes-common.md#glow) `k`.

## Edge cases

- **A hit during a sweep:** the previous colour becomes the whole previous sweep's colour at once, however far that sweep had got.
- **A finished sweep** stays: the full line in its colour, or below size 100 % the bar resting at the end it reached.
- **Below size 100 %** the bar enters from outside the line, so it starts partly hidden.
- **Speed 0:** the front never moves: size 100 % shows the previous colour, a bar shows nothing.
- **Silence:** black without glow.

## Reference values

Palette red, green, blue; `L` 100, speed 100, size 100, `dt` 0.1 s, `v = 1`, a hit on the first frame: green covers the 19 cells at the far end over red, then 36, 51, and reaches the whole line on the tenth frame.
