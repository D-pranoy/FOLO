// The spectrum analyzer: its axes, the segment boxes, hit testing and drags
// (docs/specs/ui-parity-checklist.md §4). Pure but for the drawing.

import { dbLimits, HZ_MAX, HZ_MIN } from "../logic/limits";
import { clamp, roundDb, roundHz, type Segment } from "../logic/segment";
import { spoken, type Arrow } from "./keys";
import { accentOf, exactHz, MUTED, rgba } from "./paint";

export const DB_MIN = -100;
export const DB_MAX = 0;
export const DISPLAY = { minHz: 20, maxHz: 20000, bands: 192 } as const;
const PAD = { left: 34, right: 10, top: 8, bottom: 22 };
const CEILING_GAP_DB = 1;
/** The narrowest drag that creates a segment, in pixels. */
export const MIN_CREATE_PX = 8;

export interface Geometry {
  x0: number;
  y0: number;
  w: number;
  h: number;
}

export const geometry = (width: number, height: number): Geometry => ({
  x0: PAD.left,
  y0: PAD.top,
  w: Math.max(1, width - PAD.left - PAD.right),
  h: Math.max(1, height - PAD.top - PAD.bottom),
});

const SPAN = Math.log(DISPLAY.maxHz / DISPLAY.minHz);
export const fx = (g: Geometry, f: number): number => g.x0 + (Math.log(f / DISPLAY.minHz) / SPAN) * g.w;
export const xf = (g: Geometry, x: number): number =>
  DISPLAY.minHz * Math.pow(DISPLAY.maxHz / DISPLAY.minHz, (x - g.x0) / g.w);
export const dy = (g: Geometry, d: number): number => g.y0 + ((DB_MAX - d) / (DB_MAX - DB_MIN)) * g.h;
export const yd = (g: Geometry, y: number): number => DB_MAX - ((y - g.y0) / g.h) * (DB_MAX - DB_MIN);

/** The middle frequency of each of the spectrum signal's bands. */
export const bandCentres = (count: number): number[] =>
  Array.from({ length: count }, (_, i) => DISPLAY.minHz * Math.pow(DISPLAY.maxHz / DISPLAY.minHz, (i + 0.5) / count));

/** Rises at once, falls 0.35 of the way per message; the peak line decays 0.6 dB per message. */
export function createSmoother() {
  let smooth: Float32Array | null = null;
  let peaks: Float32Array | null = null;
  return {
    push(values: ArrayLike<number>): void {
      if (!smooth || !peaks || smooth.length !== values.length) {
        smooth = Float32Array.from(values);
        peaks = Float32Array.from(values);
        return;
      }
      for (let i = 0; i < values.length; i++) {
        const v = values[i] ?? DB_MIN;
        const s = smooth[i] ?? DB_MIN;
        smooth[i] = v > s ? v : s + (v - s) * 0.35;
        peaks[i] = Math.max(v, (peaks[i] ?? DB_MIN) - 0.6);
      }
    },
    clear(): void {
      smooth = peaks = null;
    },
    value: (): { smooth: Float32Array; peaks: Float32Array } | null => (smooth && peaks ? { smooth, peaks } : null),
  };
}

/** Segment id: band level dB, value 0-1, recent average dB. */
export type Levels = Readonly<Record<string, readonly number[]>>;

export const recentAverage = (levels: Levels, id: string): number => levels[id]?.[2] ?? -60;

/** Where a segment's threshold and ceiling are measured from: a hits box rides on the band's average. */
export const dbBase = (seg: Segment, levels: Levels): number =>
  seg.trigger === "hits" ? recentAverage(levels, seg.id) : 0;

export interface Box {
  x0: number;
  x1: number;
  yT: number;
  yB: number;
}

export const boxOf = (g: Geometry, seg: Segment, base: number): Box => ({
  x0: fx(g, seg.freq_lo),
  x1: fx(g, seg.freq_hi),
  yT: dy(g, base + seg.ceiling),
  yB: dy(g, base + seg.threshold),
});

export type Part = "threshold" | "ceiling" | "freq_lo" | "freq_hi" | "move";

export const PART_LABELS: Record<Part, string> = {
  freq_lo: "low edge",
  freq_hi: "high edge",
  threshold: "threshold",
  ceiling: "full brightness",
  move: "move",
};

export const CURSORS: Record<Part, string> = {
  freq_lo: "ew-resize",
  freq_hi: "ew-resize",
  threshold: "ns-resize",
  ceiling: "ns-resize",
  move: "grab",
};

