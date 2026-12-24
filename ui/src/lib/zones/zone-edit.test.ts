import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { ShowDocument, Zone } from "../api/types";
import { BOUNDS, referenceAs } from "./draft";
import { layOut, wledLights, type Target } from "./lights";
import {
  addTargets,
  playedRoles,
  referenceBack,
  removeTarget,
  resizeLine,
  screenPlane,
  stripRole,
  targetBack,
  tellAdded,
  undoAdded,
  withReference,
} from "./zone-edit";

const state = JSON.parse(readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8")) as {
  zones: { zones: Zone[] };
};
const zone = { ...(state.zones.zones[0] as Zone), type: "screen" } as Zone;
const room = {
  ...(zone.surfaces[0] as Zone["surfaces"][number]),
  id: "room",
  kind: "canvas",
  role: "canvas.room",
  resolution: { width: 64, height: 36 },
} as Zone["surfaces"][number];
const withRoom = { ...zone, surfaces: [...zone.surfaces, room] };

const [strip] = layOut(wledLights("w1", { name: "Shelf", leds: { count: 30, lc: 1 }, targets: ["strip"] }), BOUNDS) as [
  Target,
];
const lamp = {
  ...strip,
  id: "lamp",
  provider: { ...strip.provider, instance: "h1" },
  kind: "point",
  geometry: { kind: "point", position: { x: 0, y: 0, z: 1 } },
} as Target;

const matrix = {
  ...strip,
  id: "matrix",
  provider: { ...strip.provider, instance: "w2" },
  kind: "grid",
  geometry: { kind: "grid", width: 4, height: 2 },
} as unknown as Target;

function ids(): () => string {
  let next = 0;
  return () => `n${++next}`;
}

const MAIN = new Set(["strip.main"]);
const migrated = zone; // One strip surface, `strip.main`, and no canvas, as the migration makes it
const mappingOf = (z: Zone, target: string): Zone["mappings"][number] | undefined =>
  z.mappings.find((m) => m.target === target);
const roleOf = (z: Zone, target: string): string | undefined =>
  z.surfaces.find((s) => s.id === mappingOf(z, target)?.surface)?.role;

