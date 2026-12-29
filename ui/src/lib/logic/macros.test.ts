import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import type { Layer } from "./layers";
import type { Scene } from "./library";
import {
  detached,
  drivable,
  follow,
  isOut,
  newMacro,
  released,
  turn,
  undoOf,
  written,
  type Macro,
  type MacroTarget,
  type Seen,
} from "./macros";
import { settled } from "./node-rules";
import type { ParamsSchema } from "./params";

const { effects, show } = JSON.parse(
  readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8"),
) as State;
const base = show.scenes[0] as Scene;
const layers = base.layers_by_role["strip.main"] as Layer[];
const schema = effects.find((e) => e.id === "audio-visualizer")?.params_schema as ParamsSchema;

type Numbers = Record<string, number | string>;
const paramsOf = (layer: Layer | undefined): Numbers => (layer?.params ?? {}) as unknown as Numbers;
/** The first layer of the default scene with other parameters. */
const layerWith = (change: Numbers, id = "x"): Layer =>
  ({ ...layers[0], id, params: { ...layers[0]?.params, ...change } }) as unknown as Layer;
const sceneOf = (stack: Layer[], macros: Macro[]): Scene => ({
  ...base,
  layers_by_role: { "strip.main": stack },
  macros,
});
const stackOf = (s: Scene): Layer[] => s.layers_by_role["strip.main"] ?? [];
/** The scene as the node saves it. */
const saved = (s: Scene): Scene =>
  sceneOf(
    stackOf(s).map((l) => ({ ...l, params: settled(schema, paramsOf(l)) }) as unknown as Layer),
    s.macros,
  );

// Gain is 1 on every layer of the default scene
const macro: Macro = {
  id: "m",
  name: "Intensity",
  value: 0.5,
  targets: ["1", "2"].map((layer) => ({ layer, param: "gain", min: 0.5, max: 1.5 })),
};
const scene: Scene = { ...base, macros: [macro] };
const gains = (s: Scene): unknown[] => stackOf(s).map((l) => paramsOf(l).gain);
const byHand = (s: Scene, id: string, change: Numbers): Scene =>
  sceneOf(
    stackOf(s).map((l) => (l.id === id ? layerWith({ ...paramsOf(l), ...change }, id) : l)),
    s.macros,
  );
const outOf = (seen: ReadonlyMap<string, Seen>): string[] => [...seen].filter(([, s]) => s.out).map(([key]) => key);

describe("a knob", () => {
  it("writes min + value x (max - min) to what it drives", () => {
    expect(outOf(detached(scene, effects))).toEqual([]);
    const next = turn(scene, "m", 1, effects);
    expect(gains(next)).toEqual([1.5, 1.5, 1]);
    expect(next.macros[0]?.value).toBe(1);
    expect(gains(scene)).toEqual([1, 1, 1]);
    expect(turn(scene, "gone", 1, effects)).toBe(scene);
  });

  it("stays within the effect's limits, and whole where they are", () => {
    const one = (target: Omit<MacroTarget, "layer">, value: number, layer: Layer): number | undefined =>
      written([{ layer: layer.id, ...target }], value, layer, effects).get(target.param);
    expect(one({ param: "gain", min: 0, max: 100 }, 1, layerWith({}))).toBe(8);
    const hits = layerWith({ trigger: "hits", threshold: 4, ceiling: 12 });
    expect(one({ param: "threshold", min: -50, max: 0 }, 0, hits)).toBe(0);
    const blur = { ...layerWith({}), effect: { id: "blur", version: "1.0.0" }, params: { radius: 1 } } as never;
    expect(one({ param: "radius", min: 1, max: 4 }, 0.6, blur)).toBe(3);
  });

  it("leaves a parameter that was set by hand, and only that one", () => {
    const hand = byHand(scene, "2", { gain: 1.2 });
    let seen = detached(hand, effects);
    expect(outOf(seen)).toEqual(["m/2/gain"]);
    // The knob passes the value set by hand (0.7 gives 1.2), and doesn't pick it up
    let now = hand;
    for (const value of [0.6, 0.7, 0.8]) {
      now = turn(now, "m", value, effects, seen);
      seen = detached(now, effects, seen);
      expect(outOf(seen), String(value)).toEqual(["m/2/gain"]);
    }
    expect(gains(now)).toEqual([expect.closeTo(1.3), 1.2, 1]);
  });

  it("takes a parameter back when asked, or when it is set to what the knob says", () => {
    const hand = byHand(scene, "2", { gain: 1.2 });
    const seen = detached(hand, effects);
    const target = { layer: "2", param: "gain", min: 0.5, max: 1.5 };
    const back = follow(hand, "m", target, effects);
    expect(gains(back)).toEqual([1, 1, 1]);
    expect(outOf(detached(back, effects, seen))).toEqual([]);
    // Also where it already is what the knob says, so that nothing changes but the mark
    const passed = turn(hand, "m", 0.7, effects, seen);
    const still = detached(passed, effects, seen);
    expect(isOut(still, macro, target)).toBe(true);
    expect(outOf(detached(follow(passed, "m", target, effects), effects, released(still, macro, target)))).toEqual([]);
  });

  it("ignores a layer that is gone", () => {
    const less = sceneOf(layers.slice(0, 1), [macro]);
    expect([...detached(less, effects).keys()]).toEqual(["m/1/gain"]);
    expect(gains(turn(less, "m", 0, effects))).toEqual([0.5]);
  });

  it("is taken back without what was edited since", () => {
    const next = turn(scene, "m", 1, effects);
    const undo = undoOf(scene, next);
    const later = byHand(next, "1", { release: 77 });
    const back = undo(later);
    expect(gains(back)).toEqual([1, 1, 1]);
    expect(paramsOf(stackOf(back)[0]).release).toBe(77);
    expect(back.macros).toEqual([macro]);
  });
});

