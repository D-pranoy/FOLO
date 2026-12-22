# The `flow` mode

Status: Proposed · Implementation: Partial (rewritten in `source/folo_source/effects/moving/flow.py`; the engine still draws today's ported mode)

Id `mode-flow` in [the clean-room list](README.md#the-clean-room-rewrite-gate). The line, levels, hits, colours, glow and state are in [what the moving modes share](modes-common.md).

Soft blobs of palette colour drift along the line, pushed faster by the level. They come from three sine waves that move against each other.

## Inputs and parameters

`v`, `palette`, `floor`, `speed` (cells per second, 0–2000) and `width` (size, 1–100 %).

- `W = max(2, width / 100 · L)`: the main wavelength in cells.

## State

A distance `D`, 0 at first.

## Each frame

1. **Advance:** `D = D + speed · (0.4 + 2.6 · v) · dt`.
2. **Waves** at cell `i` (angles in radians):

   | Wave | Value |
   |---|---|
   | `w1` | `sin(2π · (i − D) / W)` |
   | `w2` | `sin(2π · (0.53284 · i + 0.29927 · D) / W + 1.7)` |
   | `w3` | `sin(2π · (i + 0.3 · D) / (2.3 · W) + 4.1)` |

   `0.53284` was fitted from measured output frames, not taken from any source code, and is kept. A clean writer should be able to reproduce it by measuring the output through the renderer's public entry point, as this specification was [written](modes-common.md).

3. **Brightness:** `s = 0.5 + 0.5 · (w1 + 0.8 · w2 + 0.5 · w3) / 2.3`, and `b = s^1.6`.
4. **Colour position:** `P = i / L + D / (3 · L) + 0.25 · b`, folded back and forth into 0–1: `t = 1 − abs(1 − (P mod 2))`.
5. **Draw:** cell `i` is `palette(t) · b · k`, with `k` the [lifted level](modes-common.md#glow).

## Edge cases

- **Speed 0:** a still pattern whose brightness follows the level.
- **`v = 0`:** black without glow; with glow the blobs keep drifting, at 0.4 × `speed`.

## Reference values

White palette, `L` 40, size 20 (`W` 8), speed 0, `v = 1`, `floor` 0: cells 0–6 are 107, 143, 146, 108, 54, 18, 8.
