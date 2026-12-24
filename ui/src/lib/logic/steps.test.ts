import { expect, test } from "vitest";

import { stepped } from "./steps";

test("a plain slider moves by its step, onto its own steps, and stops at the ends", () => {
  const scale = { min: 0, max: 1, step: 0.05 };
  expect(stepped(0.1, 1, scale)).toBe(0.15);
  expect(stepped(0.15, -1, scale)).toBe(0.1);
  // A typed value between two steps goes to the next one
  expect(stepped(0.12, 1, scale)).toBe(0.15);
  expect(stepped(0.12, -1, scale)).toBe(0.1);
  expect(stepped(1, 1, scale)).toBe(1);
  expect(stepped(0, -1, scale)).toBe(0);
});

test("a logarithmic slider moves by a share of its track, and by a step at least", () => {
  const [min, max] = [10, 24000];
  const curve = {
    place: (v: number) => Math.log(v / min) / Math.log(max / min),
    at: (p: number) => min * Math.pow(max / min, p),
  };
  const scale = { min, max, step: 1, curve };
  const up = stepped(5000, 1, scale);
  expect(up).toBeGreaterThan(5300);
  expect(up).toBeLessThan(5500);
  expect(stepped(up, -1, scale)).toBeCloseTo(5000, 0);
  expect(stepped(10, 1, scale)).toBe(11);
  expect(stepped(24000, 1, scale)).toBe(24000);
  expect(stepped(10, -1, scale)).toBe(10);
});

test("a curve that is flat at its start still leaves it", () => {
  const curve = {
    place: (v: number) => Math.pow(v / 2000, 1 / 2.5),
    at: (p: number) => Math.round(2000 * Math.pow(p, 2.5)),
  };
  expect(stepped(0, 1, { min: 0, max: 2000, step: 1, curve })).toBe(1);
});
