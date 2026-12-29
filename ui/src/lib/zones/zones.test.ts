import { afterEach, describe, expect, it, vi } from "vitest";

import { mockNode } from "../devices/mock-node";
import { activate, BOUNDS, newZone } from "./draft";
import { heightOf, reverse, rotate, setHeight } from "./fixes";
import { clash, hyperionLight, layOut, wledLights } from "./lights";
import { createPatterns, LIVE_RENEW_MS, ROOM_SWEEPS, type PatternState } from "./patterns";

const info = {
  name: "Desk strip",
  leds: { count: 60, lc: 3, matrix: null },
  segments: [{ id: 0, name: "Left", start: 0, stop: 30 }],
  targets: ["strip", "seg:0"],
};

describe("lights", () => {
  it("offers a WLED device's strip and segments with what they can do", () => {
    const lights = wledLights("w1", info);
    expect(lights.map((l) => [l.target.id, l.target.provider.address.count])).toEqual([
      ["strip", 60],
      ["seg:0", 30],
    ]);
    expect(lights[0]?.badges).toContain("RGB + white");
  });

  it("refuses the same LEDs or the same id twice", () => {
    const [strip, segment] = wledLights("w1", info);
    const other = wledLights("w2", info)[0];
    if (!strip || !segment || !other) throw new Error("no lights");
    expect(clash([strip.target], segment.target)).toContain("same LEDs");
    expect(clash([strip.target], other.target)).toContain("already has the id");
    expect(clash([strip.target], hyperionLight("h1", 0, "TV", 10).target)).toBeNull();
  });

  it("lays unplaced lights out inside the room", () => {
    const [placed] = layOut(wledLights("w1", info).slice(0, 1), BOUNDS);
    expect(placed?.geometry.kind === "line" && placed.geometry.path).toEqual([
      { x: -1, y: 1, z: 1 },
      { x: 1, y: 1, z: 1 },
    ]);
  });

  it("reverses, turns and raises a strip", () => {
    const [strip] = layOut(wledLights("w1", info).slice(0, 1), BOUNDS);
    if (!strip) throw new Error("no light");
    const path = (t: typeof strip) => (t.geometry.kind === "line" ? t.geometry.path.map((p) => [p.x, p.y]) : []);
    expect(path(reverse(strip))).toEqual([
      [1, 1],
      [-1, 1],
    ]);
    expect(path(rotate(strip))).toEqual([
      [0, 0],
      [0, 2],
    ]);
    expect(heightOf(setHeight(strip, 9, BOUNDS))).toBe(BOUNDS.z);
  });
});

describe("zones", () => {
  it("creates a zone off, leaving surfaces and mappings to the node", () => {
    const body = newZone("  TV  ", "screen", layOut(wledLights("w1", info).slice(0, 1), BOUNDS));
    expect(body).toMatchObject({ name: "TV", active: false, reference: { kind: "tv" } });
    expect(Object.keys(body)).not.toContain("surfaces");
    expect(Object.keys(body)).not.toContain("mappings");
    expect(body.targets?.[0]).not.toHaveProperty("capabilities");
  });

  it("answers the zones in the way instead of taking over", async () => {
    const node = mockNode({
      "POST /zones/z1/activate": () => ({ zone: "z1", active: false, conflicts: ["z2"] }),
    });
    expect(await activate(node.client, "z1", false)).toEqual(["z2"]);
    expect(node.sent[0]?.body).toEqual({ take_over: false });
  });
});

describe("test patterns", () => {
  afterEach(() => vi.useRealTimers());

  const setup = (status = 202) => {
    const node = mockNode({
      "POST /zones/z1/test": () =>
        status === 202 ? new Response(null, { status }) : Response.json({ error: { code: "target_busy" } }, { status }),
    });
    let state!: PatternState;
    const patterns = createPatterns(node.client, "z1", (next) => (state = next));
    return { node, patterns, state: () => state };
  };

  it("sends nothing before the confirmation or after it is taken back", async () => {
    const { node, patterns } = setup();
    expect(await patterns.run("identify")).toBe(false);
    await patterns.show();
    expect(node.sent).toEqual([]);
    patterns.allow();
    expect(await patterns.run("sweep", "strip")).toBe(true);
    patterns.revoke();
    expect(await patterns.run("sweep")).toBe(false);
    expect(node.sent.map((s) => s.body)).toEqual([{ pattern: "sweep", target: "strip", seconds: 6 }]);
  });

  it("sweeps the room in each direction, over every light", async () => {
    const { node, patterns } = setup();
    patterns.allow();
    for (const [pattern] of ROOM_SWEEPS) await patterns.run(pattern);
    expect(node.sent.map((s) => s.body)).toEqual(
      ["left_right", "front_back", "floor_ceiling"].map((pattern) => ({ pattern, target: "", seconds: 6 })),
    );
  });

  it("renews the positions until hidden", async () => {
    vi.useFakeTimers();
    const { node, patterns, state } = setup();
    patterns.allow();
    await patterns.show();
    await vi.advanceTimersByTimeAsync(LIVE_RENEW_MS * 2);
    expect(node.sent).toHaveLength(3);
    patterns.hide();
    await vi.advanceTimersByTimeAsync(LIVE_RENEW_MS * 2);
    expect(node.sent).toHaveLength(3);
    expect(state().live).toBe(false);
  });

  it("stops renewing when the lights are another zone's", async () => {
    vi.useFakeTimers();
    const { node, patterns, state } = setup(409);
    patterns.allow();
    await patterns.show();
    await vi.advanceTimersByTimeAsync(LIVE_RENEW_MS * 2);
    expect(node.sent).toHaveLength(1);
    expect(state().live).toBe(false);
    expect(state().error).toContain("Another zone");
  });
});