/** Selected first, then the newest: the reverse of the drawing order. */
export function hitOrder<T extends { id: string }>(segments: readonly T[], selected: string | null): T[] {
  const others = segments.filter((s) => s.id !== selected).reverse();
  const first = segments.find((s) => s.id === selected);
  return first ? [first, ...others] : others;
}

export function hitAnalyzer(
  g: Geometry,
  segments: readonly Segment[],
  selected: string | null,
  levels: Levels,
  x: number,
  y: number,
  reach: number,
): { segment: Segment; part: Part } | null {
  for (const segment of hitOrder(segments, selected)) {
    const { x0, x1, yT, yB } = boxOf(g, segment, dbBase(segment, levels));
    if (x < x0 - reach || x > x1 + reach || y < yT - reach || y > yB + reach) continue;
    const between = x > x0 && x < x1;
    if (Math.abs(y - yB) <= reach && between) return { segment, part: "threshold" };
    if (Math.abs(y - yT) <= reach && between) return { segment, part: "ceiling" };
    if (Math.abs(x - x0) <= reach) return { segment, part: "freq_lo" };
    if (Math.abs(x - x1) <= reach) return { segment, part: "freq_hi" };
    if (between && y > yT && y < yB) return { segment, part: "move" };
  }
  return null;
}

/** A drag of one part of a box; the base is the one at pointer-down. */
export interface Drag {
  part: Part;
  original: Segment;
  base: number;
  x: number;
  y: number;
}

/** The segment with one edge or line of its box at `hz` or `db`, clamped and rounded. */
function placePart(o: Segment, part: Exclude<Part, "move">, hz: number, db: number): Segment {
  const limits = dbLimits(o);
  switch (part) {
    case "freq_lo":
      return { ...o, freq_lo: roundHz(clamp(hz, HZ_MIN, o.freq_hi / 1.02)) };
    case "freq_hi":
      return { ...o, freq_hi: roundHz(clamp(hz, o.freq_lo * 1.02, HZ_MAX)) };
    case "threshold":
      return { ...o, threshold: roundDb(clamp(db, limits.threshold[0], o.ceiling - CEILING_GAP_DB)) };
    case "ceiling":
      return { ...o, ceiling: roundDb(clamp(db, o.threshold + CEILING_GAP_DB, limits.ceiling[1])) };
  }
}

/** The segment with its whole box moved: both frequencies by a factor, both levels by `db`. */
function moveBox(o: Segment, by: number, db: number): Segment {
  const limits = dbLimits(o);
  const factor = clamp(by, HZ_MIN / o.freq_lo, HZ_MAX / o.freq_hi);
  const shift = roundDb(clamp(db, limits.threshold[0] - o.threshold, limits.ceiling[1] - o.ceiling));
  return {
    ...o,
    freq_lo: roundHz(o.freq_lo * factor),
    freq_hi: roundHz(o.freq_hi * factor),
    threshold: o.threshold + shift,
    ceiling: o.ceiling + shift,
  };
}

/** The segment as the drag leaves it with the pointer at `x`, `y`. */
export function dragSegment(g: Geometry, drag: Drag, x: number, y: number): Segment {
  if (drag.part !== "move") return placePart(drag.original, drag.part, xf(g, x), yd(g, y) - drag.base);
  const factor = Math.pow(DISPLAY.maxHz / DISPLAY.minHz, (x - drag.x) / g.w);
  return moveBox(drag.original, factor, yd(g, y) - yd(g, drag.y));
}

/** The parts in the order the keys go through them. */
export const PARTS: readonly Part[] = ["move", "freq_lo", "freq_hi", "threshold", "ceiling"];

/** One press of an arrow key: an edge or a line rises with right and up alike. */
export function nudgeSegment(o: Segment, part: Part, arrow: Arrow): Segment {
  const hz = (by: number): number => Math.pow(2, by * (arrow.coarse ? 1 / 3 : 1 / 24));
  const db = (by: number): number => by * (arrow.coarse ? 5 : 0.5);
  if (part === "move") return moveBox(o, hz(arrow.x), db(arrow.y));
  const by = arrow.x || arrow.y;
  if (part === "freq_lo" || part === "freq_hi") return placePart(o, part, o[part] * hz(by), 0);
  return placePart(o, part, 0, o[part] + db(by));
}

/** What a part is at, for the readout and screen readers. */
export function describePart(seg: Segment, part: Part): string {
  const above = seg.trigger === "hits" ? " above average" : "";
  switch (part) {
    case "freq_lo":
    case "freq_hi":
      return `${seg.name} ${PART_LABELS[part]}: ${exactHz(seg[part])}`;
    case "threshold":
    case "ceiling":
      return `${seg.name} ${PART_LABELS[part]}: ${spoken(seg[part])} dB${above}`;
    case "move":
      return (
        `${seg.name}: ${exactHz(seg.freq_lo)} to ${exactHz(seg.freq_hi)}, ` +
        `${spoken(seg.threshold)} to ${spoken(seg.ceiling)} dB${above}`
      );
  }
}