// Bands and thresholds as they are used, and at their limits
const STARTS: Numbers[] = [
  { freq_lo: 4000, freq_hi: 6000 },
  { freq_lo: 25, freq_hi: 160 },
  { freq_lo: 10, freq_hi: 24000 },
  { freq_lo: 123.46, freq_hi: 200.38 },
  { freq_lo: 5882.35, freq_hi: 6000 },
  { threshold: -60, ceiling: -25 },
  { threshold: -26, ceiling: -25 },
  { threshold: -120, ceiling: 0 },
  { threshold: -44.2, ceiling: -20.4 },
  { trigger: "hits", threshold: 4, ceiling: 12 },
  { trigger: "hits", threshold: 0, ceiling: 40 },
  { trigger: "beat", threshold: -30.5, ceiling: -3 },
  { gain: 1.23456, curve: 1 / 3, attack: 12.345678901234, release: 0, floor: 1 },
];
const STEPS = Array.from({ length: 21 }, (_, i) => i / 20);

describe("a knob on any number, against the node's rules", () => {
  it("writes what the node keeps, touches nothing else, and comes back exactly", () => {
    let made = 0;
    for (const start of STARTS) {
      const layer = layerWith(start);
      const was = paramsOf(layer);
      expect(settled(schema, was), JSON.stringify(start)).toEqual(was);
      for (const drive of drivable([layer], effects)) {
        const knob = newMacro("n", drive, [layer], effects);
        const what = `${drive.param} of ${JSON.stringify(start)}`;
        if (!knob) throw new Error(what);
        made++;
        const from = sceneOf([layer], [knob]);
        let now = from;
        let seen = detached(now, effects);
        expect(outOf(seen), what).toEqual([]);
        // To each end, and back to where it was
        const back = [...STEPS].reverse();
        for (const value of [...STEPS, ...back, knob.value]) {
          now = turn(now, "n", value, effects, seen);
          // The node changes nothing of it
          expect(saved(now), `${what} at ${value}`).toEqual(now);
          expect({ ...paramsOf(stackOf(now)[0]), [drive.param]: 0 }, what).toEqual({ ...was, [drive.param]: 0 });
          seen = detached(now, effects, seen);
          expect(outOf(seen), `${what} at ${value}`).toEqual([]);
        }
        expect(now, what).toEqual(from);
      }
    }
    expect(made).toBeGreaterThan(100);
  });

  it("stops at the partner: the reviewer's three knobs", () => {
    const at = (start: Numbers, param: string, value: number): Numbers => {
      const layer = layerWith(start);
      const knob = newMacro("n", { param, label: param }, [layer], effects);
      if (!knob) throw new Error(param);
      // A range as wide as the parameter's own, as an older knob or a pack may have
      const wide = { ...knob, targets: knob.targets.map((t) => ({ ...t, min: -1e6, max: 1e6 })) };
      const next = saved(turn(sceneOf([layer], [wide]), "n", value, effects));
      expect(outOf(detached(next, effects))).toEqual([]);
      return paramsOf(stackOf(next)[0]);
    };
    expect(at({ freq_lo: 4000, freq_hi: 6000 }, "freq_lo", 1)).toMatchObject({ freq_lo: 5882.35, freq_hi: 6000 });
    expect(at({ threshold: -60, ceiling: -25 }, "threshold", 1)).toMatchObject({ threshold: -26, ceiling: -25 });
    expect(at({ trigger: "hits", threshold: 4, ceiling: 12 }, "ceiling", 0)).toMatchObject({
      threshold: 4,
      ceiling: 5,
    });
  });

  it("moves both ends of a band together when it drives both, and back", () => {
    const layer = layerWith({ freq_lo: 1000, freq_hi: 2000 });
    const target = (param: string, min: number, max: number): MacroTarget => ({ layer: "x", param, min, max });
    const knob = { ...macro, targets: [target("freq_lo", 0, 2000), target("freq_hi", 3000, 1000)] };
    const from = sceneOf([layer], [knob]);
    let seen = detached(from, effects);
    let now = from;
    for (const value of [0.8, 1, 0.9, 0.2, 0, 0.5]) {
      now = turn(now, "m", value, effects, seen);
      seen = detached(now, effects, seen);
      expect(saved(now), String(value)).toEqual(now);
      expect(outOf(seen), String(value)).toEqual([]);
    }
    expect(now).toEqual(from);
  });

  it("still follows when its partner moved the limit, and isn't taken for a hand", () => {
    const layer = layerWith({ freq_lo: 4000, freq_hi: 6000 });
    const knob = newMacro("n", { param: "freq_lo", label: "Low" }, [layer], effects);
    if (!knob) throw new Error("no knob");
    const up = turn(sceneOf([layer], [knob]), "n", 1, effects);
    const seen = detached(up, effects);
    const wider = byHand(up, "x", { freq_hi: 9000 });
    const then = detached(wider, effects, seen);
    expect(outOf(then)).toEqual([]);
    expect(paramsOf(stackOf(turn(wider, "n", 0.5, effects, then))[0])).toMatchObject({ freq_lo: 4000, freq_hi: 9000 });
  });
});

