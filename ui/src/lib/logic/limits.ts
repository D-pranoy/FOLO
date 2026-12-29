import { clamp, roundDb, type Segment } from "./segment";

export const HZ_MIN = 10;
export const HZ_MAX = 24000;
/** How far apart the editor keeps a band's ends; the node asks for 1.01. */
export const BAND_RATIO = 1.02;
// Level and beat thresholds are dB levels; hits thresholds are dB above the
// band's recent average (same limits as the server)
export const HITS_MAX_DB = 40;

export type Trigger = Segment["trigger"];

export function dbLimits(seg: Pick<Segment, "trigger">): { threshold: [number, number]; ceiling: [number, number] } {
  return seg.trigger === "hits"
    ? { threshold: [0, HITS_MAX_DB - 1], ceiling: [1, HITS_MAX_DB] }
    : { threshold: [-120, -1], ceiling: [-119, 0] };
}

/** Keeps `seg` valid after `key` changed, pushing the related value. Changes `seg`. */
export function enforce(seg: Segment, key: keyof Segment | null, ledCount: number): void {
  seg.start = clamp(Math.round(seg.start), 0, ledCount - 1);
  seg.end = clamp(Math.round(seg.end), 0, ledCount - 1);
  if (seg.start > seg.end) {
    if (key === "start") seg.end = seg.start;
    else seg.start = seg.end;
  }
  seg.freq_lo = clamp(seg.freq_lo, HZ_MIN, HZ_MAX / BAND_RATIO);
  seg.freq_hi = clamp(seg.freq_hi, HZ_MIN * BAND_RATIO, HZ_MAX);
  if (seg.freq_hi < seg.freq_lo * BAND_RATIO) {
    if (key === "freq_hi") seg.freq_lo = seg.freq_hi / BAND_RATIO;
    else seg.freq_hi = seg.freq_lo * BAND_RATIO;
  }
  const limits = dbLimits(seg);
  seg.threshold = clamp(seg.threshold, ...limits.threshold);
  seg.ceiling = clamp(seg.ceiling, ...limits.ceiling);
  if (seg.ceiling < seg.threshold + 1) {
    if (key === "ceiling") seg.threshold = seg.ceiling - 1;
    else seg.ceiling = seg.threshold + 1;
  }
}

/**
 * Switches the trigger, keeping the box where it is between hits (dB above
 * `recentAverage`) and level or beat (dB levels). Changes `seg`.
 */
export function switchTrigger(seg: Segment, trigger: Trigger, recentAverage: number, ledCount: number): void {
  if (trigger === "hits" && seg.trigger !== "hits") {
    seg.threshold = 4;
    seg.ceiling = 12;
  } else if (trigger !== "hits" && seg.trigger === "hits") {
    seg.threshold = roundDb(clamp(recentAverage + seg.threshold, -120, -1));
    seg.ceiling = roundDb(recentAverage + seg.ceiling);
  }
  seg.trigger = trigger;
  enforce(seg, null, ledCount);
}
