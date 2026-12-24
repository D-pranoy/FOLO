import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import { staticFeed } from "../canvas/feed";
import { effectLayer, segmentsOf, type Layer } from "../logic/layers";
import type { ParamsSchema } from "../logic/params";
import type { Segment } from "../logic/segment";
import Inspector from "./Inspector.svelte";
import OtherLayers from "./OtherLayers.svelte";
import PaletteEditor from "./PaletteEditor.svelte";
import { html, words } from "./render-test";

const state = JSON.parse(readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8")) as State;
const layers = state.show.scenes[0]?.layers_by_role["strip.main"] as Layer[];
const segment = segmentsOf(layers, 60)[0] as Segment;
const schema = state.effects.find((e) => e.id === "audio-visualizer")?.params_schema as ParamsSchema;
const nothing = (): void => undefined;
const palettes = new Map([["Ocean", ["#03045E", "#90E0EF"]]]);

const inspector = (change: Partial<Segment> = {}, rules = schema): string =>
  html(Inspector, {
    segment: { ...segment, ...change },
    ledCount: 60,
    schema: rules,
    palettes,
    feed: staticFeed(),
    startDrag: () => nothing,
    onchange: nothing,
    onduplicate: nothing,
    ondelete: nothing,
  });

/** The text of the buttons in a named group. */
const group = (markup: string, label: string): string[] => {
  const inside = new RegExp(`aria-label="${label}"[^>]*>(.*?)</div>`, "s").exec(markup)?.[1] ?? "";
  return [...inside.matchAll(/<button[^>]*>(.*?)<\/button>/gs)].map((m) => words(m[1] ?? ""));
};

describe("the inspector", () => {
  it("offers the seven bands, with the segment's own pressed", () => {
    const shown = inspector({ freq_lo: 60, freq_hi: 250 });
    expect(group(shown, "Frequency band presets")).toEqual([
      "Sub",
      "Bass",
      "Low mid",
      "Mid",
      "High mid",
      "Presence",
      "Air",
    ]);
    expect(shown).toMatch(/aria-pressed="true"[^>]*>Bass</);
  });

  it("offers ten modes, four directions and three triggers, with help for the chosen", () => {
    const shown = inspector({ mode: "drops" });
    expect(group(shown, "Mode")).toHaveLength(10);
    expect(group(shown, "Direction")).toEqual(["→ Forward", "← Reverse", "↔ Center", "→← Edges"]);
    expect(group(shown, "Trigger")).toEqual(["Level", "Hits", "Beat"]);
    expect(words(shown)).toContain("Every hit drops a ripple at a random spot.");
    expect(words(shown)).toContain("Best for meters and steady glows.");
  });

  it("shows peak hold for Fill, and speed and size for the modes that move", () => {
    const has = (markup: string, label: string): boolean => markup.includes(`aria-label="${label}"`);
    expect(words(inspector({ mode: "fill" }))).toContain("Peak hold marker");
    expect(words(inspector({ mode: "pulse" }))).not.toContain("Peak hold marker");
    for (const [mode, size] of [
      ["scroll", "Trail"],
      ["drops", "Drop size"],
      ["scan", "Eye size"],
      ["wipe", "Bar size"],
      ["flow", "Blob size"],
    ] as const) {
      expect([has(inspector({ mode }), "Speed"), has(inspector({ mode }), size)], mode).toEqual([true, true]);
    }
    expect(has(inspector({ mode: "fire" }), "Speed")).toBe(true);
    expect(has(inspector({ mode: "spectrum" }), "Speed")).toBe(false);
  });

  it("is headed by the segment's own colours", () => {
    expect(inspector({ palette: ["#FF0000", "#00FF00"] })).toMatch(/linear-gradient\(135deg, ?#FF0000, ?#00FF00\)/);
  });

  it("says how many LEDs it covers, and caps the name", () => {
    expect(words(inspector({ start: 10, end: 19 }))).toContain("10 of 60 LEDs");
    expect(inspector()).toMatch(/maxlength="40"[^>]*aria-label="Segment name"/);
  });

  it("offers a parameter the effect gained later", () => {
    const newer = {
      ...schema,
      properties: { ...schema.properties, sparkle: { type: "number", minimum: 0, maximum: 1, default: 0 } },
    } as ParamsSchema;
    expect(inspector({}, newer)).toContain('aria-label="Sparkle"');
    expect(words(inspector({}, newer))).toContain("More");
    expect(words(inspector())).not.toContain("More");
  });
});

describe("the colours", () => {
  const editor = (colors: string[]): string => html(PaletteEditor, { colors, palettes, onchange: nothing });

  it("can be removed down to one and added up to 16", () => {
    expect(editor(["#FF0000", "#0000FF"]).match(/aria-label="Remove color/g)).toHaveLength(2);
    expect(editor(["#FF0000"])).not.toContain("Remove color");
    const add = /<button[^>]*aria-label="Add color"[^>]*>/;
    expect(add.exec(editor(Array(15).fill("#FF0000") as string[]))?.[0]).not.toContain("disabled");
    expect(add.exec(editor(Array(16).fill("#FF0000") as string[]))?.[0]).toContain("disabled");
    expect(words(editor(["#FF0000"]))).toContain("⇄ Reverse");
  });

  it("can be any of the nine palettes", () => {
    const nine = new Map(Array.from({ length: 9 }, (_, i) => [`Palette ${i}`, ["#000000"]]));
    const shown = html(PaletteEditor, { colors: ["#FF0000"], palettes: nine, onchange: nothing });
    for (const name of nine.keys()) expect(words(shown)).toContain(name);
  });
});

describe("the other layers", () => {
  const blur = state.effects.find((e) => e.id === "blur");
  const panel = (stack: Layer[]): string =>
    html(OtherLayers, {
      layers: stack,
      effects: state.effects,
      palettes,
      startDrag: () => nothing,
      newId: () => "n",
      onchange: nothing,
      onstack: nothing,
    });

  it("offer every effect a strip can use", () => {
    expect(group(panel(layers), "Add a layer")).toEqual(["+ Brightness", "+ Mirror", "+ Blur", "+ Trail"]);
  });

  it("get their controls from the schema, and say what they don't reach", () => {
    if (!blur) throw new Error("no blur");
    const made = effectLayer(blur, "b");
    const top = panel([...layers, made]);
    expect(top).toMatch(/type="range"[^>]*aria-label="Radius"[^>]*min="1" max="16"/);
    expect(words(top)).not.toContain("Move to the top");
    expect(words(panel([made, ...layers]))).toContain("3 segments are above it and not changed by it.");
    const strange = panel([{ ...made, effect: { id: "warp", version: "2.0.0" } }]);
    expect(words(strange)).toContain("This controller has no effect “warp”");
  });
});
