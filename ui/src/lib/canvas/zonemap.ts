// The top-down room map of a zone's lights: x right, y forward (up the screen),
// metres from the room's middle. Pure but for the drawing.

import type { components } from "../api/schema";
import { clamp } from "../logic/segment";
import { roundRect } from "./paint";

type Schemas = components["schemas"];
export type Target = Schemas["Target"];
export type Bounds = Schemas["Bounds"];
export type Reference = Schemas["Reference"];
type Vec3 = Schemas["Vec3"];

const PAD = 24;
/** Positions snap to 5 cm. */
export const SNAP_M = 0.05;
const snap = (v: number): number => Math.round(v / SNAP_M) * SNAP_M;
const tidy = (v: number): number => Number(snap(v).toFixed(3));

export interface View {
  /** Pixels per metre. */
  scale: number;
  cx: number;
  cy: number;
  bounds: Bounds;
}

export function view(width: number, height: number, bounds: Bounds): View {
  const scale = Math.max(
    1,
    Math.min((width - PAD * 2) / Math.max(bounds.x, 0.1), (height - PAD * 2) / Math.max(bounds.y, 0.1)),
  );
  return { scale, cx: width / 2, cy: height / 2, bounds };
}

export const toScreen = (v: View, p: { x: number; y: number }): [number, number] => [
  v.cx + p.x * v.scale,
  v.cy - p.y * v.scale,
];

/** Inside the room, snapped. */
export const toRoom = (v: View, x: number, y: number): { x: number; y: number } => ({
  x: tidy(clamp((x - v.cx) / v.scale, -v.bounds.x / 2, v.bounds.x / 2)),
  y: tidy(clamp((v.cy - y) / v.scale, -v.bounds.y / 2, v.bounds.y / 2)),
});

/** A place in the room, snapped. */
export const inRoom = (bounds: Bounds, p: { x: number; y: number }): { x: number; y: number } => ({
  x: tidy(clamp(p.x, -bounds.x / 2, bounds.x / 2)),
  y: tidy(clamp(p.y, -bounds.y / 2, bounds.y / 2)),
});

const add = (a: Vec3, b: Vec3): Vec3 => ({ x: a.x + b.x, y: a.y + b.y, z: a.z + b.z });

/** The points that outline a target from above: one, a path, or a plane's corners. */
export function outline(target: Target): { points: Vec3[]; closed: boolean } {
  const g = target.geometry;
  if (g.kind === "point") return { points: [g.position], closed: false };
  if (g.kind === "line") return { points: g.path.length ? g.path : g.positions, closed: false };
  const plane = g.kind === "grid" ? g.plane : g.rect;
  const { origin, u, v } = plane;
  return { points: [origin, add(origin, u), add(add(origin, u), v), add(origin, v)], closed: true };
}

export interface Hit {
  id: string;
  /** The path point under the pointer, or -1 for the whole target. */
  point: number;
}

function segmentDistance(x: number, y: number, a: [number, number], b: [number, number]): number {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const length = dx * dx + dy * dy;
  const t = length ? clamp(((x - a[0]) * dx + (y - a[1]) * dy) / length, 0, 1) : 0;
  return Math.hypot(x - a[0] - t * dx, y - a[1] - t * dy);
}

/** The target under the pointer, the selected one first; a line's points before its body. */
export function hitZone(
  v: View,
  targets: readonly Target[],
  selected: string | null,
  x: number,
  y: number,
  reach: number,
): Hit | null {
  const first = targets.find((t) => t.id === selected);
  const others = targets.filter((t) => t !== first).reverse();
  const radius = reach + 5;
  for (const target of first ? [first, ...others] : others) {
    const { points, closed } = outline(target);
    const screen = points.map((p) => toScreen(v, p));
    if (target.geometry.kind === "line" && target.geometry.path.length) {
      const at = screen.findIndex((p) => Math.hypot(x - p[0], y - p[1]) <= radius);
      if (at >= 0) return { id: target.id, point: at };
    }
    const edges = screen.map((p, i) => [p, screen[i + 1] ?? (closed ? screen[0] : p)] as const);
    if (edges.some(([a, b]) => segmentDistance(x, y, a, b ?? a) <= radius)) return { id: target.id, point: -1 };
  }
  return null;
}