export type NewBox = Pick<Segment, "freq_lo" | "freq_hi" | "threshold" | "ceiling">;

/** The segment a drag over empty space asks for, or `null` when it was too narrow. */
export function boxFromDrag(g: Geometry, sx: number, sy: number, x: number, y: number): NewBox | null {
  if (Math.abs(x - sx) < MIN_CREATE_PX) return null;
  let threshold = yd(g, Math.max(sy, y));
  let ceiling = yd(g, Math.min(sy, y));
  if (ceiling - threshold < 6) {
    threshold = -60;
    ceiling = -25;
  }
  return {
    freq_lo: roundHz(xf(g, Math.min(sx, x))),
    freq_hi: roundHz(xf(g, Math.max(sx, x))),
    threshold: roundDb(threshold),
    ceiling: roundDb(ceiling),
  };
}

export function drawGrid(ctx: CanvasRenderingContext2D, g: Geometry): void {
  ctx.font = "11px ui-monospace, Consolas, monospace";
  ctx.lineWidth = 1;
  ctx.textBaseline = "middle";
  ctx.textAlign = "right";
  for (let d = DB_MIN; d <= DB_MAX; d += 10) {
    const y = Math.round(dy(g, d)) + 0.5;
    ctx.strokeStyle = d === DB_MIN ? "rgba(255,255,255,0.14)" : "rgba(255,255,255,0.05)";
    ctx.beginPath();
    ctx.moveTo(g.x0, y);
    ctx.lineTo(g.x0 + g.w, y);
    ctx.stroke();
    if (d % 20 === 0) {
      ctx.fillStyle = MUTED;
      ctx.fillText(String(d), g.x0 - 6, y);
    }
  }
  ctx.textAlign = "center";
  ctx.textBaseline = "top";
  let last = -Infinity;
  for (const f of [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]) {
    const x = Math.round(fx(g, f)) + 0.5;
    ctx.strokeStyle = "rgba(255,255,255,0.05)";
    ctx.beginPath();
    ctx.moveTo(x, g.y0);
    ctx.lineTo(x, g.y0 + g.h);
    ctx.stroke();
    if (x - last > 34) {
      ctx.fillStyle = MUTED;
      ctx.fillText(f >= 1000 ? `${f / 1000}k` : String(f), clamp(x, g.x0 + 8, g.x0 + g.w - 12), g.y0 + g.h + 6);
      last = x;
    }
  }
}

export interface AnalyzerModel {
  segments: readonly Segment[];
  selected: string | null;
  levels: Levels;
  spectrum: { smooth: Float32Array; peaks: Float32Array } | null;
  /** The box being drawn over empty space. */
  creating: { sx: number; sy: number; x: number; y: number } | null;
  /** Bigger handles, for fingers. */
  touch?: boolean;
  /** The part of the selected box that the keys move, while they can. */
  grip?: Part | null;
}

/** Everything over the grid. */
export function drawAnalyzer(ctx: CanvasRenderingContext2D, g: Geometry, model: AnalyzerModel): void {
  ctx.save();
  ctx.beginPath();
  ctx.rect(g.x0, g.y0, g.w, g.h);
  ctx.clip();
  if (model.spectrum) drawSpectrum(ctx, g, model.spectrum);

  const solo = model.segments.some((s) => s.solo && s.enabled);
  for (const segment of hitOrder(model.segments, model.selected).reverse()) {
    drawBox(ctx, g, segment, model, !segment.enabled || (solo && !segment.solo));
  }

  const c = model.creating;
  if (c) {
    const [x, y, w, h] = [Math.min(c.sx, c.x), Math.min(c.sy, c.y), Math.abs(c.x - c.sx), Math.abs(c.y - c.sy)];
    ctx.setLineDash([5, 4]);
    ctx.strokeStyle = "rgba(255,255,255,0.7)";
    ctx.fillStyle = "rgba(255,255,255,0.06)";
    ctx.fillRect(x, y, w, h);
    ctx.strokeRect(x + 0.5, y + 0.5, w, h);
    ctx.setLineDash([]);
  }
  ctx.restore();
}

