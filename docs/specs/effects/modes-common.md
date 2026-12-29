# Moving modes: what they share

Status: Proposed · Implementation: Partial (the rewrite is in `source/folo_source/effects/moving/`; the engine still draws today's ported modes)

Read this with each moving mode's specification: [scroll](mode-scroll.md), [drops](mode-drops.md), [scan](mode-scan.md), [wipe](mode-wipe.md), [flow](mode-flow.md) and [fire](mode-fire.md). A mode specification and this document together are the whole description of the mode.

Both were written from observation of FOLO's output frames through its renderer's public entry point, under [ADR-0038](../../decisions/ADR-0038-content-library.md) D23.

## The line

A mode draws a line of `L` **steps**. Its layer's direction places the steps on the layer's `N` cells (cell `i`, from 0):

| Direction | Step of cell `i` | `L` |
|---|---|---|
| `forward` | `i` | `N` |
| `reverse` | `N − 1 − i` | `N` |
| `center` | `⌊abs(i − (N − 1) / 2)⌋` | `⌈N / 2⌉` |
| `edges` | `min(i, N − 1 − i)` | `⌈N / 2⌉` |

In the mode specifications, "cell", `i` and "the far end" mean steps: step 0 is the start of the line and step `L − 1` its far end.

## Levels

Each frame the audio visualizer gives the layer two values from 0 to 1, the same as for the other modes (their computation isn't part of the rewrite):

- **target `x`:** the band's level after threshold, ceiling, gain and curve. On the beat trigger it is above 0 only for a moment after each beat of the layer's grid.
- **level `v`:** `x` after attack and release smoothing.

A mode uses `v` unless its specification says `x`.

## Hits

Drops and wipe react to **hits**. One rule serves every trigger:

- A hit happens on a frame where `x ≥ 0.5`, if the detector is armed and at least 60 ms have passed since the last hit. A hit disarms it. A frame with `x < 0.25` arms it. It starts armed. Smoothing (`v`) plays no part.
- **Time** is the frames' own: the 60 ms is the sum of `dt` since the last hit's frame, not wall-clock time.
- **Beat trigger:** `x` is 0 except during a beat's pulse, which starts on the beat's frame and lasts 40 ms or three times the attack, whichever is longer. The hit comes on the first frame of the pulse where `x` reaches 0.5, which needn't be the beat's frame; a beat whose `x` reaches 0.5 only after its pulse gives none. Because `x` falls between pulses, the detector arms again however slowly `v` releases. Pulses that run into each other, with no frame below 0.25, give one hit.

## Colours

`palette(t)`, for `t` from 0 to 1, interpolates linearly in RGB between the layer's palette colours, spaced evenly: the first at 0, the last at 1. A palette of one colour gives that colour. With album colours on, the replaced palette is used.

## Glow

`floor` is the layer's idle glow (0–1). Each mode says how it uses it. Two forms recur:

- **lifted level:** `k = floor + (1 − floor) · v`
- **backdrop:** cell `i` is `floor · palette(i / (L − 1))` (`palette(0)` when `L` is 1), combined with what the mode draws by taking the larger value of each channel

## Frames and state

- A frame has a time step `dt` in seconds: the time since the layer's previous frame (the executor caps it). The first frame has one too, and state advances on it like on any other.
- Colours are on the 0–255 scale. Channels are kept unrounded in the mode's state; the output rounds toward zero.
- Modes keep their state per layer. It starts over when `L` changes. Changing speed, size, palette or direction (at the same `L`) keeps it.
- Frames keep coming in silence, with `x` 0, so motion, fades and releases go on.

## Golden tests

Scroll, scan, wipe and flow are deterministic. Drops and fire use the layer's random generator; their specifications give the distributions, not the order of the draws, so their golden frames are the rewrite's own.

The reference values in the specifications were measured from the current output. A rewrite's goldens are regenerated and reviewed ([the gate](README.md#the-clean-room-rewrite-gate)).
