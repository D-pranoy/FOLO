// Rows of the LED track. A segment keeps the row it was dragged to (lane), the
// others take the first row where they fit. A segment that would overlap another
// in its row moves down (`last` is the one to move, e.g. the one just dragged),
// and empty rows close up.
import type { Segment } from "./segment";

export type LaneSegment = Pick<Segment, "id" | "start" | "end" | "lane">;

export interface Lanes {
  lanes: Record<string, number>;
  count: number;
}

export function computeLanes(segments: readonly LaneSegment[], last: string | null = null): Lanes {
  const sorted = [...segments].sort((a, b) => a.start - b.start || a.end - b.end);
  const rows: LaneSegment[][] = [];
  const lanes: Record<string, number> = {};
  const place = (s: LaneSegment, from: number): void => {
    let row = from;
    while ((rows[row] ?? []).some((o) => s.start <= o.end && s.end >= o.start)) row++;
    (rows[row] ??= []).push(s);
    lanes[s.id] = row;
  };
  const pinned = (s: LaneSegment): boolean => s.lane >= 0;
  for (const s of sorted) if (pinned(s) && s.id !== last) place(s, s.lane);
  for (const s of sorted) if (pinned(s) && s.id === last) place(s, s.lane);
  for (const s of sorted) if (!pinned(s)) place(s, 0);
  // rows is sparse: forEach skips the rows nothing was placed on
  const compact = new Map<number, number>();
  rows.forEach((_, row) => compact.set(row, compact.size));
  for (const [id, row] of Object.entries(lanes)) lanes[id] = compact.get(row) ?? 0;
  return { lanes, count: compact.size };
}

/** Pins every segment to the row it shows on. Changes the segments. */
export function settleLanes(segments: readonly LaneSegment[], last: string | null = null): void {
  const { lanes } = computeLanes(segments, last);
  for (const s of segments) s.lane = lanes[s.id] ?? 0;
}

/**
 * After a drag: the others keep the rows they had when it started (`base`), the
 * dragged segment goes to `row` (or the first free row below it). Changes the
 * segments.
 */
export function pinLanes(segments: readonly LaneSegment[], base: Lanes, id: string | null = null, row = 0): void {
  for (const s of segments) {
    const lane = base.lanes[s.id];
    if (lane !== undefined) s.lane = lane;
  }
  const seg = segments.find((s) => s.id === id);
  if (seg) seg.lane = row;
  settleLanes(segments, id);
}
