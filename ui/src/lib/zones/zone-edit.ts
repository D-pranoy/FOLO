// Edits of a whole zone: its lights with the surfaces and mappings that feed
// them, and the reference object. The node fills in defaults only for a new zone
// (docs/architecture/spatial-model.md#defaults), so these write the same ones.
import type { components } from "../api/schema";
import type { ShowDocument, Zone } from "../api/types";
import { clash, layOut, type Candidate, type Target } from "./lights";

type Schemas = components["schemas"];
export type Reference = Schemas["Reference"];
type Plane = Schemas["Plane"];
type Surface = Zone["surfaces"][number];
type Mapping = Zone["mappings"][number];
type Vec = readonly [number, number, number];

const MAX_ROLE = 64;
const MAX_SURFACES = 64;
const MAX_TARGETS = 256;
/** The most elements a line counts (its schema's limit). */
export const MAX_LINE = 2000;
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

/** The default `canvas.room`: the whole floor, its first row at the front. */
const floor = ({ x, y }: Zone["bounds"]): Plane => ({
  origin: vec([-x / 2, y / 2, 0]),
  u: vec([x, 0, 0]),
  v: vec([0, -y, 0]),
});

/** How many elements a light has. */
function lengthOf({ geometry: g }: Target): number {
  if (g.kind === "line") return g.count;
  return g.kind === "grid" ? g.width * g.height : 1;
}

/** Whether a canvas can reach it: a line without a path has no places. */
export const isPlaced = ({ geometry: g }: Target): boolean =>
  g.kind !== "line" || g.path.length > 1 || g.positions.length > 0;

const without = <T extends object>(value: T, key: keyof T): T =>
  Object.fromEntries(Object.entries(value).filter(([name]) => name !== key)) as T;

/** What the node writes itself when it is left out. */
const cleaned = (target: Target): Target => {
  let next = target;
  if (!Object.keys(target.capabilities).length) next = without(next, "capabilities");
  if (!Object.keys(target.calibration).length) next = without(next, "calibration");
  return next;
};

/** The roles that the scene a zone plays has layers for. */
export function playedRoles(show: ShowDocument | null | undefined, zone: string): ReadonlySet<string> {
  const scene = show?.scenes.find((s) => s.id === show.active[zone]);
  return new Set(
    Object.entries(scene?.layers_by_role ?? {}).flatMap(([role, layers]) => (layers.length ? [role] : [])),
  );
}

export interface Added {
  zone: Zone;
  added: Target[];
  /** Why a light wasn't taken, by its name. */
  refused: { name: string; why: string }[];
  /** Those of `added` that the scene that plays doesn't reach, or that no scene plays for. */
  dark: Target[];
  /** The ids of the surfaces made for them. */
  made: string[];
}

/**
 * The zone with more lights. A light shows what the zone plays: a strip with a
 * surface of its own that the scene has layers for keeps it, and any other
 * shares one the scene reaches, stretched over its length. A lamp or a matrix
 * shows a strip (a lamp its mean) and the zone's canvas, so it follows a scene of
 * either kind, also one picked later. Only where the zone has nothing to share
 * does a light get what the node gives one of a new zone. A light the zone has
 * already is refused.
 */
