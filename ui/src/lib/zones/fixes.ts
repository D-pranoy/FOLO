// Placement edits the map can't drag: height, and the quick fixes for a strip or a grid.

import type { components } from "../api/schema";
import type { Target } from "./lights";

type Vec3 = components["schemas"]["Vec3"];
type Bounds = components["schemas"]["Bounds"];
type Wiring = components["schemas"]["Wiring"];

export function heights(bounds: Bounds): [name: string, z: number][] {
  return [
    ["Floor", 0],
    ["Seated", Math.min(0.5, bounds.z)],
    ["TV", Math.min(1, bounds.z)],
    ["Ceiling", bounds.z],
  ];
}

const round = (v: number): number => Number(v.toFixed(3));

function points(target: Target): Vec3[] {
  const g = target.geometry;
  if (g.kind === "point") return [g.position];
  if (g.kind === "line") return g.path.length ? g.path : g.positions;
  const plane = g.kind === "grid" ? g.plane : g.rect;
  return [plane.origin];
}

export const heightOf = (target: Target): number => points(target)[0]?.z ?? 0;

function mapPoints(target: Target, move: (p: Vec3) => Vec3): Target {
  const g = target.geometry;
  if (g.kind === "point") return { ...target, geometry: { ...g, position: move(g.position) } };
  if (g.kind === "line") {
    return { ...target, geometry: { ...g, path: g.path.map(move), positions: g.positions.map(move) } };
  }
  if (g.kind === "grid") return { ...target, geometry: { ...g, plane: { ...g.plane, origin: move(g.plane.origin) } } };
  return target;
}

/** Moves the whole light so that its first point is at height `z`. */
export function setHeight(target: Target, z: number, bounds: Bounds): Target {
  const by = z - heightOf(target);
  return mapPoints(target, (p) => ({ ...p, z: round(Math.min(bounds.z, Math.max(0, p.z + by))) }));
}

const OPPOSITE: Record<Wiring["start"], Wiring["start"]> = {
  top_left: "bottom_right",
  bottom_right: "top_left",
  top_right: "bottom_left",
  bottom_left: "top_right",
};

/** The first element becomes the last. */
export function reverse(target: Target): Target {
  const g = target.geometry;
  if (g.kind === "line") {
    return { ...target, geometry: { ...g, path: [...g.path].reverse(), positions: [...g.positions].reverse() } };
  }
  if (g.kind === "grid")
    return { ...target, geometry: { ...g, wiring: { ...g.wiring, start: OPPOSITE[g.wiring.start] } } };
  return target;
}

/** A quarter turn, seen from above, about the light's own middle. */
export function rotate(target: Target): Target {
  const g = target.geometry;
  if (g.kind === "grid") {
    const { origin, u, v } = g.plane;
    const centre = { x: origin.x + (u.x + v.x) / 2, y: origin.y + (u.y + v.y) / 2 };
    const turn = (p: Vec3): Vec3 => ({ x: round(-p.y), y: round(p.x), z: p.z });
    const [nu, nv] = [turn(u), turn(v)];
    const moved = { x: round(centre.x - (nu.x + nv.x) / 2), y: round(centre.y - (nu.y + nv.y) / 2), z: origin.z };
    return { ...target, geometry: { ...g, plane: { origin: moved, u: nu, v: nv } } };
  }
  const all = points(target);
  if (g.kind !== "line" || !all.length) return target;
  const mid = (values: number[]): number => (Math.min(...values) + Math.max(...values)) / 2;
  const cx = mid(all.map((p) => p.x));
  const cy = mid(all.map((p) => p.y));
  return mapPoints(target, (p) => ({ x: round(cx - (p.y - cy)), y: round(cy + (p.x - cx)), z: p.z }));
}