/** The target moved by `dx`, `dy` metres, every point of it together. */
export function moveTarget(target: Target, dx: number, dy: number): Target {
  const shift = (p: Vec3): Vec3 => ({ ...p, x: tidy(p.x + dx), y: tidy(p.y + dy) });
  const g = target.geometry;
  if (g.kind === "point") return { ...target, geometry: { ...g, position: shift(g.position) } };
  if (g.kind === "line") {
    return { ...target, geometry: { ...g, path: g.path.map(shift), positions: g.positions.map(shift) } };
  }
  if (g.kind === "grid") {
    return { ...target, geometry: { ...g, plane: { ...g.plane, origin: shift(g.plane.origin) } } };
  }
  return { ...target, geometry: { ...g, rect: { ...g.rect, origin: shift(g.rect.origin) } } };
}

/** A line with one point of its path moved; its imported positions no longer apply. */
export function movePoint(target: Target, index: number, to: { x: number; y: number }): Target {
  const g = target.geometry;
  if (g.kind !== "line") return target;
  const path = g.path.map((p, i) => (i === index ? { ...p, x: to.x, y: to.y } : p));
  return { ...target, geometry: { ...g, path, positions: [] } };
}

/** The points a path keeps (its schema's limit). */
export const MAX_PATH = 64;

/** A freehand line with the points a straight one wouldn't miss: within `off` metres of it (Douglas-Peucker). */
export function simplify<P extends { x: number; y: number }>(points: readonly P[], off = 0.08): P[] {
  const [first, last] = [points[0], points[points.length - 1]];
  if (!first || !last || points.length < 3) return [...points];
  let far = 0;
  let at = 0;
  points.forEach((p, i) => {
    const d = segmentDistance(p.x, p.y, [first.x, first.y], [last.x, last.y]);
    if (d > far) [far, at] = [d, i];
  });
  if (far <= off) return [first, last];
  const kept = [...simplify(points.slice(0, at + 1), off).slice(0, -1), ...simplify(points.slice(at), off)];
  return kept.length > MAX_PATH ? simplify(points, off * 1.5) : kept;
}

/** The line light along a drawn path, from its power side, at the height it had; `null` for a tap. */
export function withPath(target: Target, drawn: readonly { x: number; y: number }[]): Target | null {
  const g = target.geometry;
  if (g.kind !== "line") return null;
  const z = (g.path[0] ?? g.positions[0])?.z ?? 1;
  const path = simplify(drawn.filter((p, i) => i === 0 || p.x !== drawn[i - 1]?.x || p.y !== drawn[i - 1]?.y));
  if (path.length < 2) return null;
  return { ...target, geometry: { ...g, path: path.map(({ x, y }) => ({ x, y, z })), positions: [] } };
}

const REFERENCE_DEPTH = { tv: 0.12, desk: 0.6, listening: 0.4, none: 0 } as const;

/** Whether the pointer is on the reference object, which can be turned. */
export function hitReference(v: View, reference: Reference, x: number, y: number, reach: number): boolean {
  if (reference.kind === "none") return false;
  const [cx, cy] = toScreen(v, reference.position);
  const yaw = (reference.orientation.yaw * Math.PI) / 180;
  const [dx, dy] = [x - cx, y - cy];
  const along = Math.abs(dx * Math.cos(yaw) - dy * Math.sin(yaw));
  const across = Math.abs(dx * Math.sin(yaw) + dy * Math.cos(yaw));
  const width = reference.kind === "listening" ? REFERENCE_DEPTH.listening : reference.size.width;
  return along <= (width * v.scale) / 2 + reach && across <= (REFERENCE_DEPTH[reference.kind] * v.scale) / 2 + reach;
}

export function drawDrawn(ctx: CanvasRenderingContext2D, v: View, points: readonly { x: number; y: number }[]): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 3;
  ctx.setLineDash([6, 5]);
  ctx.beginPath();
  points.forEach((p, i) => (i ? ctx.lineTo(...toScreen(v, p)) : ctx.moveTo(...toScreen(v, p))));
  ctx.stroke();
  ctx.setLineDash([]);
}

