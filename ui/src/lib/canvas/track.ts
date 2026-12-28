// The LED strip and the lane track: LED geometry, hit testing, drags and
// drawing (docs/specs/ui-parity-checklist.md §5).

import { computeLanes, pinLanes, type Lanes } from "../logic/lanes";
import { clamp, type Segment } from "../logic/segment";
import type { Arrow } from "./keys";
import { MUTED, roundRect } from "./paint";

export const PAD = 10;
export const LANE_H = 28;
export const LANE_GAP = 6;

/** The part of the strip shown: from this LED on, `zoom` times wider than the whole. */
export interface Span {
  zoom: number;
  from: number;
}

export const WHOLE: Span = { zoom: 1, from: 0 };

export interface LedGeometry {
  n: number;
  cw: number;
  x(led: number): number;
  /** The LED under `x`. */
  index(x: number): number;
  /** The nearest LED boundary, 0 to n. */
  edge(x: number): number;
  /** The place at `x` in LEDs, between two of them too. */
  at(x: number): number;
}

export function ledGeometry(width: number, count: number, { zoom, from }: Span = WHOLE): LedGeometry {
  const n = Math.max(1, count);
  const cw = ((width - PAD * 2) / n) * zoom;
  const at = (x: number): number => (x - PAD) / cw + from;
  return {
    n,
    cw,
    x: (i) => PAD + (i - from) * cw,
    index: (x) => clamp(Math.floor(at(x)), 0, n - 1),
    edge: (x) => clamp(Math.round(at(x)), 0, n),
    at,
  };
}

export const laneY = (lane: number): number => 4 + lane * (LANE_H + LANE_GAP);

/** The row under `y`, up to the empty one below the others. */
export const laneAt = (y: number, count: number): number =>
  clamp(Math.floor((y - 4 + LANE_GAP / 2) / (LANE_H + LANE_GAP)), 0, count);

/** The track's height for this many rows, with the empty one. */
export const trackHeight = (count: number): number => laneY(count + 1) + 2;

/** A segment's row; one without sits on the empty row, in drawing and hit testing alike. */
export const rowOf = (lanes: Lanes, id: string): number => lanes.lanes[id] ?? lanes.count;

export type Part = "start" | "end" | "move";

/** How far inside a segment's end a press resizes it. */
const EDGE = 7;

export function hitTrack(
  g: LedGeometry,
  lanes: Lanes,
  segments: readonly Segment[],
  selected: string | null,
  x: number,
  y: number,
  touch = false,
): { segment: Segment; part: Part } | null {
  const first = segments.find((s) => s.id === selected);
  const order = first ? [first, ...segments.filter((s) => s !== first)] : segments;
  const edge = touch ? 16 : EDGE;
  const reach = touch ? 12 : 5;
  for (const segment of order) {
    const top = laneY(rowOf(lanes, segment.id));
    if (y < top || y > top + LANE_H) continue;
    const x0 = g.x(segment.start);
    const x1 = g.x(segment.end + 1);
    if (x < x0 - reach || x > x1 + reach) continue;
    const mid = (x0 + x1) / 2;
    // A short segment keeps a middle third to move it by
    const grab = Math.min(edge, Math.max(EDGE, (x1 - x0) / 3));
    if (x <= mid && x - x0 <= grab) return { segment, part: "start" };
    if (x > mid && x1 - x <= grab) return { segment, part: "end" };
    return { segment, part: "move" };
  }
  return null;
}

export interface TrackDrag {
  part: Part;
  original: Segment;
  /** The rows when the drag started. */
  base: Lanes;
  x: number;
}

export interface Dragged {
  segment: Segment;
  row: number;
  /** The rows to show while dragging: the others stay where they were. */
  lanes: Lanes;
}

/** The segment with one end at `led`, or all of it starting there with its length kept. */
function placeTrack(n: number, o: Segment, part: Part, led: number): Segment {
  if (part === "start") return { ...o, start: clamp(led, 0, o.end) };
  if (part === "end") return { ...o, end: clamp(led, o.start, n - 1) };
  const length = o.end - o.start;
  const start = clamp(led, 0, Math.max(0, n - 1 - length));
  return { ...o, start, end: start + length };
}

/** The parts in the order the keys go through them. */
export const PARTS: readonly Part[] = ["move", "start", "end"];

/** One press of an arrow key, along the strip; an end rises with right and up alike. */
export function nudgeTrack(n: number, o: Segment, part: Part, arrow: Arrow): Segment {
  const by = (part === "move" ? arrow.x : arrow.x || arrow.y) * (arrow.coarse ? 10 : 1);
  return placeTrack(n, o, part, (part === "end" ? o.end : o.start) + by);
}

/**
 * The segments with one of them on the next row up (-1) or down (1) where it
 * fits, or `null` when there is none. A drop with the pointer onto that row
 * gives the same.
 */
