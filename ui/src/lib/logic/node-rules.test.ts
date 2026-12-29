import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import type { Params } from "./fields";
import { roomOf, roundLikeNode, settled } from "./node-rules";
import type { ParamsSchema } from "./params";

const read = (path: string): unknown => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
const { effects } = read("../../../e2e/fixtures/state.json") as State;
const schemas = new Map(effects.map((e) => [e.id, e.params_schema as ParamsSchema]));
const visualizer = schemas.get("audio-visualizer");

interface Layer {
  effect?: { id?: string };
  params?: Record<string, unknown>;
}
interface Entry {
  definition: string;
  input: { scenes?: { layers_by_role?: Record<string, Layer[]> }[] };
  output: { scenes?: { id: string; layers_by_role: Record<string, Required<Layer>[]> }[] };
}
// What the node's clamper makes of a show, recorded; its Rust and Python tests hold it to the same file
const { entries } = read("../../../../tests/corpus/clamp_v2.json") as { entries: Entry[] };

/** Each layer that was sent with its own numbers, and what the node kept. */
function recorded(scene: string): { sent: Params; kept: Params; schema: ParamsSchema }[] {
  return entries.flatMap(({ definition, input, output }) => {
    const at = output.scenes?.findIndex((s) => s.id === scene) ?? -1;
    if (definition !== "ShowDocument" || at < 0) return [];
    return Object.entries(output.scenes?.[at]?.layers_by_role ?? {}).flatMap(([role, layers]) =>
      layers.map((layer, i) => {
        const schema = schemas.get(layer.effect.id ?? "");
        if (!schema) throw new Error("no schema");
        // Defaults for what wasn't sent, as the node fills them in; the trigger decides those of the thresholds
        const sent = input.scenes?.[at]?.layers_by_role?.[role]?.[i]?.params ?? {};
        return { sent: { ...layer.params, ...sent }, kept: layer.params, schema };
      }),
    );
  });
}

describe("the node's rules for an effect's numbers", () => {
  it("give what the node's corpus recorded", () => {
    const all = ["knob-raw", "knob-stops", "knob-whole"].map(recorded);
    expect(all.map((layers) => layers.length)).toEqual([11, 7, 5]);
    for (const { sent, kept, schema } of all.flat()) expect(settled(schema, sent), JSON.stringify(sent)).toEqual(kept);
  });

  it("leave alone what is at the editor's limits", () => {
    for (const { sent, kept } of recorded("knob-stops")) expect(sent).toEqual(kept);
  });

  it("round exact ties to the even digit, as Python does", () => {
    expect([0.25, 0.75, -0.25].map((x) => roundLikeNode(x, 1))).toEqual([0.2, 0.8, -0.2]);
    expect([0.375, 0.125, 2.675, 1.005].map((x) => roundLikeNode(x, 2))).toEqual([0.38, 0.12, 2.67, 1]);
    expect([0.5, 1.5, 2.5, 2.4].map((x) => roundLikeNode(x, 0))).toEqual([0, 2, 2, 2]);
  });

  it("leave a number the room its pair leaves it", () => {
    const params = { freq_lo: 4000, freq_hi: 6000, threshold: -60, ceiling: -25, trigger: "level", gain: 1 };
    expect(roomOf(visualizer, params, "freq_lo")).toEqual({ min: 10, max: 5882.35 });
    expect(roomOf(visualizer, params, "freq_hi")).toEqual({ min: 4080, max: 24000 });
    expect(roomOf(visualizer, params, "threshold")).toEqual({ min: -120, max: -26 });
    expect(roomOf(visualizer, params, "ceiling")).toEqual({ min: -59, max: 0 });
    expect(roomOf(visualizer, { ...params, trigger: "hits", threshold: 4, ceiling: 12 }, "ceiling")).toEqual({
      min: 5,
      max: 40,
    });
    expect(roomOf(visualizer, params, "gain")).toEqual({ min: 0.1, max: 8 });
  });
});
