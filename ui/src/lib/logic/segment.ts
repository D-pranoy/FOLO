// The studio's segment, as the pure logic sees it: the audio-visualizer
// parameters plus where the segment is and how it is shown. These are the field
// names of web/studio.js, so the logic ports unchanged; the panels map layers to
// this shape.
import type { components } from "../api/schema";

export type EffectParams = components["schemas"]["show"]["$defs"]["AudioVisualizerParams"];

export interface Segment extends EffectParams {
  id: string;
  name: string;
  enabled: boolean;
  solo: boolean;
  /** First and last LED, inclusive. */
  start: number;
  end: number;
  /** Row on the LED track; -1 places it automatically. */
  lane: number;
}

export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));
export const roundHz = (f: number): number => Number(f.toPrecision(3));
export const roundDb = (d: number): number => Math.round(d * 2) / 2;

// Speed, size and beats of a new segment (the server's defaults)
export const MOTION_DEFAULTS = { speed: 120, width: 20, beats: 1 } as const;
