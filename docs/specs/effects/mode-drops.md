# The `drops` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/drops.py`; the engine still draws today's ported mode)

Id `mode-drops` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

Each hit drops a ripple at a random place. It spreads in both directions and fades.

## Inputs and parameters

Hits, `x`, `palette`, `floor`, `speed` (cells per second, 0–2000), `width` (size, 1–100 %) and `release` (ms).

- `h = max(1.5, width / 100 · L) / 2`: a ripple's half-width in cells.
- `τ = max(release / 1000, 0.02)`: the fade time constant in seconds.

## State

Up to 32 live ripples, each with a centre `c`, a colour position `u`, a strength `a` and an age. None at first.

## Each frame

1. **Spawn:** on a [hit](modes-common.md#hits), if fewer than 32 ripples are alive, add one: `c` uniform in `[0, L − 1]` (not rounded), `u` uniform in `[0, 1]`, independent of each other, `a = x` of this frame (not `v`), age 0. A hit while 32 are alive is ignored.
2. **Age:** add `dt` to every ripple's age, the new one's included. Its fade is `f = exp(−age / τ)` and its radius `r = speed · age`.
3. **Remove** a ripple once `f < 0.02`, or once no part of it can touch the line (both edges have left it).
4. **Draw:** cell `i` gets, from each ripple, `palette(u) · a · f · max(0, 1 − abs(d − r) / h)` with `d = abs(i − c)`: a triangle of half-width `h` at the distance `r` on both sides of `c`. While `r` is small the two sides overlap and are one spot.

The output is, per channel, the largest of all ripples and the [backdrop](modes-common.md#glow).

## Edge cases

- **Speed 0:** a still spot that fades where it landed.
- **No hits:** only the backdrop.
- **Level changes after a hit** don't affect the ripple: its strength is fixed when it spawns.
- **Ripples don't wrap** around the ends.

## Reference values

White palette, `floor` 0, speed 0, release 0, `dt` 0.01 s, a hit with `x = 1`: the spawn frame's strength is `255 · exp(−0.5)`, about 154.7 at the centre, and each following frame is `exp(−0.5)` of the one before. It is gone after 0.08 s.