describe("lights added to a zone", () => {
  it("show the scene that plays: a strip over its length, a lamp as its mean", () => {
    const { zone: next, added, dark } = addTargets(migrated, [strip, lamp, matrix], ids(), MAIN);
    expect(added.map((t) => t.id)).toEqual(["strip", "lamp", "matrix"]);
    expect(dark).toEqual([]);
    expect(next.surfaces).toEqual(migrated.surfaces);
    const cells = { start: 0, count: 60 };
    expect(mappingOf(next, "strip")).toMatchObject({
      surface: "s1",
      method: "manual",
      ranges: [{ cells, elements: { start: 0, count: 30 }, reversed: false }],
    });
    expect(mappingOf(next, "lamp")).toMatchObject({
      surface: "s1",
      ranges: [{ cells, elements: { start: 0, count: 1 } }],
    });
    expect(mappingOf(next, "matrix")).toMatchObject({ surface: "s1", ranges: [{ elements: { count: 8 } }] });
    expect(next.targets[0]).not.toHaveProperty("capabilities");
    expect(migrated.targets).toEqual([]);
  });

  it("read the cells of a surface that followed another LED count as they were written", () => {
    const [main] = migrated.surfaces;
    const longer = { ...migrated, surfaces: [{ ...main, cells_width: 50 }] } as Zone;
    const next = addTargets(longer, [strip], ids(), MAIN).zone;
    expect(mappingOf(next, "strip")?.ranges[0]?.cells).toEqual({ start: 0, count: 50 });
  });

  it("follow the strip and the TV's canvas in a zone that has both, whatever plays now", () => {
    const reference = { ...zone.reference, kind: "tv" as const };
    const canvas = {
      ...room,
      id: "tv",
      role: "canvas.screen",
      placement: { kind: "plane", plane: screenPlane(reference) },
    };
    const tv = { ...zone, reference, surfaces: [room, canvas, ...zone.surfaces] } as Zone;
    const roles = (played: string[]) => {
      const made = addTargets(tv, [lamp], ids(), new Set(played));
      const by = made.zone.mappings.map((m) => [m.surface, m.method, m.blend]);
      return { by, dark: made.dark.length };
    };
    const by = [
      ["tv", "plane", "max"],
      ["s1", "manual", "max"],
    ];
    expect(roles(["strip.main"])).toEqual({ by, dark: 0 });
    expect(roles(["canvas.screen"])).toEqual({ by, dark: 0 });
    expect(roles(["strip.main", "canvas.screen"])).toEqual({ by, dark: 0 });
    // Nothing plays yet: it is dark now, and either kind of scene reaches it later
    expect(roles([])).toEqual({ by, dark: 1 });
    // Without its canvas, the zone gets the node's: black, so that it hides nothing of the strip
    const without = addTargets({ ...zone, reference }, [lamp, matrix], ids(), MAIN);
    const [made] = without.zone.surfaces.filter((s) => s.role === "canvas.screen");
    expect(made).toMatchObject({ background: "#000000", placement: { plane: screenPlane(reference) } });
    expect(without.zone.surfaces).toHaveLength(2);
    expect(without.zone.mappings.map((m) => [m.target, m.surface])).toEqual([
      ["lamp", made?.id],
      ["lamp", "s1"],
      ["matrix", made?.id],
      ["matrix", "s1"],
    ]);
    // Taken out, or undone, all of it goes
    expect(undoAdded(without.zone, without, MAIN)).toEqual({ ...zone, reference });
    expect(removeTarget(without.zone, "lamp", MAIN).mappings.map((m) => m.target)).toEqual(["matrix", "matrix"]);
  });

  it("take a canvas that plays where a place in the room matters", () => {
    const both = new Set(["strip.main", "canvas.room"]);
    const next = addTargets(withRoom, [strip, lamp], ids(), both).zone;
    expect(next.mappings.filter((m) => m.target === "lamp").map((m) => m.surface)).toEqual(["room", "s1"]);
    expect(roleOf(next, "strip")).toBe("strip.main");
    // A strip without a line on the map can't be reached by it
    const loose = { ...strip, geometry: { ...strip.geometry, path: [] } } as Target;
    const onRoom = addTargets(withRoom, [strip], ids(), new Set(["canvas.room"]));
    expect([roleOf(onRoom.zone, "strip"), onRoom.dark]).toEqual(["canvas.room", []]);
    expect(addTargets(withRoom, [loose], ids(), new Set(["canvas.room"])).dark).toEqual([loose]);
  });

  it("keep a strip's own surface when the scene has layers for it, and take a role left without one", () => {
    const own = addTargets({ ...migrated, surfaces: [] }, [strip], ids(), new Set(["strip.strip"]));
    expect([roleOf(own.zone, "strip"), own.dark]).toEqual(["strip.strip", []]);
    const free = addTargets({ ...migrated, surfaces: [] }, [strip], ids(), MAIN);
    expect([roleOf(free.zone, "strip"), free.dark]).toEqual(["strip.main", []]);
    expect(free.zone.surfaces[0]).toMatchObject({ kind: "strip", resolution: { width: 30 }, sources: ["local"] });
  });

  it("are dark, and said to be, while no scene reaches them", () => {
    const none = new Set<string>();
    const empty = { ...migrated, surfaces: [] };
    const made = addTargets(empty, [lamp, strip], ids(), none);
    expect(made.dark.map((t) => t.id)).toEqual(["lamp", "strip"]);
    // The node's own defaults, ready for a scene
    expect([roleOf(made.zone, "lamp"), roleOf(made.zone, "strip")]).toEqual(["canvas.room", "strip.strip"]);
    expect(made.zone.surfaces[0]).toMatchObject({
      resolution: { width: 64, height: 36 },
      placement: { plane: { origin: { x: -2, y: 2, z: 0 }, u: { x: 4, y: 0, z: 0 }, v: { x: 0, y: -4, z: 0 } } },
    });
    const said = tellAdded(made, "Music");
    expect(said).not.toContain("Added");
    expect(said).toContain("dark until a scene plays");
    expect(tellAdded(addTargets(migrated, [lamp], ids(), MAIN), "Music")).toBe("Added Shelf to Music");
  });

  it("know the roles of the scene that plays", () => {
    const show = {
      active: { z: "s" },
      scenes: [{ id: "s", layers_by_role: { "strip.main": [{}], "canvas.room": [] } }],
    } as unknown as ShowDocument;
    expect([...playedRoles(show, "z")]).toEqual(["strip.main"]);
    expect([...playedRoles(show, "other"), ...playedRoles(null, "z")]).toEqual([]);
  });

  it("leave with what fed them, and not with what others use or the scene plays on", () => {
    const none = new Set<string>();
    const { zone: next } = addTargets({ ...migrated, surfaces: [] }, [strip, lamp], ids(), none);
    // The lamp shares the strip's surface
    expect(next.surfaces).toHaveLength(1);
    expect(removeTarget(next, "strip", none).surfaces).toHaveLength(1);
    expect(removeTarget(removeTarget(next, "strip", none), "lamp", none)).toMatchObject({ surfaces: [], mappings: [] });
    const role = new Set([next.surfaces[0]?.role ?? ""]);
    expect(removeTarget(removeTarget(next, "strip", role), "lamp", role).surfaces).toEqual(next.surfaces);
  });

  it("show the scene again when taken out and added back, or when another strip takes their place", () => {
    const { zone: one } = addTargets(migrated, [strip], ids(), MAIN);
    const without = removeTarget(one, "strip", MAIN);
    expect(without.surfaces).toEqual(migrated.surfaces);
    const again = addTargets(without, [strip], ids(), MAIN);
    expect(again.dark).toEqual([]);
    expect(again.zone).toEqual(one);
    const other = { ...strip, id: "new", provider: matrix.provider };
    expect(roleOf(addTargets(without, [other], ids(), MAIN).zone, "new")).toBe("strip.main");
  });

  it("are refused when the zone has them, by id or by their LEDs", () => {
    const { zone: one } = addTargets(migrated, [strip], ids(), MAIN);
    const twice = addTargets(one, [strip, lamp], ids(), MAIN);
    expect(twice.added.map((t) => t.id)).toEqual(["lamp"]);
    expect(tellAdded(twice, "Music")).toMatch(
      /^Added .* to Music\. Not added: Shelf\. Another light here already has the id/,
    );
    const alias = { ...strip, id: "seg:0", name: "Left" };
    expect(addTargets(one, [alias], ids(), MAIN)).toMatchObject({ zone: one, added: [], refused: [{ name: "Left" }] });
    // Nor the same one twice in one go
    expect(addTargets(migrated, [strip, strip], ids(), MAIN).added).toHaveLength(1);
  });

  it("are taken back with Undo, with what was made for them and nothing else", () => {
    const none = new Set<string>();
    const empty = { ...migrated, surfaces: [] };
    const made = addTargets(empty, [lamp, strip], ids(), none);
    expect(made.made).toHaveLength(2);
    expect(undoAdded(made.zone, made, none)).toEqual(empty);
    // A light another page added since stays, with what feeds it
    const later = addTargets(made.zone, [matrix], ids(), none).zone;
    const left = undoAdded(later, made, none);
    expect(left.targets.map((t) => t.id)).toEqual(["matrix"]);
    // Both were made for the first two, and the matrix shows them now
    expect(left.surfaces).toEqual(made.zone.surfaces);
  });

  it("leave no empty strip beside one with a light, which later scenes would go to", () => {
    const [long] = migrated.surfaces;
    const second = { ...strip, id: "b", name: "Desk", provider: matrix.provider };
    const two = {
      ...migrated,
      targets: [strip, second],
      surfaces: [
        { ...long, id: "sa", role: "strip.strip", resolution: { width: 150, height: 1 } },
        { ...long, id: "sb", role: "strip.b" },
      ],
      mappings: ["a", "b"].map((id, i) => ({ id, surface: `s${id}`, target: i ? "b" : "strip", method: "manual" })),
    } as unknown as Zone;
    const role = new Set(["strip.strip"]);
    const left = removeTarget(two, "strip", role);
    expect(left.surfaces.map((s) => s.id)).toEqual(["sb"]);
    // Added back it shows the scene again, on a surface of the role it had
    const again = addTargets(left, [strip], ids(), role);
    expect([roleOf(again.zone, "strip"), again.dark]).toEqual(["strip.strip", []]);
    // The last one of all stays with the scene
    const played = new Set(["strip.b"]);
    expect(removeTarget(left, "b", played).surfaces.map((s) => s.id)).toEqual(["sb"]);
  });

  it("come back with Undo as they were, once", () => {
    const { zone: both } = addTargets(migrated, [strip, lamp], ids(), MAIN);
    const none = new Set<string>();
    const out = removeTarget(both, "strip", none);
    expect(targetBack(out, both, "strip")).toEqual({ ...both, mappings: [...both.mappings].reverse() });
    // Added again by hand meanwhile
    const again = addTargets(out, [strip], ids(), MAIN).zone;
    expect(targetBack(again, both, "strip")).toBe(again);
  });

  it("have the node's strip roles, long ids included", () => {
    expect(stripRole("a".repeat(58))).toBe(`strip.${"a".repeat(58)}`);
    const long = stripRole("a".repeat(64));
    expect(long).toHaveLength(64);
    // FNV-1a of 64 times "a"
    expect(long).toMatch(/^strip\.a{49}-[0-9a-f]{8}$/);
    expect(stripRole(`${"a".repeat(63)}b`)).not.toBe(long);
  });

  it("take a new LED count and keep what ranges and scenes were written for", () => {
    const next = addTargets({ ...withRoom, surfaces: [room] }, [strip], ids(), new Set()).zone;
    const longer = resizeLine(next, "strip", 60);
    expect(longer.targets[0]?.geometry).toMatchObject({ count: 60 });
    expect(longer.targets[0]?.provider.address.count).toBe(60);
    const surface = longer.surfaces.find((s) => s.role === "strip.strip");
    expect([surface?.resolution.width, surface?.cells_width]).toEqual([60, 30]);
    expect(longer.mappings[0]).toMatchObject({ elements_count: 30, ranges: [{ elements: { count: 30 } }] });
    // Back to what it was: nothing is left over
    expect(resizeLine(longer, "strip", 30)).toEqual(next);
    expect(resizeLine(next, "strip", 30)).toBe(next);
  });
});

