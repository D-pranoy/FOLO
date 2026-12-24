// Edits of a whole zone: its lights with the surfaces and mappings that feed
// them, and the reference object. The node fills in defaults only for a new zone
// (docs/architecture/spatial-model.md#defaults), so these write the same ones.
import type { components } from "../api/schema";
import type { Zone } from "../api/types";
import { layOut, type Candidate, type Target } from "./lights";

type Schemas = components["schemas"];
export type Reference = Schemas["Reference"];
type Plane = Schemas["Plane"];
type Surface = Zone["surfaces"][number];
type Mapping = Zone["mappings"][number];
type Vec = readonly [number, number, number];

const MAX_ROLE = 64;
const MAX_SURFACES = 64;
const MAX_TARGETS = 256;
const MAX_LINE = 2000;
const MAX_MAPPINGS = 512;
const LOCAL_SOURCE = "local";

/** `strip.<id>`; a long id is cut and ends in a hash of the whole (FNV-1a), as the node does. */
export function stripRole(id: string): string {
  const role = `strip.${id}`;
  const bytes = new TextEncoder().encode(id);
  if (bytes.length + 6 <= MAX_ROLE) return role;
  const hash = bytes.reduce((h, b) => Math.imul(h ^ b, 0x01000193) >>> 0, 0x811c9dc5);
  return `strip.${[...id].slice(0, MAX_ROLE - 15).join("")}-${hash.toString(16).padStart(8, "0")}`;
}

const tidy = (v: number): number => Math.round(v * 1e6) / 1e6 || 0;
const vec = ([x, y, z]: Vec) => ({ x: tidy(x), y: tidy(y), z: tidy(z) });

/** Roll about y, then pitch about x, then yaw about z, in degrees. */
function turn([x, y, z]: Vec, { yaw, pitch, roll }: Reference["orientation"]): Vec {
  const at = (degrees: number): Vec => [Math.sin((degrees * Math.PI) / 180), Math.cos((degrees * Math.PI) / 180), 0];
  const [sr, cr] = at(roll);
  const [sp, cp] = at(pitch);
  const [sy, cy] = at(yaw);
  const [x1, z1] = [cr * x + sr * z, cr * z - sr * x];
  const [y2, z2] = [cp * y - sp * z1, sp * y + cp * z1];
  return [cy * x1 - sy * y2, sy * x1 + cy * y2, z2];
}

/** The TV's rectangle: `canvas.screen` lies on it. */
export function screenPlane({ position, orientation, size }: Reference): Plane {
  const corner = turn([-size.width / 2, 0, size.height / 2], orientation);
  return {
    origin: vec([position.x + corner[0], position.y + corner[1], position.z + corner[2]]),
    u: vec(turn([size.width, 0, 0], orientation)),
    v: vec(turn([0, 0, -size.height], orientation)),
  };
}

const hasTv = (zone: Pick<Zone, "type" | "reference">): boolean =>
  zone.type === "screen" && zone.reference.kind === "tv";

const near = (a: Plane, b: Plane): boolean =>
  (["origin", "u", "v"] as const).every((k) =>
    (["x", "y", "z"] as const).every((axis) => Math.abs(a[k][axis] - b[k][axis]) < 1e-3),
  );

const onTv = (zone: Zone, surface: Surface): boolean =>
  surface.role === "canvas.screen" &&
  surface.placement.kind === "plane" &&
  near(surface.placement.plane, screenPlane(zone.reference));

/**
 * The zone with its reference changed. The screen canvas goes with the TV it lies
 * on, and lies on a TV that is chosen anew; one placed elsewhere stays there.
 */
export function withReference(zone: Zone, reference: Reference): Zone {
  const next = { ...zone, reference };
  if (!hasTv(next)) return next;
  const chosen = !hasTv(zone);
  const surfaces = zone.surfaces.map((s): Surface =>
    s.role === "canvas.screen" && (chosen || onTv(zone, s))
      ? { ...s, placement: { kind: "plane", plane: screenPlane(reference) } }
      : s,
  );
  return { ...next, surfaces };
}

/** The zone with the reference it had, and its screen canvas where that was. */
export function referenceBack(zone: Zone, before: Zone): Zone {
  const placed = new Map(before.surfaces.filter((s) => s.role === "canvas.screen").map((s) => [s.id, s.placement]));
  const surfaces = zone.surfaces.map((s) => ({ ...s, placement: placed.get(s.id) ?? s.placement }));
  return { ...zone, reference: before.reference, surfaces };
}

const without = <T extends object>(value: T, key: keyof T): T =>
  Object.fromEntries(Object.entries(value).filter(([name]) => name !== key)) as T;

