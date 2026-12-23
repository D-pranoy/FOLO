import { describe, expect, it, vi } from "vitest";

import type { Session } from "../stores/session";
import { limitAll, limitZones, NO_CHOICE, noted, owed, present } from "./limiter";

function zonesWith(enabled: Record<string, boolean>, saved = true) {
  const doc = {
    zones: Object.entries(enabled).map(([id, on]) => ({ id, flash_limiter: { enabled: on } })),
  };
  const edit = vi.fn((_: string, change: (d: typeof doc) => void) => change(doc));
  const zones = { value: doc, edit, flush: vi.fn(async () => saved) };
  return { doc, edit, zones: zones as unknown as Session["zones"] };
}

describe("the flash limiter choice", () => {
  const zones = [{ id: "a" }, { id: "b" }];

  it("reaches on its own only the zones it hasn't", () => {
    expect(owed(zones, { on: true, zones: ["a"] })).toEqual(["b"]);
    expect(owed(zones, NO_CHOICE)).toEqual([]);
  });

  it("limits every zone at the button, those limited once before too", async () => {
    const { doc, zones } = zonesWith({ a: false, b: false });
    expect(await limitAll(zones)).toEqual(["a", "b"]);
    expect(doc.zones.map((z) => z.flash_limiter.enabled)).toEqual([true, true]);
  });

  it("says when the button's change couldn't be saved", async () => {
    expect(await limitAll(zonesWith({ a: false }, false).zones)).toBeNull();
  });

  it("limits a zone made again under an old id", () => {
    const choice = { on: true, zones: ["a", "b"] };
    const without = present(choice, [{ id: "a" }]);
    expect(owed(zones, without)).toEqual(["b"]);
    expect(present(choice, zones)).toBe(choice);
  });

  it("stays taken back when a save ends afterwards", () => {
    expect(noted(NO_CHOICE, ["a"])).toEqual({ on: false, zones: ["a"] });
  });

  it("switches on what is off, and leaves what is on", async () => {
    const { doc, edit, zones } = zonesWith({ a: false, b: true });
    expect(await limitZones(zones, ["a", "b"])).toBe(true);
    expect(doc.zones.map((z) => z.flash_limiter.enabled)).toEqual([true, true]);
    expect(edit).toHaveBeenCalledTimes(1);
  });

  it("says when it couldn't be saved", async () => {
    expect(await limitZones(zonesWith({ a: false }, false).zones, ["a"])).toBe(false);
  });
});
