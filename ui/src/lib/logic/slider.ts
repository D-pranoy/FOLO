// Where a slider's thumb is for a value, and back: straight, logarithmic or
// raised to a power, for ranges whose small values need room.

export interface Scale {
  min: number;
  max: number;
  step: number;
  /** What the slider shows is the value times this, when it is straight. */
  scale: number;
  log: boolean;
  power: number;
}

/** The positions of a curved slider. */
export const STEPS = 1000;

export const within = (s: Scale, v: number): number => Math.min(s.max, Math.max(s.min, v));
export const isCurved = (s: Scale): boolean => s.log || s.power > 0;

export function position(s: Scale, v: number): number {
  if (s.log) return (Math.log(v / s.min) / Math.log(s.max / s.min)) * STEPS;
  if (s.power) return Math.pow((within(s, v) - s.min) / (s.max - s.min), 1 / s.power) * STEPS;
  return v * s.scale;
}

export function valueAt(s: Scale, position: number): number {
  if (s.log) return within(s, Number((s.min * Math.pow(s.max / s.min, position / STEPS)).toPrecision(3)));
  if (s.power) {
    const share = Math.pow(Math.max(0, position) / STEPS, s.power);
    return within(s, Math.round((s.min + (s.max - s.min) * share) / s.step) * s.step);
  }
  return within(s, position / s.scale);
}

/** One arrow key on a curved slider: a position, or a step where that is too little to change the value. */
export function nudged(s: Scale, v: number, by: 1 | -1): number {
  const next = valueAt(s, position(s, v) + by);
  return next === v ? within(s, v + by * s.step) : next;
}
