import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { State } from "../api/types";
import type { Layer } from "../logic/layers";
import type { Scene } from "../logic/library";
import Knobs from "./Knobs.svelte";
import { html, words } from "./render-test";

const { effects, show } = JSON.parse(
  readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8"),
) as State;
const base = show.scenes[0] as Scene;
const layers = base.layers_by_role["strip.main"] as Layer[];
const nothing = (): void => undefined;

function knobs(macros: Scene["macros"], editing: boolean): string {
  const props = { effects, layers, editing, startDrag: () => nothing, newId: () => "n", onchange: nothing };
  // An id of its own: what left a knob is remembered by scene
  return html(Knobs, { ...props, scene: { ...base, id: `s${Math.random()}`, macros } });
}

const macro = { id: "m", name: "Intensity", value: 0.5, targets: [{ layer: "1", param: "gain", min: 0.5, max: 1.5 }] };

describe("the knobs of a scene", () => {
  it("are turned in the gallery and made in the editor", () => {
    expect(words(knobs([], false))).toBe("This scene has no knobs. Make them under Edit.");
    expect(words(knobs([], true))).toContain("Add a knob");
    const gallery = knobs([macro], false);
    expect(gallery).toContain('aria-label="Intensity"');
    expect(words(gallery)).not.toContain("What it sets");
    expect(words(knobs([macro], true))).toContain("Bass: Gain");
  });

  it("say which parameter was set by hand", () => {
    expect(words(knobs([macro], false))).not.toContain("by hand");
    const moved = { ...macro, value: 1 };
    expect(words(knobs([moved], false))).toContain("Bass: Gain was set by hand, so the knob leaves it.");
  });

  it("stop at eight", () => {
    const many = Array.from({ length: 8 }, (_, i) => ({ ...macro, id: `m${i}` }));
    expect(knobs(many, true)).toMatch(/<button[^>]*disabled[^>]*>Add a knob</);
  });
});
