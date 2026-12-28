// The spectrum analyzer: its axes, the segment boxes, hit testing and drags
// (docs/specs/ui-parity-checklist.md §4). Pure but for the drawing.

import { dbLimits, HZ_MAX, HZ_MIN } from "../logic/limits";
import { clamp, roundDb, roundHz, type Segment } from "../logic/segment";
import { accentOf, rgba } from "./paint";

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

/** The segment as the drag leaves it with the pointer at `x`, `y`. */
export function dragSegment(g: Geometry, drag: Drag, x: number, y: number): Segment {
  const o = drag.original;
  const seg = { ...o };
  const limits = dbLimits(o);
  const db = yd(g, y) - drag.base;
  if (drag.part === "freq_lo") {
    seg.freq_lo = roundHz(clamp(xf(g, x), HZ_MIN, o.freq_hi / 1.02));
  } else if (drag.part === "freq_hi") {
    seg.freq_hi = roundHz(clamp(xf(g, x), o.freq_lo * 1.02, HZ_MAX));
  } else if (drag.part === "threshold") {
    seg.threshold = roundDb(clamp(db, limits.threshold[0], o.ceiling - CEILING_GAP_DB));
  } else if (drag.part === "ceiling") {
    seg.ceiling = roundDb(clamp(db, o.threshold + CEILING_GAP_DB, limits.ceiling[1]));
  } else {
    const factor = clamp(
      Math.pow(DISPLAY.maxHz / DISPLAY.minHz, (x - drag.x) / g.w),
      HZ_MIN / o.freq_lo,
      HZ_MAX / o.freq_hi,
    );
    seg.freq_lo = roundHz(o.freq_lo * factor);
    seg.freq_hi = roundHz(o.freq_hi * factor);
    const shift = roundDb(
      clamp(yd(g, y) - yd(g, drag.y), limits.threshold[0] - o.threshold, limits.ceiling[1] - o.ceiling),
    );
    seg.threshold = o.threshold + shift;
    seg.ceiling = o.ceiling + shift;
  }
  return seg;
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
      ctx.fillStyle = "#5f5d78";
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
      ctx.fillStyle = "#5f5d78";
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
    for (const [x, y] of [
      [x0, midY],
      [x1, midY],
      [midX, yB],
      [midX, yT],
    ] as const) {
      ctx.beginPath();
      ctx.arc(x, y, model.touch ? 7 : 3.5, 0, Math.PI * 2);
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
