import { createHold } from "./pointer";
import { describe, expect, it } from "vitest";

import { newSegment } from "../logic/segments";
import type { Segment } from "../logic/segment";
import {
  bandCentres,
  boxFromDrag,
  boxOf,
  createSmoother,
  dragSegment,
  fx,
  geometry,
  hitAnalyzer,
  xf,
  yd,
} from "./analyzer";
import { accentOf, fmtHz } from "./paint";
import {
  hitReference,
  hitZone,
  inRoom,
  MAX_PATH,
  movePoint,
  moveTarget,
  outline,
  simplify,
  toRoom,
  toScreen,
  view,
  withPath,
  type Reference,
  type Target,
} from "./zonemap";
import { computeLanes, dragTrack, hitTrack, laneY, ledGeometry, nextAt, settle, trackHeight } from "./track";

function segment(id: string, change: Partial<Segment> = {}): Segment {
  return {
    ...newSegment([], 60, { id }, [["#FF0000", "#0000FF"]]),
    freq_lo: 100,
    freq_hi: 1000,
    threshold: -60,
    ceiling: -20,
    start: 0,
    end: 9,
    lane: -1,
    ...change,
  };
}

const g = geometry(644, 330);

describe("analyzer axes", () => {
  it("are logarithmic in frequency and linear in dB", () => {
    expect(fx(g, 20)).toBeCloseTo(g.x0);
    expect(fx(g, 20000)).toBeCloseTo(g.x0 + g.w);
    expect(xf(g, fx(g, 440))).toBeCloseTo(440);
    expect(yd(g, g.y0)).toBe(0);
    expect(yd(g, g.y0 + g.h)).toBe(-100);
    const centres = bandCentres(192);
    expect(centres[0]).toBeGreaterThan(20);
    expect(centres[191]).toBeLessThan(20000);
    expect(fmtHz(80)).toBe("80 Hz");
    expect(fmtHz(2500)).toBe("2.5 kHz");
    expect(accentOf(["#000010"])[2]).toBeGreaterThan(16);
  });

  it("smooth the spectrum: up at once, down by 0.35, peaks by 0.6 dB", () => {
    const smoother = createSmoother();
    smoother.push([-20]);
    smoother.push([-60]);
    expect(smoother.value()?.smooth[0]).toBeCloseTo(-34);
    expect(smoother.value()?.peaks[0]).toBeCloseTo(-20.6);
    smoother.push([-10]);
    expect(smoother.value()?.smooth[0]).toBeCloseTo(-10);
    smoother.clear();
    expect(smoother.value()).toBeNull();
  });
});

describe("analyzer boxes", () => {
  const seg = segment("a");
  const box = boxOf(g, seg, 0);
  const mid = { x: (box.x0 + box.x1) / 2, y: (box.yT + box.yB) / 2 };
  const hit = (x: number, y: number, reach = 6): string | undefined =>
    hitAnalyzer(g, [seg], null, {}, x, y, reach)?.part;

  it("are hit with threshold first, then ceiling, edges and the body", () => {
    expect(hit(mid.x, box.yB)).toBe("threshold");
    expect(hit(mid.x, box.yT)).toBe("ceiling");
    expect(hit(box.x0, mid.y)).toBe("freq_lo");
    expect(hit(box.x1, mid.y)).toBe("freq_hi");
    expect(hit(mid.x, mid.y)).toBe("move");
    expect(hit(box.x0 - 10, mid.y)).toBeUndefined();
    expect(hit(box.x0 - 10, mid.y, 16)).toBe("freq_lo");
  });

  it("of a hits segment sit on the live average, and the selected one wins", () => {
    const hits = segment("h", { trigger: "hits", threshold: 4, ceiling: 12 });
    const levels = { h: [-30, 0.5, -50] };
    const b = boxOf(g, hits, -50);
    const found = hitAnalyzer(g, [hits, seg], "h", levels, (b.x0 + b.x1) / 2, b.yB, 6);
    expect(found).toMatchObject({ part: "threshold", segment: { id: "h" } });
  });

  it("clamp and round what a drag does", () => {
    const drag = { original: seg, base: 0, x: mid.x, y: mid.y };
    expect(dragSegment(g, { ...drag, part: "freq_lo" }, g.x0 + g.w, 0).freq_lo).toBe(980);
    expect(dragSegment(g, { ...drag, part: "freq_hi" }, 0, 0).freq_hi).toBe(102);
    expect(dragSegment(g, { ...drag, part: "threshold" }, 0, g.y0).threshold).toBe(-21);
    expect(dragSegment(g, { ...drag, part: "ceiling" }, 0, g.y0 + g.h).ceiling).toBe(-59);
    const moved = dragSegment(g, { ...drag, part: "move" }, mid.x + 100, mid.y - 30);
    expect(moved.freq_hi / moved.freq_lo).toBeCloseTo(10, 1);
    expect(moved.ceiling - moved.threshold).toBe(40);
    expect(moved.threshold).toBeGreaterThan(seg.threshold);
    expect(seg.freq_lo).toBe(100);
  });

  it("are created by a drag of at least 8 px, with default levels for a flat one", () => {
    expect(boxFromDrag(g, 100, 100, 107, 200)).toBeNull();
    expect(boxFromDrag(g, 300, 100, 200, 101)).toMatchObject({ threshold: -60, ceiling: -25 });
    const made = boxFromDrag(g, 200, 250, 300, 50);
    expect(made?.ceiling).toBeGreaterThan(made?.threshold ?? 0);
    expect(made?.freq_hi).toBeGreaterThan(made?.freq_lo ?? Infinity);
  });
});

