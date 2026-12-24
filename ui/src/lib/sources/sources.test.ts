import { describe, expect, it } from "vitest";

import type { Source } from "../stores/source";
import { link, listed, move, screenRows, sourceName, withScreen, type ScreenInput } from "./sources";

const source = (id: string, name = id): Source => ({
  id,
  name,
  role: "owner",
  public_key: "",
  surfaces: [],
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
});

const screen = (id: string, enabled: boolean): ScreenInput => ({
  id,
  enabled,
  profile: "video",
  black_bars: { preset: "auto", mode: "default", threshold: 0.05 },
});

describe("listed", () => {
  it("puts the node's own engine first, saved or not", () => {
    expect(listed([source("a")], source("local")).map((s) => s.id)).toEqual(["local", "a"]);
    expect(listed([source("a"), source("local", "Saved")], source("local")).map((s) => s.name)).toEqual(["Saved", "a"]);
    expect(listed([source("a")], undefined).map((s) => s.id)).toEqual(["a"]);
  });

  it("names them, the unknown ones too", () => {
    expect(sourceName([], "local")).toBe("This computer");
    expect(sourceName([source("a", "Desk PC")], "a")).toBe("Desk PC");
    expect(sourceName([], "gone")).toBe("Unknown source (gone)");
  });
});

describe("move", () => {
  it("moves one place and stops at the ends", () => {
    expect(move(["a", "b", "c"], 1, -1)).toEqual(["b", "a", "c"]);
    expect(move(["a", "b", "c"], 1, 1)).toEqual(["a", "c", "b"]);
    expect(move(["a", "b"], 0, -1)).toEqual(["a", "b"]);
    expect(move(["a", "b"], 1, 1)).toEqual(["a", "b"]);
  });
});

describe("link and screens", () => {
  it("says how a source is linked", () => {
    expect(link("connected").status).toBe("ok");
    expect(link(undefined).label).toBe("No status");
  });

  it("keeps the choice for a screen that is away", () => {
    const found = [{ id: "one", name: "Display", width: 2560, height: 1440, primary: true }];
    const rows = screenRows([screen("two", true)], found);
    expect(rows.map((r) => [r.name, r.present, r.input.enabled])).toEqual([
      ["Display (2560×1440)", true, false],
      ["two", false, true],
    ]);
  });

  it("replaces a screen or adds it", () => {
    expect(withScreen([screen("one", false)], screen("one", true))).toEqual([screen("one", true)]);
    expect(withScreen([], screen("one", true))).toHaveLength(1);
  });
});
