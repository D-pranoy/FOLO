import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import {
  entrySegments,
  flashes,
  fullRef,
  groupsOf,
  matches,
  mergeTags,
  rangesOf,
  savedItem,
  toEntry,
  type Category,
} from "./library";
import { toReaction } from "./reactions";

const packs = new URL("../../../../packs/folo/", import.meta.url);
const read = <T>(path: string): T => JSON.parse(readFileSync(new URL(path, packs), "utf8")) as T;
interface Manifest {
  contents: { scenes: string[]; reactions: string[] };
  categories: Category[];
}
const core = read<Manifest>("core/folo-pack.json");
const entries = ["genres", "effects"].flatMap((pack) =>
  read<Manifest>(`${pack}/folo-pack.json`).contents.scenes.map((id) =>
    toEntry({ ref: `folo/${pack}:${id}`, pack: `folo/${pack}`, item: read(`${pack}/scenes/${id}.json`) }),
  ),
);
const reactions = core.contents.reactions.map((id) => toReaction(read(`core/reactions/${id}.json`)));

describe("the effects menu", () => {
  it("puts every built-in in a category, the default first", () => {
    const groups = groupsOf(entries, core.categories, "folo/genres:dnb");
    expect(groups.map((g) => g.name)).not.toContain("More");
    expect(groups.find((g) => g.id === "electronic")?.entries[0]?.ref).toBe("folo/genres:dnb");
    expect(new Set(groups.flatMap((g) => g.entries.map((e) => e.ref))).size).toBe(46);
  });

  it("groups what no category lists under More, and saved presets under My presets", () => {
    const [known] = entries;
    if (!known) throw new Error("no entries");
    const strange = { ...known, ref: "someone/pack:x", source: "Pack" as const };
    const mine = { ...known, ref: "local/my-presets:m", source: "Saved" as const };
    const groups = groupsOf([strange, mine], core.categories, "");
    expect(groups.at(-1)).toMatchObject({ id: "more", name: "More", entries: [strange] });
    expect(groups.find((g) => g.id === "mine")?.entries).toEqual([mine]);
    expect(core.categories.map((c) => c.name)).toEqual([
      "My presets",
      // "LedFx-inspired" in the checklist; the name is the pack's
      "LedFx",
      "Electronic",
      "Hip-hop & R&B",
      "Pop & Rock",
      "Jazz & Classical",
      "Chill & Ambient",
      "Visualizers",
    ]);
  });

  it("searches names, tags, roles and reactions, every term", () => {
    const edm = entries.find((e) => e.ref === "folo/genres:edm");
    if (!edm) throw new Error("no EDM");
    const ranges = rangesOf(entrySegments(edm, 60), reactions);
    expect(matches(edm, "Electronic", ranges, "house electronic")).toBe(true);
    expect(matches(edm, "Electronic", ranges, "kick")).toBe(true);
    expect(matches(edm, "Electronic", ranges, "house polka")).toBe(false);
  });

  it("marks Strobe and Bar as flashing, and not a genre's kick pulses", () => {
    const flashing = (ref: string): boolean => {
      const entry = entries.find((e) => e.ref === ref);
      if (!entry) throw new Error(`no ${ref}`);
      return flashes(entrySegments(entry, 60));
    };
    expect(flashing("folo/effects:ledfx-strobe")).toBe(true);
    expect(flashing("folo/effects:ledfx-bar")).toBe(true);
    expect(flashing("folo/genres:edm")).toBe(false);
  });

  it("scales a saved preset to another strip", () => {
    const layers = entries[0]?.scene.layers_by_role["strip.main"] ?? [];
    const item = savedItem("ab12", "Mine", ["Pop"], layers, 30);
    const saved = toEntry({ ref: "local/my-presets:ab12", pack: "local/my-presets", item });
    expect(saved.source).toBe("Saved");
    expect(saved.item).toBe(item);
    expect(entrySegments(saved, 60).at(-1)?.end).toBeGreaterThanOrEqual(58);
  });

  it("saves the knobs with what they set, and none of what isn't saved", () => {
    const layers = entries[0]?.scene.layers_by_role["strip.main"] ?? [];
    const target = (layer: string) => ({ layer, param: "gain", min: 0, max: 2 });
    const knob = { id: "k", name: "Gain", value: 0.5, targets: [target(layers[0]?.id ?? ""), target("elsewhere")] };
    const other = { ...knob, id: "o", targets: [target("elsewhere")] };
    const { macros } = savedItem("ab12", "Mine", [], layers, 30, [knob, other]).scene;
    expect(macros).toEqual([{ ...knob, targets: [target(layers[0]?.id ?? "")] }]);
  });

  it("reads old ids and cleans tags", () => {
    expect(fullRef("fx:beat-sync")).toBe("folo/effects:beat-sync");
    expect(fullRef("p1")).toBe("local/my-presets:p1");
    expect(mergeTags(["Pop"], "pop, Party ,")).toEqual(["Pop", "Party"]);
  });
});