describe("a new knob", () => {
  it("can drive the numbers the inspector shows", () => {
    const labels = drivable(layers, effects).map((d) => d.label);
    expect(labels).toEqual(expect.arrayContaining(["Gain", "Idle glow", "Release"]));
    expect(labels).not.toContain("Mode");
    expect(new Set(labels).size).toBe(labels.length);
  });

  it("has the round ends that a person expects", () => {
    expect(newMacro("n", { param: "gain", label: "Gain" }, layers, effects)?.targets[0]).toEqual({
      layer: "1",
      param: "gain",
      min: 0.1,
      max: 1.9,
    });
  });

  it("starts in its middle, or at the end where every layer is", () => {
    const value = (param: string): number | undefined => newMacro("n", { param, label: param }, layers, effects)?.value;
    expect([value("gain"), value("release"), value("floor")]).toEqual([0.5, 0.5, 0]);
    expect(newMacro("n", { param: "radius", label: "Radius" }, layers, effects)).toBeNull();
  });

  it("leaves out a layer whose band is tighter than the editor allows, which it would move", () => {
    const tight = layerWith({ freq_lo: 5930, freq_hi: 6000 });
    const low = { param: "freq_lo", label: "Low" };
    expect(newMacro("n", low, [tight], effects)).toBeNull();
    expect(newMacro("n", low, [tight, ...layers], effects)?.targets.map((t) => t.layer)).toEqual(["1", "2", "3"]);
  });
});
