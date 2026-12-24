import { describe, expect, it } from "vitest";

import { newSegment } from "../logic/segments";
import type { Segment } from "../logic/segment";
import { boxOf, dragSegment, drawAnalyzer, drawGrid, dy, fx, geometry, type AnalyzerModel } from "./analyzer";
import { recorder, type Drawn } from "./recorder";
import {
  computeLanes,
  drawLedShapes,
  drawLevelBars,
  drawTrackLayer,
  LANE_GAP,
  LANE_H,
  laneY,
  ledGeometry,
  trackKey,
  type TrackModel,
} from "./track";
import { drawRoom, view, type Reference } from "./zonemap";

const segment = (id: string, change: Partial<Segment> = {}): Segment => ({
  ...newSegment([], 60, { id }, [["#FF0000", "#FF0000"]]),
  name: id,
  freq_lo: 100,
  freq_hi: 1000,
  threshold: -60,
  ceiling: -20,
  start: 0,
  end: 19,
  ...change,
});

/** The alpha of an `rgba(...)`. */
const alphaOf = (color: string): number => Number(/,([\d.]+)\)$/.exec(color)?.[1] ?? NaN);

describe("the analyzer's grid", () => {
  const labels = (width: number): (string | undefined)[] => {
    const { ctx, texts } = recorder();
    drawGrid(ctx, geometry(width, 330));
    return texts();
  };

  it("has a line every 10 dB, a label every 20 and a tick at each frequency", () => {
    const { ctx, drawn, texts } = recorder();
    const g = geometry(1000, 330);
    drawGrid(ctx, g);
    const lines = drawn.filter((d) => d.call === "stroke").map((d) => d.path);
    const across = lines.filter(([from, to]) => from?.[2] === to?.[2]);
    expect(across.map(([from]) => from?.[2])).toEqual(
      Array.from({ length: 11 }, (_, i) => Math.round(dy(g, -100 + i * 10)) + 0.5),
    );
    expect(lines).toHaveLength(11 + 10);
    expect(texts()).toEqual([
      ...["-100", "-80", "-60", "-40", "-20", "0"],
      ...["20", "50", "100", "200", "500", "1k", "2k", "5k", "10k", "20k"],
    ]);
  });

  it("leaves out a frequency that has less than 34 px", () => {
    const narrow = labels(300).slice(6);
    expect(narrow.length).toBeLessThan(10);
    const g = geometry(300, 330);
    const hz = (label: string | undefined): number =>
      label?.endsWith("k") ? Number(label.slice(0, -1)) * 1000 : Number(label);
    const at = narrow.map((label) => fx(g, hz(label)));
    for (let i = 1; i < at.length; i++) expect((at[i] ?? 0) - (at[i - 1] ?? 0)).toBeGreaterThan(33);
  });
});

describe("the analyzer's boxes", () => {
  const g = geometry(644, 330);
  const model = (segments: Segment[], change: Partial<AnalyzerModel> = {}): AnalyzerModel => ({
    segments,
    selected: null,
    levels: {},
    spectrum: null,
    creating: null,
    ...change,
  });
  const draw = (of: AnalyzerModel): ReturnType<typeof recorder> => {
    const made = recorder();
    drawAnalyzer(made.ctx, g, of);
    return made;
  };
  /** The threshold-to-ceiling box, filled second. */
  const box = (drawn: Drawn[]): Drawn => drawn.filter((d) => d.call === "fillRect")[1] as Drawn;
  const a = segment("a");

  it("fill with the level, over a solid threshold and a dashed ceiling", () => {
    const quiet = draw(model([a], { levels: { a: [-90, 0, -90] } }));
    const loud = draw(model([a], { levels: { a: [-30, 1, -40] } }));
    expect(alphaOf(box(loud.drawn).fill)).toBeCloseTo(alphaOf(box(quiet.drawn).fill) + 0.28);
    const { yB, yT } = boxOf(g, a, 0);
    const lineAt = (y: number) =>
      loud.drawn.find((d) => d.call === "stroke" && d.path[0]?.[2] === y && d.path[1]?.[2] === y);
    expect(lineAt(yB)?.dash).toEqual([]);
    expect(lineAt(yT)?.dash).not.toEqual([]);
    // The live level's own line
    expect(lineAt(dy(g, -30))?.stroke).toBe("rgba(255,255,255,0.95)");
  });

  it("dim when off or when another is soloed", () => {
    const at = (segments: Segment[]): number => alphaOf(box(draw(model(segments)).drawn).fill);
    expect(at([segment("a", { enabled: false })])).toBeCloseTo(at([a]) * 0.35);
    expect(at([a, segment("b", { solo: true })])).toBeCloseTo(at([a]) * 0.35);
    // One that is soloed but off dims nobody
    expect(at([a, segment("b", { solo: true, enabled: false })])).toBeCloseTo(at([a]));
  });

  it("draw the selected one last, with four handles", () => {
    const b = segment("b", { freq_lo: 2000, freq_hi: 8000 });
    const { drawn, texts } = draw(model([a, b], { selected: "a" }));
    expect(texts()).toEqual(["b", "a"]);
    expect(drawn.filter((d) => d.call === "fill" && d.path[0]?.[0] === "arc")).toHaveLength(4);
    expect(draw(model([a, b])).drawn.filter((d) => d.path[0]?.[0] === "arc")).toHaveLength(0);
  });

  it("name themselves when wider than 26 px", () => {
    expect(draw(model([a])).texts()).toEqual(["a"]);
    expect(draw(model([segment("a", { freq_hi: 120 })])).texts()).toEqual([]);
  });

  it("round a drag to 3 digits and half a dB, within 10 Hz to 24 kHz", () => {
    const drag = { original: a, base: 0, x: 300, y: 100 };
    expect(dragSegment(g, { ...drag, part: "freq_lo" }, -5000, 0).freq_lo).toBe(10);
    expect(dragSegment(g, { ...drag, part: "freq_hi" }, 5000, 0).freq_hi).toBe(24000);
    const low = dragSegment(g, { ...drag, part: "freq_lo" }, fx(g, 123.456), 0).freq_lo;
    expect(low).toBe(123);
    expect(dragSegment(g, { ...drag, part: "threshold" }, 0, dy(g, -44.8)).threshold).toBe(-45);
    expect(dragSegment(g, { ...drag, part: "threshold" }, 0, dy(g, -44.7)).threshold).toBe(-44.5);
  });

  it("of a hits segment are dragged from the average at the press, wherever it moves since", () => {
    const hits = segment("h", { trigger: "hits", threshold: 4, ceiling: 12 });
    const drag = { original: hits, base: -50, x: 300, y: dy(g, -46), part: "threshold" as const };
    expect(dragSegment(g, drag, 300, dy(g, -44)).threshold).toBe(6);
  });
});