function drawSpectrum(
  ctx: CanvasRenderingContext2D,
  g: Geometry,
  spectrum: { smooth: Float32Array; peaks: Float32Array },
): void {
  const { smooth, peaks } = spectrum;
  if (!smooth.length) return;
  const centres = bandCentres(smooth.length);
  const xs = centres.map((f) => fx(g, f));
  const line = (values: Float32Array): void => {
    values.forEach((v, i) => {
      const x = xs[i] ?? 0;
      const y = dy(g, clamp(v, DB_MIN, DB_MAX));
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
  };
  const bottom = g.y0 + g.h;
  const fill = ctx.createLinearGradient(0, g.y0, 0, bottom);
  fill.addColorStop(0, "rgba(255,79,168,0.55)");
  fill.addColorStop(0.55, "rgba(143,0,255,0.28)");
  fill.addColorStop(1, "rgba(0,51,204,0.05)");

  ctx.beginPath();
  ctx.moveTo(xs[0] ?? 0, bottom);
  smooth.forEach((v, i) => ctx.lineTo(xs[i] ?? 0, dy(g, clamp(v, DB_MIN, DB_MAX))));
  ctx.lineTo(xs[xs.length - 1] ?? 0, bottom);
  ctx.closePath();
  ctx.fillStyle = fill;
  ctx.fill();

  ctx.beginPath();
  line(smooth);
  ctx.strokeStyle = "rgba(255,255,255,0.8)";
  ctx.lineWidth = 1.25;
  ctx.stroke();

  ctx.beginPath();
  line(peaks);
  ctx.strokeStyle = "rgba(255,255,255,0.22)";
  ctx.lineWidth = 1;
  ctx.stroke();
}

function drawBox(ctx: CanvasRenderingContext2D, g: Geometry, seg: Segment, model: AnalyzerModel, dim: boolean): void {
  const selected = seg.id === model.selected;
  const { x0, x1, yT, yB } = boxOf(g, seg, dbBase(seg, model.levels));
  const accent = accentOf(seg.palette);
  const level = model.levels[seg.id];
  const value = level?.[1] ?? 0;
  const bottom = g.y0 + g.h;
  const strength = dim ? 0.35 : 1;

  // Frequency column, and the threshold to ceiling box
  ctx.fillStyle = rgba(accent, 0.035 * strength);
  ctx.fillRect(x0, yB, x1 - x0, bottom - yB);
  ctx.fillStyle = rgba(accent, (0.07 + value * 0.28 + (selected ? 0.05 : 0)) * strength);
  ctx.fillRect(x0, yT, x1 - x0, yB - yT);

  ctx.strokeStyle = rgba(accent, (selected ? 0.9 : 0.45) * strength);
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(x0 + 0.5, yT);
  ctx.lineTo(x0 + 0.5, bottom);
  ctx.moveTo(x1 - 0.5, yT);
  ctx.lineTo(x1 - 0.5, bottom);
  ctx.stroke();

  // Threshold solid, ceiling dashed
  ctx.strokeStyle = rgba(accent, (selected ? 1 : 0.75) * strength);
  ctx.lineWidth = selected ? 2.5 : 1.5;
  ctx.beginPath();
  ctx.moveTo(x0, yB);
  ctx.lineTo(x1, yB);
  ctx.stroke();
  ctx.setLineDash([5, 4]);
  ctx.lineWidth = selected ? 1.75 : 1.25;
  ctx.beginPath();
  ctx.moveTo(x0, yT);
  ctx.lineTo(x1, yT);
  ctx.stroke();
  ctx.setLineDash([]);

  if (level && !dim) {
    const y = dy(g, clamp(level[0] ?? DB_MIN, DB_MIN, DB_MAX));
    ctx.strokeStyle = value > 0 ? "rgba(255,255,255,0.95)" : "rgba(255,255,255,0.4)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(x0 + 2, y);
    ctx.lineTo(x1 - 2, y);
    ctx.stroke();
  }

  if (selected) {
    ctx.fillStyle = "#fff";
    const midX = (x0 + x1) / 2;
    const midY = (yT + yB) / 2;
    for (const [part, x, y] of [
      ["freq_lo", x0, midY],
      ["freq_hi", x1, midY],
      ["threshold", midX, yB],
      ["ceiling", midX, yT],
    ] as const) {
      ctx.beginPath();
      const held = model.grip === part;
      ctx.arc(x, y, model.touch ? (held ? 10 : 7) : held ? 7 : 3.5, 0, Math.PI * 2);
      ctx.fill();
    }
  }

  if (x1 - x0 > 26) {
    ctx.font = `${selected ? 600 : 500} 11px system-ui, sans-serif`;
    ctx.textAlign = "left";
    ctx.textBaseline = "alphabetic";
    ctx.fillStyle = rgba(accent, strength);
    ctx.fillText(seg.name, x0 + 5, yT - g.y0 > 16 ? yT - 6 : yT + 14, x1 - x0 - 8);
  }
}
