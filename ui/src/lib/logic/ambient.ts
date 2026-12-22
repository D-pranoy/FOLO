// The ambient light's "switch after" slider: a few useful steps, in seconds.
export const IDLE_STEPS: readonly number[] = [1, 2, 3, 5, 8, 10, 15, 20, 30, 45, 60, 90, 120, 180, 300, 600];

/** The slider position nearest to `seconds` (the earlier one on a tie). */
export function idleStep(seconds: number): number {
  return IDLE_STEPS.reduce(
    (best, s, i) => (Math.abs(s - seconds) < Math.abs((IDLE_STEPS[best] as number) - seconds) ? i : best),
    0,
  );
}

export const formatSeconds = (s: number): string => (s < 60 ? `${s} s` : `${+(s / 60).toFixed(1)} min`);
