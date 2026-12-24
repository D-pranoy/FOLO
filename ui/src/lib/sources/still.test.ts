import { expect, it } from "vitest";

import { createStill, placeOf } from "./still";

it("counts only after a while in one place", () => {
  const still = createStill(1000);
  expect([still("a", 5000), still("a", 5999), still("a", 6000)]).toEqual([false, false, true]);
});

it("starts over whenever it moves, also at the press itself", () => {
  const still = createStill(1000);
  still("a", 0);
  expect(still("a", 1000)).toBe(true);
  expect(still("b", 1001)).toBe(false);
  // Back again is a move too
  expect(still("a", 1500)).toBe(false);
  expect(still("a", 2499)).toBe(false);
  expect(still("a", 2500)).toBe(true);
});

it("tells places and what they are about apart", () => {
  const at = (top: number): Element =>
    ({ getBoundingClientRect: () => ({ left: 1, top, width: 3, height: 4 }) }) as unknown as Element;
  expect(placeOf(at(2), "012345")).toBe(placeOf(at(2.2), "012345"));
  expect(new Set([placeOf(at(2), "1"), placeOf(at(3), "1"), placeOf(at(2), "2")]).size).toBe(3);
});
