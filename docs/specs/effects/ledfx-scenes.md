# LedFx-inspired scenes: shared definitions

Status: Accepted · Implementation: Partial (the clean-room rewrite; the [effect specifications](README.md#the-clean-room-rewrite-gate) list which scenes are rewritten)

What the 18 `ledfx-*` specifications share. A scene is data: an ordered stack of audio-visualizer layers for the role `strip.main`. Each specification gives that stack and what it looks like.

## Names and tags

The item id is `ledfx-<name>`, in the pack `folo/effects`. The scene is named as its specification's title says ("Energy", "Scan multi"), carries the tag `LedFx`, and its description says it is LedFx-inspired. Other descriptive metadata is free.

## Layers

Layers are listed bottom first. The order matters for the random moving modes, which share one random generator.

Every layer:
- is an `audio-visualizer` layer (parameters in the [configuration model](../config-model.md#entities-summary))
- has a `relative` region with `snap: nearest` ([surfaces](../../architecture/pipeline.md#surfaces-and-layer-stacks)), the whole strip unless the table says otherwise
- blends with `max`, is enabled and is not solo
- unless its table says otherwise, has `gain` 1, `peak` off, `curve` 1, `floor` 0, `beats` 1, `speed` 120 and `width` 20 (the last two are only used by moving modes)

**Columns.** *Band* is `freq_lo`–`freq_hi` in Hz. *Levels* is `threshold` / `ceiling`: dBFS on the `level` and `beat` triggers, dB above the band's running average on `hits`. *Att / rel* is `attack` / `release` in ms.

**Colors** are the studio's eight ("Deep Night"):

| Name | Value |
|---|---|
| blue | `#0033CC` |
| navy | `#000080` |
| uv | `#4B00FF` |
| pink | `#FF3399` |
| magenta | `#FF00FF` |
| purple | `#800080` |
| violet | `#8F00FF` |
| indigo | `#4B0082` |

A palette is written in order.

## Inputs and edge cases

- **Inputs:** the analysed audio of the surface's source; the beat signal for `beat` layers. With the zone's album colors on, every palette is replaced as the [pipeline](../../architecture/pipeline.md#effects) says.
- **Silence:** a layer whose band is below its threshold has target 0 and fades by its release. A `floor` above 0 keeps the mode's idle glow. A `hits` layer draws nothing new. A `beat` layer fires nothing without a locked beat.
- **Short strips:** regions follow `snap: nearest`, so every layer covers at least one cell at any length from 1.
- **Frame rate:** motion is by elapsed time (`speed` is cells per second), not by frame.

## How these were measured

The scenes were run through the engine's public executor (`config.apply` parameters and analysed packets) on synthetic signals: steady tones, level staircases, pink-noise bursts, a sine sweep, kicks and a synthetic song. Frames were recorded as `rgbf32`. The values were then found by building candidate stacks and comparing their frames with the recorded ones, without reading any scene definition, the mode code or `web/`. Each specification states how closely its values reproduce the recording, as the mean absolute difference per channel on the 0–255 scale over those signals.

Where that left a scene unsettled, its frames under silence, single tones, level steps and soft-edged tone bursts were solved against the moving modes' specified formulas, and a candidate stack was kept only when it gave the same frames. Random spots were matched by running the candidate with the same seed as the recording.

The non-moving modes (`fill`, `pulse`, `spectrum`) are the engine's own and are not rewritten. The moving modes (`scroll`, `drops`, `scan`, `wipe`, `flow`, `fire`) have their own specifications, written separately: [what they share](modes-common.md). A scene's values were found with the modes as they behave today, so a mode specification that changes that behaviour changes what the scene looks like.

## Golden tests

A golden test for a rewritten scene renders its stack on 30, 61 and 144 cells with the signals and settings of the built-in golden cases. The maintainer approves the regenerated goldens ([ADR-0038](../../decisions/ADR-0038-content-library.md) D23).

LedFx documents few of these effects ([effects index](https://docs.ledfx.app/en/latest/effects/index_effects.html)) and gives no frequency ranges. Each specification says what its documentation contributed.