export function addTargets(
  zone: Zone,
  targets: readonly Target[],
  newId: () => string,
  played: ReadonlySet<string>,
): Added {
  const surfaces: Surface[] = [...zone.surfaces];
  const mappings: Mapping[] = [...zone.mappings];
  const added: Target[] = [];
  const refused: Added["refused"] = [];
  const dark: Target[] = [];
  const like = surfaces.find((s) => s.kind === "strip") ?? surfaces[0];
  const looks = {
    background: like?.background ?? "#000000",
    master: like?.master ?? 1,
    sources: like?.sources.length ? [...like.sources] : [LOCAL_SOURCE],
    blend_sources: like?.blend_sources ?? false,
  };

  function make(
    surface: Pick<Surface, "kind" | "role" | "resolution" | "placement"> & Partial<Surface>,
  ): Surface | null {
    if (surfaces.length >= MAX_SURFACES) return null;
    const made = { id: newId(), ...looks, ...surface };
    surfaces.push(made);
    return made;
  }
  const strip = (role: string, count: number): Surface | null =>
    make({ kind: "strip", role, resolution: { width: count, height: 1 }, placement: { kind: "none" } });

  /** The node's default canvas: the TV's in a screen zone, else the room's floor. Black, so that it adds nothing. */
  function canvas(): Surface | null {
    const [role, plane] = hasTv(zone)
      ? (["canvas.screen", screenPlane(zone.reference)] as const)
      : (["canvas.room", floor(zone.bounds)] as const);
    const placement = { kind: "plane", plane } as const;
    const resolution = { width: 64, height: 36 };
    return make({ kind: "canvas", role, resolution, placement, background: "#000000" });
  }

  /** The surfaces a light shows, and whether the scene that plays reaches one. */
  function feed(target: Target): { shown: Surface[]; reached: boolean } {
    const strips = surfaces.filter((s) => s.kind === "strip");
    const lit = strips.filter((s) => played.has(s.role));
    const own = lit.find((s) => s.role === stripRole(target.id)) ?? lit[0];
    if (target.geometry.kind === "line") {
      if (own) return { shown: [own], reached: true };
      const plane = surfaces.find((s) => s.kind === "canvas" && played.has(s.role));
      if (plane && isPlaced(target)) return { shown: [plane], reached: true };
      // The scene's strip lost its surface: this one takes its place
      const free = [...played].find((role) => role.startsWith("strip.") && !surfaces.some((s) => s.role === role));
      const made = strips[0] && !free ? strips[0] : strip(free ?? stripRole(target.id), lengthOf(target));
      return { shown: made ? [made] : [], reached: made !== null && free !== undefined };
    }
    // A place in the room follows a canvas, and a strip while only that plays: both, for scenes yet to come.
    // Without a strip or a TV that is the node's default canvas, made when it is missing
    const place =
      surfaces.find((s) => s.kind === "canvas" && played.has(s.role)) ??
      surfaces.find((s) => s.role === (hasTv(zone) ? "canvas.screen" : "canvas.room")) ??
      (hasTv(zone) || !strips.length ? canvas() : null);
    const shown = [place, own ?? strips[0]].filter((s) => s != null);
    return { shown, reached: shown.some((s) => played.has(s.role)) };
  }

  /** Feeds a light from a surface. Where it has two, the brighter one shows: the other is dark while its scene doesn't play. */
  function map(target: Target, surface: Surface): void {
    const to = {
      id: newId(),
      surface: surface.id,
      target: target.id,
      priority: 0,
      blend: "max",
      edge: "clamp",
    } as const;
    const kernel = { type: "area", radius: 0.5 } as const;
    if (surface.kind === "canvas") {
      mappings.push({ ...to, method: "plane", kernel, ranges: [] });
      return;
    }
    // The length the surface's cells are written for
    const cells = { start: 0, count: surface.cells_width ?? surface.resolution.width };
    const elements = { start: 0, count: lengthOf(target) };
    mappings.push({ ...to, method: "manual", kernel, ranges: [{ cells, elements, reversed: false }] });
  }

  for (const target of targets) {
    const why = clash([...zone.targets, ...added], target);
    if (why) {
      refused.push({ name: target.name, why });
      continue;
    }
    if (zone.targets.length + added.length >= MAX_TARGETS || mappings.length + 2 > MAX_MAPPINGS) {
      refused.push({ name: target.name, why: "The zone is full." });
      continue;
    }
    const { shown, reached } = feed(target);
    added.push(target);
    if (!reached) dark.push(target);
    for (const surface of shown) map(target, surface);
  }
  return {
    zone: { ...zone, targets: [...zone.targets, ...added.map(cleaned)], surfaces, mappings },
    added,
    refused,
    dark,
    made: surfaces.slice(zone.surfaces.length).map((s) => s.id),
  };
}

/** The zone without the lights that were just added, and the surfaces made for them that nothing else uses. */
export function undoAdded(zone: Zone, { added, made }: Added, played: ReadonlySet<string>): Zone {
  const left = added.reduce((z, { id }) => removeTarget(z, id, played), zone);
  const used = new Set(left.mappings.map((m) => m.surface));
  return { ...left, surfaces: left.surfaces.filter((s) => !made.includes(s.id) || used.has(s.id)) };
}

const names = (lights: readonly { name: string }[]): string => lights.map((l) => l.name).join(", ");

/** What came of adding lights, in words: never that one was added without saying that it stays dark. */
export function tellAdded({ added, refused, dark }: Added, zone: string): string {
  const said: string[] = [];
  const lit = added.filter((t) => !dark.includes(t));
  if (lit.length) said.push(`Added ${names(lit)} to ${zone}`);
  if (dark.length)
    said.push(`${names(dark)}: in ${zone}, but dark until a scene plays that reaches it. Pick one under Scenes`);
  for (const { name, why } of refused) said.push(`Not added: ${name}. ${why}`);
  return said.join(". ");
}

/**
 * The zone without a light, what fed it, and the strip surface that only it
 * showed. The one the scene plays on stays when no other strip has a light, so
 * that the next light shows the scene again. Beside another strip it goes: a
 * scene binds to surfaces, lit or not, and would keep choosing the empty one.
 */
export function removeTarget(zone: Zone, id: string, played: ReadonlySet<string>): Zone {
  const mappings = zone.mappings.filter((m) => m.target !== id);
  const freed = new Set(zone.mappings.filter((m) => m.target === id).map((m) => m.surface));
  for (const { surface } of mappings) freed.delete(surface);
  const strips = zone.surfaces.filter((s) => s.kind === "strip");
  const lit = strips.some((s) => mappings.some((m) => m.surface === s.id));
  const kept = lit ? undefined : strips.find((s) => freed.has(s.id) && played.has(s.role));
  return {
    ...zone,
    targets: zone.targets.filter((t) => t.id !== id),
    surfaces: zone.surfaces.filter((s) => s.kind !== "strip" || !freed.has(s.id) || s === kept),
    mappings,
  };
}

/** The zone with a light back that `before` had, and what fed it; as it is when it has the light already. */
export function targetBack(zone: Zone, before: Zone, id: string): Zone {
  const target = before.targets.find((t) => t.id === id);
  if (!target || clash(zone.targets, target)) return zone;
  const fed = before.mappings.filter((m) => m.target === id && !zone.mappings.some((n) => n.id === m.id));
  const gone = before.surfaces.filter(
    (s) => fed.some((m) => m.surface === s.id) && !zone.surfaces.some((n) => n.id === s.id),
  );
  const targets = [...zone.targets];
  targets.splice(before.targets.indexOf(target), 0, target);
  return { ...zone, targets, surfaces: [...zone.surfaces, ...gone], mappings: [...zone.mappings, ...fed] };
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
