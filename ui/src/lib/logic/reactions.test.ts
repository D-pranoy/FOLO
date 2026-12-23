import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { grouped, toReaction } from "./reactions";

const core = new URL("../../../../packs/folo/core/", import.meta.url);
const read = (path: string): unknown => JSON.parse(readFileSync(new URL(path, core), "utf8"));
const ids = (read("folo-pack.json") as { contents: { reactions: string[] } }).contents.reactions;
const reactions = ids.map((id) => toReaction(read(`reactions/${id}.json`)));

describe("reactions", () => {
  it("are the 25 presets in 5 groups", () => {
    expect(reactions).toHaveLength(25);
    expect(grouped(reactions)).toHaveLength(5);
  });

  it("split a preset into its range and its response", () => {
    const strobe = reactions.find((r) => r.name === "Bass strobe");
    expect(strobe?.range).toEqual({ freq_lo: 40, freq_hi: 100, threshold: 6, ceiling: 12, trigger: "hits", beats: 1 });
    expect(strobe?.response).toMatchObject({ mode: "pulse", release: 35, peak: false });
  });
});
