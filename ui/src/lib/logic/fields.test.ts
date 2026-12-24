import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import { defaultsOf, fieldsOf, humanize, withValue, type Field } from "./fields";
import { HINTS } from "./hints";
import type { ParamsSchema } from "./params";

// The catalog as a node served it
const { effects } = JSON.parse(
  readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8"),
) as State;
const schemaOf = (id: string): ParamsSchema => {
  const effect = effects.find((e) => e.id === id);
  if (!effect) throw new Error(`no effect ${id}`);
  return effect.params_schema as ParamsSchema;
};
const visualizer = schemaOf("audio-visualizer");
const fields = (change: object = {}): Field[] =>
  fieldsOf(visualizer, { ...defaultsOf(visualizer), ...change }, HINTS["audio-visualizer"]);
const labels = (list: Field[]): string[] => list.map((f) => f.label);
const named = (list: Field[], label: string): Field => {
  const found = list.find((f) => f.label === label);
  if (!found) throw new Error(`no field ${label}`);
  return found;
};

describe("fields from a parameter schema", () => {
  it("cover every parameter of every effect, hints or none", () => {
    for (const effect of effects) {
      const schema = effect.params_schema as ParamsSchema;
      const made = fieldsOf(schema, defaultsOf(schema));
      expect([...new Set(made.map((f) => f.path[0]))], effect.id).toEqual(Object.keys(schema.properties ?? {}));
    }
  });

  it("make controls for an effect the UI doesn't know", () => {
    const schema = {
      properties: {
        edge_depth: { type: "number", minimum: 0.02, maximum: 0.5, default: 0.15, description: "How deep." },
        steps: { type: "integer", minimum: 1, maximum: 8, default: 2 },
        order: { enum: ["rows", "columns_first"], default: "rows" },
        loud: { type: "boolean", default: true },
        text: { type: "string", maxLength: 12, default: "" },
        colors: { type: "array", items: { type: "string", pattern: "^#[0-9A-F]{6}$" }, default: ["#FFFFFF"] },
        margins: { type: "object", properties: { top: { type: "number", minimum: 0, maximum: 0.45, default: 0 } } },
        curve_points: { type: "array", items: { type: "object" } },
      },
    } as unknown as ParamsSchema;
    const made = fieldsOf(schema, { steps: 5 });
    expect(made.map((f) => [f.kind, f.label])).toEqual([
      ["number", "Edge depth"],
      ["number", "Steps"],
      ["choice", "Order"],
      ["switch", "Loud"],
      ["text", "Text"],
      ["palette", "Colors"],
      ["number", "Margins top"],
    ]);
    expect(made[0]).toMatchObject({ min: 0.02, max: 0.5, step: 0.01, digits: 2, value: 0.15, note: "How deep." });
    expect(made[1]).toMatchObject({ step: 1, digits: 0, value: 5 });
    expect(made[2]).toMatchObject({
      options: [
        ["rows", "Rows"],
        ["columns_first", "Columns first"],
      ],
    });
    expect(made[6]).toMatchObject({ path: ["margins", "top"], value: 0 });
  });

  it("leave a number without limits room around what it is", () => {
    const range = (rule: object, value: number): number[] => {
      const [made] = fieldsOf({ properties: { x: { type: "number", ...rule } } } as unknown as ParamsSchema, {
        x: value,
      });
      return made?.kind === "number" ? [made.min, made.max] : [];
    };
    expect(range({}, 0.4)).toEqual([0, 1]);
    expect(range({}, 5)).toEqual([0, 10]);
    expect(range({}, -5)).toEqual([-10, 10]);
    expect(range({ minimum: 2 }, 5)).toEqual([2, 10]);
    expect(range({ maximum: 8 }, 5)).toEqual([0, 8]);
  });

  it("show only what does something in the mode and trigger", () => {
    const fill = labels(fields({ mode: "fill" }));
    expect(fill).toContain("Peak hold marker");
    expect(fill).not.toContain("Speed");
    expect(labels(fields({ mode: "drops" }))).toEqual(expect.arrayContaining(["Speed", "Drop size"]));
    const fire = labels(fields({ mode: "fire" }));
    expect(fire).toContain("Speed");
    expect(fire.filter((l) => l.endsWith("size") || l === "Trail")).toEqual([]);
    expect(labels(fields({ trigger: "level" }))).not.toContain("Flash every");
    expect(named(fields({ trigger: "beat" }), "Flash every")).toMatchObject({
      options: [
        [0.5, "½ beat", "Twice a beat"],
        [1, "1 beat", "Every beat"],
        [2, "2 beats", "Every other beat: the first and third of the bar"],
        [4, "1 bar", "Once a bar, on its first beat"],
      ],
    });
  });

  it("take the visualizer's limits from the schema, by trigger for thresholds", () => {
    const limits = (label: string, change: object = {}) => {
      const f = named(fields(change), label);
      return f.kind === "number" ? [f.min, f.max] : null;
    };
    expect(limits("Threshold")).toEqual([-120, -1]);
    expect(limits("Above avg", { trigger: "hits" })).toEqual([0, 39]);
    expect(limits("Full at", { trigger: "hits" })).toEqual([1, 40]);
    expect(limits("Gain")).toEqual([0.1, 8]);
    expect(limits("Curve")).toEqual([0.2, 5]);
    expect(limits("Attack")).toEqual([0, 2000]);
    expect(limits("Release")).toEqual([0, 5000]);
    expect(limits("Idle glow")).toEqual([0, 1]);
    expect(limits("Speed", { mode: "flow" })).toEqual([0, 2000]);
    expect(limits("Trail", { mode: "scroll" })).toEqual([1, 100]);
    expect(named(fields(), "Idle glow")).toMatchObject({ unit: "%", scale: 100, digits: 0 });
    expect(named(fields(), "Gain")).toMatchObject({ digits: 2 });
    expect(named(fields(), "Threshold")).toMatchObject({ digits: 1 });
  });

  it("name every mode, direction and trigger, each with its help", () => {
    const count = (label: string): number => {
      const f = named(fields(), label);
      return f.kind === "choice" ? f.options.filter(([, , title]) => title).length : 0;
    };
    expect([count("Mode"), count("Direction"), count("Trigger")]).toEqual([10, 4, 3]);
    expect(named(fields({ mode: "scan" }), "Mode").note).toMatch(/^An eye bounces/);
    expect(named(fields({ trigger: "hits" }), "Trigger").note).toMatch(/^Lights on sudden peaks/);
  });

  it("write one value and leave the rest alone", () => {
    const params = { margins: { top: 0.1, left: 0.2 }, mode: "area" };
    expect(withValue(params, ["margins", "top"], 0.3)).toEqual({ margins: { top: 0.3, left: 0.2 }, mode: "area" });
    expect(withValue({}, ["margins", "top"], 0.3)).toEqual({ margins: { top: 0.3 } });
    expect(params.margins.top).toBe(0.1);
    expect(humanize("edge_depth")).toBe("Edge depth");
  });
});