export function shiftRow(segments: readonly Segment[], id: string, by: -1 | 1): Segment[] | null {
  const moved = segments.find((s) => s.id === id);
  if (!moved) return null;
  const base = computeLanes(segments);
  const from = rowOf(base, id);
  for (let row = from + by; row >= 0 && row <= base.count; row += by) {
    const next = settle(segments, base, moved, row);
    // Where it doesn't fit, everything settles back as it was
    if (next.some((s) => s.lane !== rowOf(base, s.id))) return next;
  }
  return null;
}

/** What a part is at, for the readout and screen readers. */
export function describeTrack(seg: Segment, part: Part, row: number): string {
  if (part === "start") return `${seg.name} first LED: ${seg.start}`;
  if (part === "end") return `${seg.name} last LED: ${seg.end}`;
  return `${seg.name}: LED ${seg.start} to ${seg.end}, row ${row + 1}`;
}

export function dragTrack(g: LedGeometry, drag: TrackDrag, x: number, y: number): Dragged {
  const o = drag.original;
  let segment: Segment;
  let row = rowOf(drag.base, o.id);
  let lanes = drag.base;
  if (drag.part === "start") {
    segment = placeTrack(g.n, o, "start", g.edge(x));
  } else if (drag.part === "end") {
    segment = placeTrack(g.n, o, "end", g.edge(x) - 1);
  } else {
    segment = placeTrack(g.n, o, "move", o.start + Math.round((x - drag.x) / g.cw));
    row = laneAt(y, drag.base.count);
    lanes = { lanes: { ...drag.base.lanes, [o.id]: row }, count: Math.max(drag.base.count, row + 1) };
  }
  return { segment, row, lanes };
}

/** The segments with every row pinned after a drag: `moved` goes to `row`, or the first free one below. */
export function settle(segments: readonly Segment[], base: Lanes, moved: Segment | null, row = 0): Segment[] {
  const next = segments.map((s) => ({ ...(moved && s.id === moved.id ? moved : s) }));
  pinLanes(next, base, moved?.id ?? null, row);
  return next;
}

export { computeLanes, type Lanes };

export interface TrackModel {
  segments: readonly Segment[];
  selected: string | null;
  lanes: Lanes;
  dragging: boolean;
  creating: { a: number; b: number; row: number } | null;
  /** Bigger handles, for fingers. */
  touch?: boolean;
  /** The part of the selected segment that the keys move, while they can. */
  grip?: Part | null;
}

const dimmed = (seg: Segment, solo: boolean): boolean => !seg.enabled || (solo && !seg.solo);
const anySolo = (segments: readonly Segment[]): boolean => segments.some((s) => s.solo && s.enabled);

/** Everything but the live level bars: cached, and redrawn when this changes. */
export const trackKey = (g: LedGeometry, model: TrackModel): string =>
  JSON.stringify([
    g.n,
    g.cw,
    g.x(0),
    model.touch,
    model.lanes,
    model.selected,
    model.dragging,
    model.creating,
    model.grip,
    model.segments.map((s) => [s.id, s.start, s.end, s.name, s.palette, s.enabled, s.solo]),
  ]);

