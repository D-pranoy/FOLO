import { readFileSync } from "node:fs";

import { expect, it } from "vitest";

import { WARNING_TEXT, WARNING_TITLE } from "./warning";

it("is the text of ADR-0033", () => {
  const adr = readFileSync(
    new URL("../../../../docs/decisions/ADR-0033-flash-limiter-off-by-default.md", import.meta.url),
    "utf8",
  );
  const quoted = adr.split("\n").find((line) => line.trim().startsWith(">"));
  expect(quoted?.trim()).toBe(`> **${WARNING_TITLE}** ${WARNING_TEXT}`);
});
