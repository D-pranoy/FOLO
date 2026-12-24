import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import type { Layer } from "./layers";
import type { Scene } from "./library";
import { detached, drivable, driven, follow, newMacro, turn, type Macro } from "./macros";

const { effects, show } = JSON.parse(
  readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8"),
) as State;
const base = show.scenes[0] as Scene;
const layers = base.layers_by_role["strip.main"] as Layer[];

// Gain is 1 on every layer of the default scene
const macro: Macro = {
  id: "m",
  name: "Intensity",
  value: 0.5,
  targets: ["1", "2"].map((layer) => ({ layer, param: "gain", min: 0.5, max: 1.5 })),
};
const scene: Scene = { ...base, macros: [macro] };
const gains = (s: Scene): unknown[] =>
  (s.layers_by_role["strip.main"] ?? []).map((l) => (l.params as unknown as { gain: number }).gain);
const byHand = (s: Scene, id: string, gain: number): Scene => ({
  ...s,
  layers_by_role: {
    "strip.main": (s.layers_by_role["strip.main"] ?? []).map((l) =>
      l.id === id ? { ...l, params: { ...l.params, gain } } : l,
    ) as Layer[],
  },
});

describe("a knob", () => {
  it("writes min + value x (max - min) to what it drives", () => {
    expect([...detached(scene, effects).keys()]).toEqual([]);
    const next = turn(scene, "m", 1, effects, new Map());
    expect(gains(next)).toEqual([1.5, 1.5, 1]);
    expect(next.macros[0]?.value).toBe(1);
    expect(gains(scene)).toEqual([1, 1, 1]);
    expect(turn(scene, "gone", 1, effects, new Map())).toBe(scene);
  });

  it("stays within the effect's limits, and whole where they are", () => {
    const [layer] = layers;
    if (!layer) throw new Error("no layer");
    expect(driven({ layer: "1", param: "gain", min: 0, max: 100 }, 1, layer, effects)).toBe(8);
    const hits = { ...layer, params: { ...layer.params, trigger: "hits" } } as unknown as Layer;
    expect(driven({ layer: "1", param: "threshold", min: -50, max: 0 }, 0, hits, effects)).toBe(0);
    const blur = { ...layer, effect: { id: "blur", version: "1.0.0" }, params: { radius: 1 } } as unknown as Layer;
    expect(driven({ layer: "1", param: "radius", min: 1, max: 4 }, 0.5, blur, effects)).toBe(3);
  });

  it("leaves a parameter that was set by hand, and only that one", () => {
    const hand = byHand(scene, "2", 1.2);
    let out = detached(hand, effects);
    expect([...out.keys()]).toEqual(["m/2/gain"]);
    // The knob passes the value set by hand (0.7 gives 1.2), and doesn't pick it up
    let now = hand;
    for (const value of [0.6, 0.7, 0.8]) {
      now = turn(now, "m", value, effects, out);
      out = detached(now, effects, out);
      expect([...out.keys()], String(value)).toEqual(["m/2/gain"]);
    }
    expect(gains(now)).toEqual([1.3, 1.2, 1]);
  });

  it("takes a parameter back when asked, or when it is set to what the knob says", () => {
    const hand = byHand(scene, "2", 1.2);
    const out = detached(hand, effects);
    const back = follow(hand, "m", { layer: "2", param: "gain", min: 0.5, max: 1.5 }, effects);
    expect(gains(back)).toEqual([1, 1, 1]);
    expect(detached(back, effects, out).size).toBe(0);
  });

  it("ignores a layer that is gone", () => {
    const less = { ...scene, layers_by_role: { "strip.main": layers.slice(0, 1) } };
    expect(detached(less, effects).size).toBe(0);
    expect(gains(turn(less, "m", 0, effects, new Map()))).toEqual([0.5]);
  });
});

describe("a new knob", () => {
  it("can drive the numbers the inspector shows", () => {
    const labels = drivable(layers, effects).map((d) => d.label);
    expect(labels).toEqual(expect.arrayContaining(["Gain", "Idle glow", "Release"]));
    expect(labels).not.toContain("Mode");
    expect(new Set(labels).size).toBe(labels.length);
  });

  it("changes nothing until it is turned", () => {
    for (const [param, value] of [
      ["gain", 0.5],
      ["release", 0.5],
      // Every layer has no idle glow: the knob starts at that end
      ["floor", 0],
    ] as const) {
      const made = newMacro("n", { param, label: param }, layers, effects);
      if (!made) throw new Error(param);
      expect(made.value, param).toBe(value);
      expect(made.targets, param).toHaveLength(3);
      const with_ = { ...base, macros: [made] };
      expect(detached(with_, effects).size, param).toBe(0);
      expect(turn(with_, "n", made.value, effects, new Map()), param).toEqual(with_);
    }
    expect(newMacro("n", { param: "gain", label: "Gain" }, layers, effects)?.targets[0]).toMatchObject({
      min: expect.closeTo(0.1) as number,
      max: expect.closeTo(1.9) as number,
    });
    expect(newMacro("n", { param: "radius", label: "Radius" }, layers, effects)).toBeNull();
  });
});
