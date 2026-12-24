import { describe, expect, it } from "vitest";

import { nudged, position, STEPS, valueAt, type Scale } from "./slider";

const speed: Scale = { min: 0, max: 2000, step: 1, scale: 1, log: false, power: 2.5 };
const hz: Scale = { min: 10, max: 24000, step: 1, scale: 1, log: true, power: 0 };
const percent: Scale = { min: 0, max: 1, step: 0.01, scale: 100, log: false, power: 0 };

describe("a slider's scale", () => {
  it("finds the value of each position again", () => {
    for (const s of [speed, hz]) {
      expect([valueAt(s, 0), valueAt(s, STEPS)]).toEqual([s.min, s.max]);
      for (const v of [50, 300, 1900]) expect(valueAt(s, position(s, v))).toBeCloseTo(v, 6);
    }
    expect([position(percent, 0.4), valueAt(percent, 40)]).toEqual([40, 0.4]);
  });

  it("changes with every arrow key, from one end to the other", () => {
    for (const s of [speed, hz]) {
      for (const by of [1, -1] as const) {
        const end = by > 0 ? s.max : s.min;
        let presses = 0;
        for (let v = by > 0 ? s.min : s.max; v !== end; presses++) {
          const next = nudged(s, v, by);
          expect((next - v) * by).toBeGreaterThan(0);
          v = next;
        }
        expect(presses).toBeLessThanOrEqual(STEPS * 1.5);
        expect(nudged(s, end, by)).toBe(end);
      }
    }
  });
});