export function drawRoom(ctx: CanvasRenderingContext2D, v: View, reference: Reference): void {
  const [left, top] = toScreen(v, { x: -v.bounds.x / 2, y: v.bounds.y / 2 });
  const w = v.bounds.x * v.scale;
  const h = v.bounds.y * v.scale;
  ctx.lineWidth = 1;
  ctx.strokeStyle = "rgba(255,255,255,0.05)";
  // One line a metre
  for (let m = Math.ceil(-v.bounds.x / 2); m <= v.bounds.x / 2; m++) {
    const x = Math.round(v.cx + m * v.scale) + 0.5;
    ctx.beginPath();
    ctx.moveTo(x, top);
    ctx.lineTo(x, top + h);
    ctx.stroke();
  }
  for (let m = Math.ceil(-v.bounds.y / 2); m <= v.bounds.y / 2; m++) {
    const y = Math.round(v.cy - m * v.scale) + 0.5;
    ctx.beginPath();
    ctx.moveTo(left, y);
    ctx.lineTo(left + w, y);
    ctx.stroke();
  }
  ctx.strokeStyle = "rgba(255,255,255,0.18)";
  roundRect(ctx, left, top, w, h, 10);
  ctx.stroke();

  if (reference.kind === "none") return;
  const [x, y] = toScreen(v, reference.position);
  const depth = REFERENCE_DEPTH[reference.kind] * v.scale;
  const width = reference.kind === "listening" ? depth : reference.size.width * v.scale;
  const yaw = reference.kind === "listening" ? 0 : (reference.orientation.yaw * Math.PI) / 180;
  // How far down it reaches as it is turned
  const half = (Math.abs(width * Math.sin(yaw)) + Math.abs(depth * Math.cos(yaw))) / 2;
  ctx.save();
  ctx.translate(x, y);
  // Counter-clockwise from above, and the screen's y runs down
  ctx.rotate(-yaw);
  ctx.fillStyle = "rgba(255,255,255,0.14)";
  roundRect(ctx, -width / 2, -depth / 2, width, depth, reference.kind === "listening" ? depth / 2 : 4);
  ctx.fill();
  ctx.restore();
  ctx.fillStyle = "#aaa8c2";
  ctx.font = "11px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "top";
  ctx.fillText({ tv: "TV", desk: "Desk", listening: "You" }[reference.kind], x, y + half + 4);
}

export function drawTargets(
  ctx: CanvasRenderingContext2D,
  v: View,
  targets: readonly Target[],
  selected: string | null,
): void {
  for (const target of targets) {
    const chosen = target.id === selected;
    const { points, closed } = outline(target);
    const screen = points.map((p) => toScreen(v, p));
    const start = screen[0];
    if (!start) continue;
    ctx.strokeStyle = chosen ? "#ffffff" : "#b36bff";
    ctx.fillStyle = chosen ? "#ffffff" : "#b36bff";
    ctx.lineWidth = chosen ? 4 : 3;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    if (screen.length === 1) {
      ctx.beginPath();
      ctx.arc(start[0], start[1], chosen ? 9 : 7, 0, Math.PI * 2);
      ctx.fill();
    } else {
      ctx.beginPath();
      ctx.moveTo(start[0], start[1]);
      for (const [x, y] of screen.slice(1)) ctx.lineTo(x, y);
      if (closed) ctx.closePath();
      ctx.stroke();
    }
    if (target.geometry.kind === "line" && screen.length > 1) {
      // The arrow says which way the LEDs run
      const tip = screen[screen.length - 1] as [number, number];
      const from = screen[screen.length - 2] as [number, number];
      const angle = Math.atan2(tip[1] - from[1], tip[0] - from[0]);
      ctx.beginPath();
      for (const side of [-1, 1]) {
        ctx.moveTo(tip[0], tip[1]);
        ctx.lineTo(tip[0] - 11 * Math.cos(angle + side * 0.45), tip[1] - 11 * Math.sin(angle + side * 0.45));
      }
      ctx.stroke();
      // The power side
      ctx.beginPath();
      ctx.arc(start[0], start[1], 5, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.fillStyle = chosen ? "#ecebf5" : "#aaa8c2";
    ctx.font = `${chosen ? 600 : 500} 11px system-ui, sans-serif`;
    ctx.textAlign = "left";
    ctx.textBaseline = "bottom";
    ctx.fillText(target.name, start[0] + 9, start[1] - 7);
  }
}