describe("the LED track's drawing", () => {
  const leds = ledGeometry(620, 60);
  const a = segment("a");
  const b = segment("b", { start: 10, end: 29 });
  const model = (change: Partial<TrackModel> = {}): TrackModel => ({
    segments: [a, b],
    selected: null,
    lanes: computeLanes([a, b]),
    dragging: false,
    creating: null,
    ...change,
  });

  it("has rows 28 px high and 6 px apart, and a hint on the empty one", () => {
    expect([LANE_H, LANE_GAP, laneY(1) - laneY(0)]).toEqual([28, 6, 34]);
    const hint = "Drag here to add a segment, or drop one here for a new row";
    const layer = (of: TrackModel): (string | undefined)[] => {
      const { ctx, texts } = recorder();
      drawTrackLayer(ctx, 620, 110, leds, of);
      return texts();
    };
    expect(layer(model())).toContain(hint);
    expect(layer(model({ dragging: true }))).not.toContain(hint);
  });

  it("redraws its layer for what it shows, and moves only the bars for a level", () => {
    const key = trackKey(leds, model());
    expect(trackKey(leds, model({ segments: [{ ...a, gain: 3 }, b] }))).toBe(key);
    expect(trackKey(leds, model({ segments: [{ ...a, end: 18 }, b] }))).not.toBe(key);
    expect(trackKey(leds, model({ selected: "a" }))).not.toBe(key);
    const { ctx, drawn } = recorder();
    drawLevelBars(ctx, leds, model(), { a: [-30, 0.5, -40] });
    expect(drawn.map((d) => d.call)).toEqual(["fillRect"]);
    expect(drawn[0]?.args[2]).toBeCloseTo((20 * leds.cw - 12) * 0.5);
  });

  it("draws every LED unlit, with gaps where there is room", () => {
    const { ctx, drawn } = recorder();
    drawLedShapes(ctx, leds, 44);
    expect(drawn).toHaveLength(60);
    expect(new Set(drawn.map((d) => d.fill))).toEqual(new Set(["#17171f"]));
    const width = (count: number): number => {
      const made = recorder();
      const g = ledGeometry(620, count);
      drawLedShapes(made.ctx, g, 44);
      const xs = (made.drawn[0]?.path ?? []).flatMap(([, x, , to]) => [x, to]).filter((x) => x !== undefined);
      return g.cw - (Math.max(...xs) - Math.min(...xs));
    };
    expect(width(60)).toBeCloseTo(1.5);
    expect(width(150)).toBeCloseTo(0.75);
    expect(width(300)).toBeCloseTo(0);
  });
});

describe("the room map's drawing", () => {
  it("names the reference object, and draws none for none", () => {
    const at = (kind: Reference["kind"]): (string | undefined)[] => {
      const { ctx, texts } = recorder();
      const zero = { x: 0, y: 0, z: 0 };
      drawRoom(ctx, view(400, 400, { x: 4, y: 4, z: 2 }), {
        kind,
        position: zero,
        orientation: { yaw: 30, pitch: 0, roll: 0 },
        size: { width: 1.2, height: 0.7 },
      });
      return texts();
    };
    expect([at("tv"), at("desk"), at("listening"), at("none")]).toEqual([["TV"], ["Desk"], ["You"], []]);
  });
});
