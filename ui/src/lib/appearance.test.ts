import { afterEach, expect, test, vi } from "vitest";

import { applyAppearance, reduceTransparency, setReduceTransparency } from "./appearance";

function fakeBrowser(storage: Partial<Storage>): Set<string> {
  const attributes = new Set<string>();
  vi.stubGlobal("localStorage", storage);
  vi.stubGlobal("document", {
    documentElement: {
      toggleAttribute: (name: string, on: boolean) => (on ? attributes.add(name) : attributes.delete(name)),
    },
  });
  return attributes;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

test("the setting is remembered and applied to the document", () => {
  const stored = new Map<string, string>();
  const attributes = fakeBrowser({
    getItem: (key) => stored.get(key) ?? null,
    setItem: (key, value) => void stored.set(key, value),
  });
  expect(reduceTransparency()).toBe(false);
  setReduceTransparency(true);
  expect(stored.get("studio.reduceTransparency")).toBe("1");
  expect(attributes.has("data-reduce-transparency")).toBe(true);
  applyAppearance();
  expect(attributes.has("data-reduce-transparency")).toBe(true);
  setReduceTransparency(false);
  expect(attributes.size).toBe(0);
});

test("blocked storage still applies the setting", () => {
  const blocked = (): never => {
    throw new Error("blocked");
  };
  const attributes = fakeBrowser({ getItem: blocked, setItem: blocked });
  expect(reduceTransparency()).toBe(false);
  setReduceTransparency(true);
  expect(attributes.has("data-reduce-transparency")).toBe(true);
});
