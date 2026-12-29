import { expect, it } from "vitest";

import { FLOWS } from "./flows";

it.each(Object.entries(FLOWS))("shows the warning in the %s's first run, before anything is set up", (_, steps) => {
  expect(steps.slice(0, 2).map((s) => [s.id, !!s.required])).toEqual([
    ["welcome", false],
    ["warning", true],
  ]);
});