describe("the LED track", () => {
  const leds = ledGeometry(620, 60);
  const a = segment("a", { start: 0, end: 19 });
  const b = segment("b", { start: 10, end: 29 });
  const lanes = computeLanes([a, b]);
  const at = (led: number): number => leds.x(led);

  it("puts overlapping segments on rows and keeps an empty one", () => {
    expect(lanes).toEqual({ lanes: { a: 0, b: 1 }, count: 2 });
    expect(trackHeight(2)).toBe(laneY(3) + 2);
    expect(leds.index(at(59) + 500)).toBe(59);
    expect(leds.edge(at(60) + 500)).toBe(60);
  });

  it("resizes at the ends and moves in the middle", () => {
    const hit = (x: number, y: number) => hitTrack(leds, lanes, [a, b], null, x, y);
    expect(hit(at(0) + 2, laneY(0) + 5)?.part).toBe("start");
    expect(hit(at(20) - 2, laneY(0) + 5)?.part).toBe("end");
    expect(hit(at(10), laneY(0) + 5)?.part).toBe("move");
    expect(hit(at(10), laneY(2) + 5)).toBeNull();
    // Without a row a segment is on the empty one, for hit testing as for drawing
    const bare = { lanes: {}, count: 2 };
    expect(hitTrack(leds, bare, [a], null, at(5), laneY(2) + 5)?.segment.id).toBe("a");
  });

  it("snaps edges to LEDs and keeps the length when moving", () => {
    const drag = { original: a, base: lanes, x: at(5) };
    expect(dragTrack(leds, { ...drag, part: "start" }, at(100), 0).segment.start).toBe(19);
    expect(dragTrack(leds, { ...drag, part: "end" }, at(25) + 1, 0).segment.end).toBe(24);
    const moved = dragTrack(leds, { ...drag, part: "move" }, at(65), laneY(2) + 3);
    expect(moved.segment).toMatchObject({ start: 40, end: 59 });
    expect(moved.row).toBe(2);
    expect(moved.lanes.lanes["b"]).toBe(1);
  });

  it("pins the rows after a drag, without touching the originals", () => {
    const moved = { ...a, start: 30, end: 49 };
    const next = settle([a, b], lanes, moved, 1);
    expect(next.map((s) => [s.id, s.lane, s.start])).toEqual([
      ["a", 0, 30],
      ["b", 0, 10],
    ]);
    expect(a.lane).toBe(-1);
  });

  it("cycles the selection through the segments under an LED", () => {
    expect(nextAt([a, b], 15, null)).toBe("a");
    expect(nextAt([a, b], 15, "a")).toBe("b");
    expect(nextAt([a, b], 15, "b")).toBe("a");
    expect(nextAt([a, b], 50, "a")).toBeNull();
  });
});