export function drawTrackLayer(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  g: LedGeometry,
  model: TrackModel,
): void {
  const solo = anySolo(model.segments);
  ctx.textAlign = "center";
  const step = g.cw * 10 >= 36 ? 10 : g.cw * 25 >= 36 ? 25 : 50;
  for (let i = 0; i <= g.n; i += step) {
    const x = Math.round(g.x(i)) + 0.5;
    ctx.strokeStyle = "rgba(255,255,255,0.05)";
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x, height);
    ctx.stroke();
  }

  const emptyY = laneY(model.lanes.count);
  ctx.setLineDash([4, 4]);
  ctx.strokeStyle = "rgba(255,255,255,0.1)";
  roundRect(ctx, PAD + 0.5, emptyY + 0.5, width - PAD * 2 - 1, LANE_H - 1, 7);
  ctx.stroke();
  ctx.setLineDash([]);
  if (!model.dragging) {
    ctx.fillStyle = MUTED;
    ctx.textBaseline = "middle";
    ctx.font = "12px system-ui, sans-serif";
    const hint = model.touch
      ? "Hold, then drag, to add a segment"
      : "Drag here to add a segment, or drop one here for a new row";
    ctx.fillText(hint, width / 2, emptyY + LANE_H / 2);
  }

  for (const seg of model.segments) {
    const y = laneY(rowOf(model.lanes, seg.id));
    const x0 = g.x(seg.start);
    const x1 = g.x(Math.min(seg.end, g.n - 1) + 1);
    const w = Math.max(2, x1 - x0);
    const selected = seg.id === model.selected;

    ctx.globalAlpha = dimmed(seg, solo) ? 0.35 : 1;
    const gradient = ctx.createLinearGradient(x0, 0, x0 + w, 0);
    seg.palette.forEach((c, i) => gradient.addColorStop(seg.palette.length > 1 ? i / (seg.palette.length - 1) : 0, c));
    ctx.fillStyle = gradient;
    roundRect(ctx, x0 + 1, y, w - 2, LANE_H, 7);
    ctx.fill();
    ctx.fillStyle = "rgba(8,8,13,0.35)";
    ctx.fill();
    ctx.lineWidth = selected ? 2 : 1;
    ctx.strokeStyle = selected ? "#ffffff" : "rgba(255,255,255,0.16)";
    roundRect(ctx, x0 + 1, y, w - 2, LANE_H, 7);
    ctx.stroke();

    // A name stays in sight when its segment starts outside a zoomed track
    const left = Math.max(x0, 0);
    if (x1 - left > 36) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(left + 6, y, x1 - left - 12, LANE_H);
      ctx.clip();
      ctx.textAlign = "left";
      ctx.textBaseline = "middle";
      ctx.shadowColor = "rgba(0,0,0,0.9)";
      ctx.shadowBlur = 3;
      ctx.fillStyle = "#fff";
      ctx.font = "600 12px system-ui, sans-serif";
      ctx.fillText(seg.name, left + 8, y + LANE_H / 2 - 1);
      const named = ctx.measureText(seg.name).width;
      ctx.font = "11px ui-monospace, Consolas, monospace";
      ctx.fillStyle = "rgba(255,255,255,0.75)";
      ctx.fillText(`${seg.start}–${seg.end}`, left + 16 + named, y + LANE_H / 2 - 1);
      ctx.restore();
    }

    if (selected) {
      ctx.fillStyle = "#fff";
      for (const part of ["start", "end"] as const) {
        const held = model.grip === part;
        const [thick, inset] = model.touch ? (held ? [9, 4] : [6, 6]) : held ? [6, 4] : [3, 8];
        const x = part === "start" ? x0 + 2.5 + thick / 2 : x1 - 2.5 - thick / 2;
        roundRect(ctx, x - thick / 2, y + inset, thick, LANE_H - inset * 2, thick / 2);
        ctx.fill();
      }
    }
    ctx.globalAlpha = 1;
  }

  const c = model.creating;
  if (c) {
    const x0 = g.x(Math.min(c.a, c.b));
    const x1 = g.x(Math.max(c.a, c.b) + 1);
    ctx.setLineDash([5, 4]);
    ctx.strokeStyle = "rgba(255,255,255,0.8)";
    ctx.fillStyle = "rgba(255,255,255,0.08)";
    roundRect(ctx, x0 + 1, laneY(c.row), x1 - x0 - 2, LANE_H, 7);
    ctx.fill();
    ctx.stroke();
    ctx.setLineDash([]);
  }
}

/** The live level bar under each segment. */
export function drawLevelBars(
  ctx: CanvasRenderingContext2D,
  g: LedGeometry,
  model: TrackModel,
  levels: Readonly<Record<string, readonly number[]>>,
): void {
  const solo = anySolo(model.segments);
  ctx.fillStyle = "rgba(255,255,255,0.85)";
  for (const seg of model.segments) {
    const value = levels[seg.id]?.[1];
    if (value === undefined) continue;
    const x0 = g.x(seg.start);
    const w = Math.max(2, g.x(Math.min(seg.end, g.n - 1) + 1) - x0);
    ctx.globalAlpha = dimmed(seg, solo) ? 0.35 : 1;
    ctx.fillRect(x0 + 6, laneY(rowOf(model.lanes, seg.id)) + LANE_H - 5, Math.max(0, w - 12) * value, 2.5);
  }
  ctx.globalAlpha = 1;
}

/** The unlit LED shapes of the strip: a static layer. */
export function drawLedShapes(ctx: CanvasRenderingContext2D, g: LedGeometry, height: number): void {
  const gap = g.cw > 6 ? 1.5 : g.cw > 3 ? 0.75 : 0;
  ctx.fillStyle = "#17171f";
  for (let i = 0; i < g.n; i++) {
    roundRect(ctx, g.x(i) + gap / 2, 8, Math.max(0.5, g.cw - gap), height - 16, Math.min(3, g.cw / 3));
    ctx.fill();
  }
}

/** The segments covering an LED, in list order. */
export const covering = (segments: readonly Segment[], led: number): Segment[] =>
  segments.filter((s) => s.start <= led && s.end >= led);

/** A click on an LED cycles the selection through the segments under it. */
export function nextAt(segments: readonly Segment[], led: number, selected: string | null): string | null {
  const under = covering(segments, led);
  if (!under.length) return null;
  const at = under.findIndex((s) => s.id === selected);
  return under[(at + 1) % under.length]?.id ?? null;
}
