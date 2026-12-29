// The buttons beside a slider: how far one press moves it.

export interface Scale {
  min: number;
  max: number;
  step: number;
  /** A curved slider: its place on the track, 0 to 1, and the value there. */
  curve?: { place: (value: number) => number; at: (place: number) => number };
}

/** A curved slider moves by this share of its track, so that both ends are reachable. */
const SHARE = 0.01;

/** The value one press up (1) or down (-1) from `value`. */
export function stepped(value: number, direction: 1 | -1, { min, max, step, curve }: Scale): number {
  const within = (v: number): number => Math.min(max, Math.max(min, v));
  if (!curve) {
    // On the slider's own steps, whatever was typed before
    const steps = (value - min) / step;
    const near = Math.round(steps);
    const on = Math.abs(steps - near) < 1e-6;
    const next = on ? near + direction : direction > 0 ? Math.ceil(steps) : Math.floor(steps);
    return within(Number((min + next * step).toFixed(6)));
  }
  const moved = within(curve.at(Math.min(1, Math.max(0, curve.place(value) + direction * SHARE))));
  // Where the curve is flat, one step at least
  const least = within(value + direction * step);
  return direction > 0 ? Math.max(moved, least) : Math.min(moved, least);
}
