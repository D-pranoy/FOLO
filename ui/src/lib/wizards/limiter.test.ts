import { describe, expect, it, vi } from "vitest";

import type { Session } from "../stores/session";
import { limitZones, owed } from "./limiter";

function zonesWith(enabled: Record<string, boolean>, saved = true) {
  const doc = {
    zones: Object.entries(enabled).map(([id, on]) => ({ id, flash_limiter: { enabled: on } })),
  };
  const edit = vi.fn((_: string, change: (d: typeof doc) => void) => change(doc));
  const zones = { value: doc, edit, flush: vi.fn(async () => saved) };
  return { doc, edit, zones: zones as unknown as Session["zones"] };
}

describe("the flash limiter choice", () => {
  it("reaches only the zones it hasn't", () => {
    expect(owed([{ id: "a" }, { id: "b" }], ["a"])).toEqual(["b"]);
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
