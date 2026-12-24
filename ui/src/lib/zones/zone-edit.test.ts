import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { Zone } from "../api/types";
import { BOUNDS } from "./draft";
import { layOut, wledLights, type Target } from "./lights";
import { addTargets, removeTarget, resizeLine, screenPlane, stripRole, withReference } from "./zone-edit";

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
  kind: "point",
  geometry: { kind: "point", position: { x: 0, y: 0, z: 1 } },
} as Target;

function ids(): () => string {
  let next = 0;
  return () => `n${++next}`;
}

describe("a zone's lights", () => {
  it("are added with the surface and mapping a new zone would give them", () => {
    const next = addTargets(withRoom, [strip, lamp], ids());
    expect(next.targets.map((t) => t.id)).toEqual(["strip", "lamp"]);
    expect(next.targets[0]).not.toHaveProperty("capabilities");
    const surface = next.surfaces.find((s) => s.role === "strip.strip");
    expect(surface).toMatchObject({ kind: "strip", resolution: { width: 30, height: 1 }, sources: ["local"] });
    expect(next.mappings[0]).toMatchObject({
      surface: surface?.id,
      target: "strip",
      method: "manual",
      ranges: [{ cells: { start: 0, count: 30 }, elements: { start: 0, count: 30 }, reversed: false }],
    });
    expect(next.mappings[1]).toMatchObject({ surface: "room", target: "lamp", method: "plane" });
    expect(new Set([...next.surfaces, ...next.mappings].map((x) => x.id)).size).toBe(5);
    expect(withRoom.targets).toEqual([]);
  });

  it("leave with what fed them, and not with what others use", () => {
    const next = addTargets(withRoom, [strip, lamp], ids());
    expect(removeTarget(removeTarget(next, "strip"), "lamp")).toEqual({ ...withRoom });
    const shared = {
      ...next,
      mappings: next.mappings.map((m) =>
        m.target === "lamp" ? { ...m, surface: next.mappings[0]?.surface ?? "" } : m,
      ),
    };
    expect(removeTarget(shared, "strip").surfaces).toHaveLength(3);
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
    const next = addTargets(withRoom, [strip], ids());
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
    expect(withReference(before, { ...moved, kind: "desk" }).surfaces[0]).toEqual(canvas);
  });
});
