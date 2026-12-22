# The `fire` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/fire.py`; the engine still draws today's ported mode)

Id `mode-fire` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

Sparks at the start of the line heat it. The heat rises toward the far end, spreads and cools, and flames reach higher when it's louder.

## Inputs and parameters

`v`, `palette`, `floor` and `speed` (cells per second, 0–2000). `width` (size) isn't used.

- `k = floor + (1 − floor) · v`: the [lifted level](modes-common.md#glow).
- `z = max(1, round(0.06 · L))`, halves to even: the spark cells.

## State

A heat value per cell (0 at first), the fraction of a cell the heat has yet to rise (0 at first), and the time `T` in seconds: the sum of every `dt`, this frame's included.

## Each frame

In this order:

1. **Rise:** add `speed · dt` to the fraction, take its whole part `m`, and move the heat `m` cells toward the far end. The vacated cells are 0; what passes the end is gone.
2. **Spread:** every cell but the first and last becomes `0.25 · before + 0.5 · itself + 0.25 · after`, all computed from the values before this step.
3. **Cool:** multiply each cell by `exp(−c · max(speed, 1) · dt / (L · (1 + 4 · k)))`. The cooling rate varies along the line and in time, with `u = i / L`:

   `c = 7 + 2.45 · (cos(2π · 4.744 · u + 4π · T) − cos(2π · 13.44 · u − 1.2π · T))`

   `4.744` was fitted from measured output frames, not taken from any source code, and is kept. A clean writer should be able to reproduce it by measuring the output through the renderer's public entry point, as this specification was [written](modes-common.md).

4. **Spark:** with probability `0.3 + 0.5 · k` (one draw per frame), draw `B` uniform in `[0.6, 1]` once, and for each of the first `z` cells its own `F` uniform in `[0.85, 1]`. Such a cell becomes the larger of its heat and `(0.55 + 0.45 · k) · B · F`.
5. **Draw:** cell `i` with heat `g` is `palette(g) · min(1, 1.8 · g)`.

## Edge cases

- **Silence:** sparks still come (probability 0.3 without glow), smaller and cooled faster, so the flames stay low.
- **Speed 0:** the heat doesn't rise; it only spreads, and cools as at speed 1.
- **The level affects** cooling, the spark's chance and its heat, never the rise speed or the drawing of heat that is there.
- **Lines of one or two cells:** the current output cools them less than step 3 says. A rewrite follows step 3.

## Reference values

White palette, `L` 200, speed 0, `v = 0`, `floor` 0: after a first frame with a spark, the 12 spark cells show values from about 0.5 · 255 to 255. With no further spark, spreading takes cell 11 from `a` to about `a · 3 / 4` and gives cell 12 `a / 4` on the next frame.
