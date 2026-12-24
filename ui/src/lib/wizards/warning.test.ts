import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { FLOWS } from "./flows";
import { WARNING_TEXT, WARNING_TITLE, withAnswer } from "./warning";
import { complete, current, skipAll, START, type Progress } from "./wizard";

it("is the text of ADR-0033", () => {
  const adr = readFileSync(
    new URL("../../../../docs/decisions/ADR-0033-flash-limiter-off-by-default.md", import.meta.url),
    "utf8",
  );
  const quoted = adr.split("\n").find((line) => line.trim().startsWith(">"));
  expect(quoted?.trim()).toBe(`> **${WARNING_TITLE}** ${WARNING_TEXT}`);
});

describe("the node's answer in a browser's first run", () => {
  const steps = FLOWS.controller;
  const finished: Progress = { ...START, done: steps.map((s) => s.id), closed: true };
  const left: Progress = { ...skipAll(steps, complete(steps, START)), closed: true, done: ["warning"] };

  it("opens a finished one at the warning, and closes it with the answer", () => {
    for (const kept of [finished, left]) {
      const open = withAnswer(kept, false);
      expect(open.closed).toBe(false);
      expect(current(steps, open).id).toBe("warning");
      expect(complete(steps, open).closed).toBe(true);
    }
  });

  it("goes back to the warning from a later step, and on from there", () => {
    const later: Progress = { ...START, at: "audio", done: ["welcome", "warning", "role"] };
    const open = withAnswer(later, false);
    expect(current(steps, open).id).toBe("warning");
    expect(current(steps, complete(steps, open)).id).toBe("audio");
  });

  it("leaves a new one alone until the warning is reached", () => {
    expect(withAnswer(START, false)).toBe(START);
  });

  it("doesn't ask a new browser again", () => {
    const next = complete(steps, withAnswer(START, true));
    expect(current(steps, next).id).toBe("role");
    expect(skipAll(steps, withAnswer(START, true)).closed).toBe(true);
    expect(withAnswer(finished, true)).toBe(finished);
  });
});