describe("the zone map", () => {
  const bounds = { x: 4, y: 4, z: 2.5 };
  const v = view(448, 448, bounds);
  const line: Target = {
    id: "l",
    name: "Strip",
    kind: "line",
    provider: {},
    geometry: {
      kind: "line",
      path: [
        { x: -1, y: 1, z: 1 },
        { x: 1, y: 1, z: 1 },
      ],
      count: 30,
      positions: [{ x: 0, y: 1, z: 1 }],
    },
    capabilities: {},
    calibration: {},
  } as unknown as Target;

  it("maps metres from the middle, forward up, snapped and inside the room", () => {
    expect(toScreen(v, { x: 0, y: 0 })).toEqual([224, 224]);
    expect(toScreen(v, { x: 1, y: 1 })).toEqual([324, 124]);
    expect(toRoom(v, 326, 121)).toEqual({ x: 1, y: 1.05 });
    expect(toRoom(v, 9999, -9999)).toEqual({ x: 2, y: 2 });
  });

  it("hits a line's ends before its body", () => {
    expect(hitZone(v, [line], null, 124, 124, 6)).toEqual({ id: "l", point: 0 });
    expect(hitZone(v, [line], null, 224, 126, 6)).toEqual({ id: "l", point: -1 });
    expect(hitZone(v, [line], null, 224, 200, 6)).toBeNull();
  });

  it("moves a whole light, or one end, which drops imported positions", () => {
    const moved = moveTarget(line, 0.5, -1);
    expect(outline(moved).points[0]).toEqual({ x: -0.5, y: 0, z: 1 });
    expect(moved.geometry.kind === "line" && moved.geometry.positions[0]).toEqual({ x: 0.5, y: 0, z: 1 });
    const bent = movePoint(line, 1, { x: 1, y: 2 });
    expect(bent.geometry.kind === "line" && [bent.geometry.path[1], bent.geometry.positions]).toEqual([
      { x: 1, y: 2, z: 1 },
      [],
    ]);
  });
});

describe("a drawn line", () => {
  const corner = [
    ...Array.from({ length: 20 }, (_, i) => ({ x: -1 + i * 0.1, y: 0.02 * (i % 2) })),
    ...Array.from({ length: 11 }, (_, i) => ({ x: 1, y: i * 0.1 })),
  ];
  const line = {
    id: "l",
    kind: "line",
    geometry: { kind: "line", path: [{ x: 0, y: 0, z: 2 }], count: 30, positions: [{ x: 9, y: 9, z: 9 }] },
  } as unknown as Target;

  it("keeps its corners and loses the shake of the hand", () => {
    expect(simplify(corner)).toEqual([
      { x: -1, y: 0 },
      { x: 1, y: 0 },
      { x: 1, y: 1 },
    ]);
    const circle = Array.from({ length: 2000 }, (_, i) => ({
      x: 40 * Math.cos((i * Math.PI) / 1000),
      y: 40 * Math.sin((i * Math.PI) / 1000),
    }));
    expect(simplify(circle).length).toBeLessThanOrEqual(MAX_PATH);
    expect(simplify(circle).length).toBeGreaterThan(8);
  });

  it("takes the light's path from its first element on, at its height", () => {
    const next = withPath(line, corner);
    expect(next?.geometry).toEqual({
      kind: "line",
      count: 30,
      positions: [],
      path: [
        { x: -1, y: 0, z: 2 },
        { x: 1, y: 0, z: 2 },
        { x: 1, y: 1, z: 2 },
      ],
    });
    // A tap draws nothing
    expect(withPath(line, [corner[0] ?? { x: 0, y: 0 }, { ...corner[0] } as { x: number; y: number }])).toBeNull();
  });
});

describe("the reference object on the map", () => {
  const v = view(448, 448, { x: 4, y: 4, z: 2.5 });
  const tv = (yaw: number): Reference => ({
    kind: "tv",
    position: { x: 0, y: 1, z: 1 },
    orientation: { yaw, pitch: 0, roll: 0 },
    size: { width: 2, height: 1 },
  });

  it("is hit where it is drawn, turned or not", () => {
    // 100 px a metre, the TV's middle at 224, 124
    expect(hitReference(v, tv(0), 224 + 95, 124, 0)).toBe(true);
    expect(hitReference(v, tv(0), 224, 124 + 95, 0)).toBe(false);
    expect(hitReference(v, tv(90), 224, 124 + 95, 0)).toBe(true);
    // A turn is counter-clockwise from above, so its right end goes to the front
    expect(hitReference(v, tv(45), 224 + 60, 124 - 60, 0)).toBe(true);
    expect(hitReference(v, tv(45), 224 + 60, 124 + 60, 0)).toBe(false);
    expect(hitReference(v, { ...tv(0), kind: "none" }, 224, 124, 16)).toBe(false);
  });

  it("stays in the room", () => {
    expect(inRoom({ x: 4, y: 4, z: 2 }, { x: 5, y: -0.51 })).toEqual({ x: 2, y: -0.5 });
  });
});

describe("a canvas's drag", () => {
  it("is one pointer's until that pointer ends it", () => {
    let open = 0;
    const start = () => {
      open++;
      return () => void open--;
    };
    const hold = createHold();
    expect(hold.take(1, start)).toBe(true);
    expect(hold.take(2, start)).toBe(false);
    expect([hold.owns(1), hold.owns(2), open]).toEqual([true, false, 1]);
    hold.drop();
    hold.drop();
    expect(open).toBe(0);
  });
});
