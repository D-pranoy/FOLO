// The top-down room map of a zone's lights: x right, y forward (up the screen),
// metres from the room's middle. Pure but for the drawing.

import type { components } from "../api/schema";
import { clamp } from "../logic/segment";
import type { Arrow } from "./keys";
import { MUTED, roundRect } from "./paint";

type Schemas = components["schemas"];
export type Target = Schemas["Target"];
export type Bounds = Schemas["Bounds"];
export type Reference = Schemas["Reference"];
type Vec3 = Schemas["Vec3"];

export const ROOM_PAD = 24;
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

/** Where the map is looked at: this much closer, at this place (metres), whatever size the canvas has. */
export interface Camera {
  zoom: number;
  x: number;
  y: number;
}

export const HOME: Camera = { zoom: 1, x: 0, y: 0 };

export function view(width: number, height: number, bounds: Bounds, camera: Camera = HOME): View {
  const scale = Math.max(
    1,
    Math.min((width - ROOM_PAD * 2) / Math.max(bounds.x, 0.1), (height - ROOM_PAD * 2) / Math.max(bounds.y, 0.1)),
  );
  const near = scale * camera.zoom;
  // The room's edge stops at the canvas's
  const reach = (metres: number, size: number): number => Math.max(0, (metres * near - (size - ROOM_PAD * 2)) / 2);
  const [rx, ry] = [reach(bounds.x, width), reach(bounds.y, height)];
  return {
    scale: near,
    cx: width / 2 + clamp(-camera.x * near, -rx, rx),
    cy: height / 2 + clamp(camera.y * near, -ry, ry),
    bounds,
  };
}

export const toScreen = (v: View, p: { x: number; y: number }): [number, number] => [
  v.cx + p.x * v.scale,
  v.cy - p.y * v.scale,
];

/** Inside the room, snapped. */
export const toRoom = (v: View, x: number, y: number): { x: number; y: number } => ({
  x: tidy(clamp((x - v.cx) / v.scale, -reach(v.bounds.x), reach(v.bounds.x))),
  y: tidy(clamp((v.cy - y) / v.scale, -reach(v.bounds.y), reach(v.bounds.y))),
});

/** A place in the room, snapped. */
export const inRoom = (bounds: Bounds, p: { x: number; y: number }): { x: number; y: number } => ({
  x: tidy(clamp(p.x, -reach(bounds.x), reach(bounds.x))),
  y: tidy(clamp(p.y, -reach(bounds.y), reach(bounds.y))),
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
  // Along a side it doesn't move on, nothing is rounded: that could put it through a wall
  const shift = (p: Vec3): Vec3 => ({ ...p, x: dx ? tidy(p.x + dx) : p.x, y: dy ? tidy(p.y + dy) : p.y });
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

/**
 * How much of `by` keeps `values` between the walls, on the 5 cm steps; what is
 * outside may only come back. A light longer than the room can't be in it whole, so it
 * moves freely as long as some of it stays in.
 */
function inside(values: readonly number[], by: number, side: number): number {
  const half = reach(side);
  const [low, high] = [Math.min(...values), Math.max(...values)];
  const [least, most] = high - low > side ? [-half - high, half - low] : [-half - low, half - high];
  return by > 0 ? Math.min(by, Math.max(0, most)) : Math.max(by, Math.min(0, least));
}

/** `moveTarget`, as far as the room goes. */
export function moveInside(target: Target, dx: number, dy: number, bounds: Bounds): Target {
  const { points } = outline(target);
  if (!points.length) return target;
  return moveTarget(
    target,
    inside(
      points.map((p) => p.x),
      dx,
      bounds.x,
    ),
    inside(
      points.map((p) => p.y),
      dy,
      bounds.y,
    ),
  );
}

/** The parts the keys go through: the whole light (-1), then each point of a line. */
export function partsOf(target: Target): number[] {
  const g = target.geometry;
  return [-1, ...(g.kind === "line" ? g.path.map((_, i) => i) : [])];
}

export function partName(target: Target, point: number): string {
  const count = partsOf(target).length - 1;
  if (point < 0) return "";
  return point === 0 ? "start" : point === count - 1 ? "end" : `point ${point + 1}`;
}

/** Where a part is: a point of a line, or the light's first point. */
export const placeOf = (target: Target, point: number): { x: number; y: number } =>
  outline(target).points[Math.max(0, point)] ?? { x: 0, y: 0 };

/** How far from the middle a position goes along a side of the room: the last 5 cm step within it. */
export const reach = (side: number): number => tidy(Math.floor(side / 2 / SNAP_M + 1e-6) * SNAP_M);

/** One part at `to`, inside the room: a point of a line, or the whole light by its first point. */
export function placeAt(target: Target, point: number, to: { x: number; y: number }, bounds: Bounds): Target {
  if (point < 0) {
    const from = placeOf(target, point);
    return moveInside(target, to.x - from.x, to.y - from.y, bounds);
  }
  return movePoint(target, point, {
    x: tidy(clamp(to.x, -reach(bounds.x), reach(bounds.x))),
    y: tidy(clamp(to.y, -reach(bounds.y), reach(bounds.y))),
  });
}

/** One press of an arrow key: 5 cm, or 50 cm. */
export function nudgeTarget(target: Target, point: number, arrow: Arrow, bounds: Bounds): Target {
  const step = SNAP_M * (arrow.coarse ? 10 : 1);
  const from = placeOf(target, point);
  return placeAt(target, point, { x: from.x + arrow.x * step, y: from.y + arrow.y * step }, bounds);
}

/** What a part is at, for screen readers. */
export function describePlace(target: Target, point: number): string {
  const { x, y } = placeOf(target, point);
  const across = x ? `${Math.abs(x).toFixed(2)} m ${x < 0 ? "left" : "right"}` : "centre";
  const along = y ? `${Math.abs(y).toFixed(2)} m ${y < 0 ? "back" : "forward"}` : "middle";
  const part = partName(target, point);
  return `${target.name}${part && ` ${part}`}: ${across}, ${along}`;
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
  ctx.fillStyle = MUTED;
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
  touch = false,
  /** The part of the selected light that the keys move, while they can. */
  grip = -1,
): void {
  // Bigger handles, for fingers
  const more = touch ? 4 : 0;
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
      ctx.arc(start[0], start[1], (chosen ? 9 : 7) + more, 0, Math.PI * 2);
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
      ctx.arc(start[0], start[1], 5 + more, 0, Math.PI * 2);
      ctx.fill();
    }
    const held = chosen ? screen[grip] : undefined;
    if (held) {
      ctx.beginPath();
      ctx.arc(held[0], held[1], 9 + more, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.fillStyle = chosen ? "#ecebf5" : MUTED;
    ctx.font = `${chosen ? 600 : 500} 11px system-ui, sans-serif`;
    ctx.textBaseline = "bottom";
    // To the left where the canvas ends before the name does
    const side = start[0] + 9 + more + ctx.measureText(target.name).width > ctx.canvas.clientWidth ? -1 : 1;
    ctx.textAlign = side < 0 ? "right" : "left";
    ctx.fillText(target.name, start[0] + side * (9 + more), start[1] - 7 - more);
  }
}