describe("the reference object", () => {
  const tv = { ...zone.reference, kind: "tv" as const, position: { x: 1, y: 2, z: 0.8 } };

  it("holds the screen canvas as the node places it", () => {
    expect(screenPlane(tv)).toEqual({
      origin: { x: 0.4, y: 2, z: 1.14 },
      u: { x: 1.2, y: 0, z: 0 },
      v: { x: 0, y: 0, z: -0.68 },
    });
    const turned = screenPlane({ ...zone.reference, kind: "tv", orientation: { yaw: 90, pitch: 0, roll: 0 } });
    expect(turned.u).toEqual({ x: 0, y: 1.2, z: 0 });
    expect(turned.origin).toEqual({ x: 0, y: -0.6, z: 0.34 });
  });

  it("takes the canvas along, unless it was placed by hand", () => {
    const canvas = { ...room, id: "tv", role: "canvas.screen", placement: { kind: "plane", plane: screenPlane(tv) } };
    const before = { ...zone, reference: tv, surfaces: [canvas] } as Zone;
    const moved = { ...tv, position: { x: 0, y: 1, z: 1 } };
    expect(withReference(before, moved).surfaces[0]?.placement).toEqual({ kind: "plane", plane: screenPlane(moved) });
    const elsewhere = { ...before, reference: { ...tv, position: { x: 0, y: 0, z: 0 } } };
    expect(withReference(elsewhere, moved).surfaces[0]).toEqual(canvas);
    // Neither does it move for a TV that is chosen again
    const desk = withReference(elsewhere, referenceAs(elsewhere.reference, "desk"));
    expect(withReference(desk, referenceAs(desk.reference, "tv")).surfaces[0]).toEqual(canvas);
    const none = withReference(elsewhere, referenceAs(elsewhere.reference, "none"));
    expect(withReference(none, referenceAs(none.reference, "tv")).surfaces[0]).toEqual(canvas);
  });

  it("keeps its size and turn as another kind, and the canvas on it when it is a TV again", () => {
    const big = { ...tv, size: { width: 1.6, height: 0.9 }, orientation: { yaw: 30, pitch: 0, roll: 0 } };
    const canvas = { ...room, id: "tv", role: "canvas.screen", placement: { kind: "plane", plane: screenPlane(big) } };
    const before = { ...zone, reference: big, surfaces: [canvas] } as Zone;
    const desk = withReference(before, referenceAs(big, "desk"));
    expect(desk.reference).toMatchObject({ kind: "desk", size: big.size, orientation: big.orientation });
    // Moved as a desk, then a TV again: the canvas lies on it, and follows it from there
    const moved = withReference(desk, { ...desk.reference, position: { x: 0, y: 1.5, z: 0.75 } });
    const again = withReference(moved, referenceAs(moved.reference, "tv"));
    expect(again.reference).toMatchObject({ kind: "tv", size: big.size, position: { x: 0, y: 1.5, z: 1 } });
    const lies = (z: Zone): unknown => z.surfaces[0]?.placement;
    expect(lies(again)).toEqual({ kind: "plane", plane: screenPlane(again.reference) });
    const shifted = withReference(again, { ...again.reference, position: { x: 1, y: 1, z: 1 } });
    expect(lies(shifted)).toEqual({ kind: "plane", plane: screenPlane(shifted.reference) });
    expect(referenceBack(shifted, before)).toEqual(before);
    // By way of nothing too
    const nothing = withReference(before, referenceAs(big, "none"));
    const back = withReference(nothing, referenceAs(nothing.reference, "tv"));
    expect(lies(back)).toEqual({ kind: "plane", plane: screenPlane(back.reference) });
    // From nothing it stands where such a thing usually does, as big as it was
    const none = referenceAs(big, "none");
    expect(referenceAs(none, "tv")).toMatchObject({ kind: "tv", position: { x: 0, y: 1.5, z: 1 }, size: big.size });
  });
});
