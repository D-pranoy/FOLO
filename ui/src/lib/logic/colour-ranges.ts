// Segments are grouped by the middle (geometric mean) of their frequency range.
import type { Segment } from "./segment";

export const COLOUR_RANGES: readonly (readonly [string, number, number])[] = [
  ["All segments", 0, Infinity],
  ["Sub & bass", 0, 250],
  ["Low mids", 250, 500],
  ["Mids", 500, 2000],
  ["High mids", 2000, 6000],
  ["Highs", 6000, Infinity],
];

export function segmentsIn<T extends Pick<Segment, "freq_lo" | "freq_hi">>(
  segments: readonly T[],
  lo: number,
  hi: number,
): T[] {
  return segments.filter((s) => {
    const center = Math.sqrt(s.freq_lo * s.freq_hi);
    return center >= lo && center < hi;
  });
}
