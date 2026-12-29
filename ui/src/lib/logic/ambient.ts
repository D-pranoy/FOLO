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

export type Reactive = "on" | "auto" | "off";

export interface Showing {
  state: "reactive" | "fading" | "ambient";
  text: string;
}

/**
 * What the zone's lights show right now, from the engine's fade. `live` is
 * missing while the stream is down.
 */
export function showing(
  live: { ambient: number; quiet_s: number } | undefined,
  reactive: Reactive,
  idleAfter: number,
  paused = false,
): Showing {
  if (!live) return { state: "reactive", text: "No live status for this zone" };
  const quiet = Math.floor(live.quiet_s);
  if (live.ambient >= 0.99) {
    let text = `Showing the ambient light, quiet for ${formatSeconds(quiet)}`;
    if (reactive === "off") text = "Showing the ambient light";
    else if (paused && live.quiet_s < idleAfter) text = "Showing the ambient light, the music is paused";
    return { state: "ambient", text };
  }
  if (live.ambient > 0.01) return { state: "fading", text: "Fading…" };
  if (reactive === "auto" && live.quiet_s >= 1) {
    const left = formatSeconds(Math.max(0, Math.ceil(idleAfter - live.quiet_s)));
    return { state: "reactive", text: `Quiet for ${formatSeconds(quiet)}, ambient light in ${left}` };
  }
  return { state: "reactive", text: "Following the audio" };
}
