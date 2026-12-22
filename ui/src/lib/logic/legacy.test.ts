// The ports against what web/studio.js answers to the same inputs. The answers
// are recorded in fixtures/legacy.json by scripts/record-logic.mjs.
import { readFileSync } from "node:fs";

import { describe, expect, test } from "vitest";

import { record } from "../../../scripts/record-logic.mjs";
import { formatSeconds, idleStep } from "./ambient";
import { percentFromScale, scaleFromPercent } from "./brightness";
import { COLOUR_RANGES, segmentsIn } from "./colour-ranges";
import { computeLanes, pinLanes, settleLanes, type Lanes } from "./lanes";
import { dbLimits, enforce, switchTrigger, type Trigger } from "./limits";
import { matchesPreset, matchesReactivePreset, type ReactivePreset } from "./preset-match";
import type { Segment } from "./segment";
import { addKind, autoSplit, freeLedRange, kindOf, newSegment, type Kind } from "./segments";

interface Case<I, O> {
  input: I;
  output: O;
}

interface Recorded {
  limits: Case<{ trigger: Trigger }, ReturnType<typeof dbLimits>>[];
  enforce: Case<{ leds: number; seg: Segment; key: keyof Segment | null }, Segment>[];
  trigger: Case<{ leds: number; seg: Segment; trigger: Trigger; average: number | null }, Segment>[];
  lanes: Case<
    { segments: Segment[]; dragged: Segment[]; id: string | null; row: number },
    { computed: Lanes; settled: Segment[]; base: Lanes; pinned: Segment[] }
  >[];
  kind: Case<Segment, Kind>[];
  add: Case<
    { leds: number; segments: Segment[]; selected: string | null; kind: Kind; palettes: string[][] },
    { range: [number, number]; added: Segment[] | null; segment: Segment }
  >[];
  split: Case<{ count: number; leds: number; colors: string[] }, Segment[]>[];
  brightness: { fromPercent: Case<number, number>[]; fromScale: Case<number, number>[] };
  colour: Case<Segment[], string[][]>[];
  reactive: Case<{ seg: Segment; preset: ReactivePreset; keep: boolean }, boolean>[];
  preset: Case<{ segments: Segment[]; built: Segment[] }, boolean>[];
  idle: Case<number, { step: number; text: string }>[];
}

const recorded = JSON.parse(readFileSync(new URL("fixtures/legacy.json", import.meta.url), "utf8")) as Recorded;

// What a port returns, as the recording holds it (no undefined fields)
const plain = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

// The studio numbers new segments id1, id2, ...
function ids(): () => string {
  let n = 0;
  return () => `id${++n}`;
}

test("the recording is what web/studio.js answers now", () => {
  expect(recorded).toEqual(record());
});

test("dbLimits, the beat trigger included", () => {
  for (const { input, output } of recorded.limits) expect(dbLimits(input)).toEqual(output);
});

test("enforce", () => {
  for (const { input, output } of recorded.enforce) {
    const seg = structuredClone(input.seg);
    enforce(seg, input.key, input.leds);
    expect(seg).toEqual(output);
  }
});

test("switching the trigger", () => {
  for (const { input, output } of recorded.trigger) {
    const seg = structuredClone(input.seg);
    // -60 stands in for an average the engine hasn't sent yet
    switchTrigger(seg, input.trigger, input.average ?? -60, input.leds);
    expect(seg).toEqual(output);
  }
});

test("computeLanes, settleLanes and pinLanes", () => {
  for (const { input, output } of recorded.lanes) {
    expect(computeLanes(input.segments, input.id)).toEqual(output.computed);
    const settled = structuredClone(input.segments);
    settleLanes(settled, input.id);
    expect(settled).toEqual(output.settled);
    const base = computeLanes(input.segments);
    expect(base).toEqual(output.base);
    const pinned = structuredClone(input.dragged);
    pinLanes(pinned, base, input.id, input.row);
    expect(pinned).toEqual(output.pinned);
  }
});

test("kindOf", () => {
  for (const { input, output } of recorded.kind) expect(kindOf(input)).toBe(output);
});

describe("placement", () => {
  test("freeLedRange", () => {
    for (const { input, output } of recorded.add) {
      expect(freeLedRange(input.segments, input.leds)).toEqual(output.range);
    }
  });

  test("addKind, leaving the given list alone", () => {
    for (const { input, output } of recorded.add) {
      const before = structuredClone(input.segments);
      const result = addKind(before, input.kind, input.leds, input.selected, "id1");
      expect(plain(result?.segments ?? null)).toEqual(output.added);
      expect(before).toEqual(input.segments);
    }
  });

  test("newSegment", () => {
    for (const { input, output } of recorded.add) {
      const seg = newSegment(input.segments, input.leds, { id: "id1" }, input.palettes);
      expect(plain(seg)).toEqual(output.segment);
    }
  });

  test("autoSplit", () => {
    for (const { input, output } of recorded.split) {
      expect(autoSplit(input.count, input.leds, input.colors, ids())).toEqual(output);
    }
  });
});

test("perceptual brightness", () => {
  for (const { input, output } of recorded.brightness.fromPercent) expect(scaleFromPercent(input)).toBe(output);
  for (const { input, output } of recorded.brightness.fromScale) expect(percentFromScale(input)).toBe(output);
});

test("colour-range membership", () => {
  for (const { input, output } of recorded.colour) {
    expect(COLOUR_RANGES.map(([, lo, hi]) => segmentsIn(input, lo, hi).map((s) => s.id))).toEqual(output);
  }
});

test("reactive preset matching, beats included", () => {
  for (const { input, output } of recorded.reactive) {
    expect(matchesReactivePreset(input.seg, input.preset, input.keep)).toBe(output);
  }
});

test("preset matching", () => {
  for (const { input, output } of recorded.preset) expect(matchesPreset(input.segments, input.built)).toBe(output);
});

test("the ambient light's switch-after steps", () => {
  for (const { input, output } of recorded.idle) {
    expect({ step: idleStep(input), text: formatSeconds(input) }).toEqual(output);
  }
});