/** What the node writes itself when it is left out. */
const cleaned = (target: Target): Target => {
  let next = target;
  if (!Object.keys(target.capabilities).length) next = without(next, "capabilities");
  if (!Object.keys(target.calibration).length) next = without(next, "calibration");
  return next;
};

/** The zone with more lights, each fed as one of a new zone would be. */
export function addTargets(zone: Zone, targets: readonly Target[], newId: () => string): Zone {
  const surfaces: Surface[] = [...zone.surfaces];
  const mappings: Mapping[] = [...zone.mappings];
  const plane = surfaces.find((s) => s.role === (hasTv(zone) ? "canvas.screen" : "canvas.room"));
  // A new strip follows what the zone's others do
  const like = surfaces.find((s) => s.kind === "strip") ?? surfaces[0];
  const added = targets.slice(0, MAX_TARGETS - zone.targets.length);
  for (const target of added) {
    if (mappings.length >= MAX_MAPPINGS) break;
    const to = { id: newId(), target: target.id, priority: 0, blend: "max", edge: "clamp" } as const;
    const kernel = { type: "area", radius: 0.5 } as const;
    if (target.geometry.kind === "line") {
      if (surfaces.length >= MAX_SURFACES) continue;
      const count = target.geometry.count;
      const surface: Surface = {
        id: newId(),
        kind: "strip",
        resolution: { width: count, height: 1 },
        placement: { kind: "none" },
        role: stripRole(target.id),
        background: like?.background ?? "#000000",
        master: like?.master ?? 1,
        sources: like?.sources.length ? [...like.sources] : [LOCAL_SOURCE],
        blend_sources: like?.blend_sources ?? false,
      };
      surfaces.push(surface);
      const span = { start: 0, count };
      const ranges = [{ cells: span, elements: { ...span }, reversed: false }];
      mappings.push({ ...to, surface: surface.id, method: "manual", kernel, ranges });
    } else if (plane && target.geometry.kind !== "display") {
      mappings.push({ ...to, surface: plane.id, method: "plane", kernel, ranges: [] });
    }
  }
  return { ...zone, targets: [...zone.targets, ...added.map(cleaned)], surfaces, mappings };
}

/** The zone without a light, what fed it, and the strip surface that only it showed. */
export function removeTarget(zone: Zone, id: string): Zone {
  const mappings = zone.mappings.filter((m) => m.target !== id);
  const freed = new Set(zone.mappings.filter((m) => m.target === id).map((m) => m.surface));
  for (const { surface } of mappings) freed.delete(surface);
  return {
    ...zone,
    targets: zone.targets.filter((t) => t.id !== id),
    surfaces: zone.surfaces.filter((s) => s.kind !== "strip" || !freed.has(s.id)),
    mappings,
  };
}

/** A length that cells or elements were written for, kept while the strip has another one. */
function written<K extends "cells_width" | "elements_count", T extends Partial<Record<K, number>>>(
  of: T,
  key: K,
  old: number,
  now: number,
): T {
  const length = of[key] ?? old;
  return length === now ? without(of, key) : { ...of, [key]: length };
}

/**
 * The zone with a line light at a new LED count, as the node follows Hyperion's
 * (ADR-0039): its strip gets the new width, and ranges and scenes keep theirs.
 */
export function resizeLine(zone: Zone, id: string, leds: number): Zone {
  const target = zone.targets.find((t) => t.id === id);
  const count = Math.min(MAX_LINE, Math.max(1, Math.round(leds)));
  if (target?.geometry.kind !== "line" || target.geometry.count === count) return zone;
  const old = target.geometry.count;
  const geometry = { ...target.geometry, count };
  const address = { ...target.provider.address, count: Math.max(1, Math.round(leds)) };
  const resized: Target = { ...target, geometry, provider: { ...target.provider, address } };
  const ours = (m: Mapping): boolean => m.target === id && m.method === "manual";
  return {
    ...zone,
    targets: zone.targets.map((t) => (t.id === id ? resized : t)),
    surfaces: zone.surfaces.map((s) => {
      const readers = zone.mappings.filter((m) => m.surface === s.id);
      // A surface of another width was given it by hand
      if (s.kind !== "strip" || !readers.length || !readers.every(ours) || s.resolution.width !== old) return s;
      return written({ ...s, resolution: { ...s.resolution, width: count } }, "cells_width", old, count);
    }),
    mappings: zone.mappings.map((m) => (ours(m) ? written(m, "elements_count", old, count) : m)),
  };
}

/** New lights where the zone's own aren't, for the user to drag into place. */
export function layOutIn(zone: Zone, chosen: readonly Candidate[]): Target[] {
  const count = (kind: string): number => zone.targets.filter((t) => t.geometry.kind === kind).length;
  return layOut(chosen, zone.bounds, { points: count("point"), lines: count("line") + count("grid") });
}
