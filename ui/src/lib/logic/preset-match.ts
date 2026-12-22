// Which presets the segments match, for the pressed and active markings.
import type { EffectParams, Segment } from "./segment";

export const RANGE_KEYS = ["freq_lo", "freq_hi", "threshold", "ceiling", "trigger", "beats"] as const;
export const RESPONSE_KEYS = ["mode", "direction", "attack", "release", "gain", "curve", "floor", "peak"] as const;
export const EFFECT_KEYS = [
  "start",
  "end",
  "freq_lo",
  "freq_hi",
  "trigger",
  "beats",
  "threshold",
  "ceiling",
  "mode",
  "direction",
  "attack",
  "release",
  "speed",
  "width",
] as const;

export interface ReactivePreset {
  range: Pick<EffectParams, (typeof RANGE_KEYS)[number]>;
  response: Pick<EffectParams, (typeof RESPONSE_KEYS)[number]>;
}

export const sameValue = (a: unknown, b: unknown): boolean =>
  typeof a === "number" ? Math.abs(a - (b as number)) < 0.01 : a === b;

/** Whether `seg` reacts like the preset; with `keepRange`, its range doesn't count. */
export function matchesReactivePreset(seg: Segment, preset: ReactivePreset, keepRange: boolean): boolean {
  return (
    RESPONSE_KEYS.every((k) => sameValue(seg[k], preset.response[k])) &&
    (keepRange || RANGE_KEYS.every((k) => sameValue(seg[k], preset.range[k])))
  );
}

/** Whether the segments are what the preset builds, in the same order. */
export function matchesPreset(segments: readonly Segment[], built: readonly Segment[]): boolean {
  return (
    built.length === segments.length &&
    built.every((b, i) => EFFECT_KEYS.every((k) => sameValue(segments[i]?.[k], b[k])))
  );
}
