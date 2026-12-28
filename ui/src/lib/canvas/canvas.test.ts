import { createHold } from "./pointer";
import { describe, expect, it } from "vitest";

import { newSegment } from "../logic/segments";
import type { Segment } from "../logic/segment";
import {
  bandCentres,
  boxFromDrag,
  boxOf,
  createSmoother,
  describePart,
  dragSegment,
  fx,
  geometry,
  hitAnalyzer,
  nudgeSegment,
  xf,
  yd,
} from "./analyzer";
import { around, canvasKey, type Arrow } from "./keys";
import { accentOf, fmtHz } from "./paint";
import {
  describePlace,
  hitReference,
  hitZone,
  inRoom,
  MAX_PATH,
  moveInside,
  movePoint,
  moveTarget,
  nudgeTarget,
  outline,
  partsOf,
  placeAt,
  reach,
  simplify,
  toRoom,
  toScreen,
  view,
  withPath,
  type Reference,
  type Target,
} from "./zonemap";
import {
  computeLanes,
  describeTrack,
  dragTrack,
  hitTrack,
  laneY,
  ledGeometry,
  nextAt,
  nudgeTrack,
  settle,
  shiftRow,
  trackHeight,
} from "./track";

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

describe("the arrow keys", () => {
  const right: Arrow = { x: 1, y: 0, coarse: false };
  const up: Arrow = { x: 0, y: 1, coarse: false };
  const flip = (arrow: Arrow): Arrow => ({ x: -arrow.x, y: -arrow.y, coarse: arrow.coarse }) as Arrow;
  const big = (arrow: Arrow): Arrow => ({ ...arrow, coarse: true });
  const key = (name: string, change: Partial<KeyboardEvent> = {}, on = true, inner = false) => {
    let prevented = false;
    const event = {
      key: name,
      shiftKey: false,
      ctrlKey: false,
      altKey: false,
      metaKey: false,
      repeat: false,
      defaultPrevented: false,
      preventDefault: () => void (prevented = true),
      ...change,
    } as unknown as KeyboardEvent;
    const calls: string[] = [];
    const did = (name: string, done = true) => {
      calls.push(name);
      return done;
    };
    const editing = {
      on,
      waiting: !on,
      shown: on,
      start: () => void did("start"),
      end: () => void did("end"),
    };
    canvasKey(event, editing, {
      begin: () => did("begin"),
      arrow: (a) => did(`arrow ${a.x} ${a.y} ${a.coarse}`),
      part: () => did("part"),
      item: (by) => did(`item ${by}`),
      cancel: () => did("cancel", inner),
      ended: () => void did("ended"),
    });
    return { calls, prevented };
  };

  it("are the canvas's, but not with Ctrl, Alt or ⌘, and what does nothing stays the page's", () => {
    expect(key("ArrowUp")).toEqual({ calls: ["arrow 0 1 false"], prevented: true });
    expect(key("ArrowLeft", { shiftKey: true }).calls).toEqual(["arrow -1 0 true"]);
    expect(key("ArrowLeft", { altKey: true })).toEqual({ calls: [], prevented: false });
    expect(key("PageUp").calls).toEqual(["item -1"]);
    // A held Enter doesn't run through the parts, nor click anything
    expect(key("Enter", { repeat: true })).toEqual({ calls: [], prevented: true });
    for (const other of ["Tab", "Delete", "d", "["]) expect(key(other)).toEqual({ calls: [], prevented: false });
  });

  it("scroll the page after a click, until Enter starts editing", () => {
    for (const name of ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "PageUp", "PageDown", " "]) {
      expect(key(name, {}, false)).toEqual({ calls: [], prevented: false });
      expect(key(name, { shiftKey: true }, false)).toEqual({ calls: [], prevented: false });
    }
    // It says which part the keys move, and doesn't go to the next one
    expect(key("Enter", {}, false)).toEqual({ calls: ["start", "begin"], prevented: true });
    // The page's, which clears the selection
    expect(key("Escape", {}, false)).toEqual({ calls: ["cancel"], prevented: false });
  });

  it("end editing by an Escape of its own, after a drag and a part", () => {
    expect(key("Escape", {}, true, true)).toEqual({ calls: ["cancel"], prevented: true });
    expect(key("Escape")).toEqual({ calls: ["cancel", "end", "ended"], prevented: true });
  });

  it("go around a list from its ends", () => {
    expect([around(["a", "b"], "b", 1), around(["a", "b"], "a", -1)]).toEqual(["a", "b"]);
    expect([around(["a", "b"], null, 1), around(["a", "b"], null, -1), around([], null, 1)]).toEqual([
      "a",
      "b",
      undefined,
    ]);
  });

  it("move a box and its edges by steps that survive the rounding, up to a drag's clamps", () => {
    const seg = segment("a");
    const moved = nudgeSegment(seg, "move", right);
    expect(moved.freq_lo).toBe(103);
    expect(moved).toMatchObject({ threshold: -60, ceiling: -20 });
    expect(nudgeSegment(seg, "move", up)).toMatchObject({ freq_lo: 100, threshold: -59.5, ceiling: -19.5 });
    expect(nudgeSegment(seg, "threshold", right).threshold).toBe(-59.5);
    expect(nudgeSegment(seg, "threshold", big(flip(up))).threshold).toBe(-65);
    // Below 1 kHz and above, a step is never rounded away
    for (let hz = 10; hz < 23000;) {
      const next = nudgeSegment(segment("b", { freq_lo: hz, freq_hi: 24000 }), "freq_lo", right).freq_lo;
      expect(next).toBeGreaterThan(hz);
      hz = next;
    }
    const many = (part: Parameters<typeof nudgeSegment>[1], arrow: Arrow): Segment =>
      Array.from({ length: 200 }).reduce<Segment>((s) => nudgeSegment(s, part, big(arrow)), seg);
    expect(many("freq_lo", right).freq_lo).toBe(980);
    expect(many("freq_hi", flip(right)).freq_hi).toBe(102);
    expect(many("threshold", up).threshold).toBe(-21);
    expect(many("ceiling", up).ceiling).toBe(0);
    expect(many("move", up)).toMatchObject({ threshold: -40, ceiling: 0 });
    expect(many("move", right).freq_hi).toBe(24000);
    expect(many("move", flip(right)).freq_lo).toBe(10);
  });

  it("say what a part came to", () => {
    const seg = segment("a", { name: "Lows", freq_hi: 1490 });
    expect(describePart(seg, "move")).toBe("Lows: 100 Hz to 1.49 kHz, −60 to −20 dB");
    expect(describePart(seg, "freq_lo")).toBe("Lows low edge: 100 Hz");
    expect(describePart({ ...seg, trigger: "hits", threshold: 4 }, "threshold")).toBe(
      "Lows threshold: 4 dB above average",
    );
    expect(describeTrack(seg, "move", 1)).toBe("Lows: LED 0 to 9, row 2");
    expect(describeTrack(seg, "end", 1)).toBe("Lows last LED: 9");
  });

  it("move a segment along the strip and its ends, up to a drag's clamps", () => {
    const seg = segment("a", { start: 5, end: 14 });
    expect(nudgeTrack(60, seg, "move", right)).toMatchObject({ start: 6, end: 15 });
    expect(nudgeTrack(60, seg, "move", big(flip(right)))).toMatchObject({ start: 0, end: 9 });
    expect(nudgeTrack(20, seg, "move", big(right))).toMatchObject({ start: 10, end: 19 });
    expect(nudgeTrack(60, seg, "start", big(up))).toMatchObject({ start: 14, end: 14 });
    expect(nudgeTrack(60, seg, "end", big(flip(right)))).toMatchObject({ start: 5, end: 5 });
    expect(nudgeTrack(20, seg, "end", big(right))).toMatchObject({ start: 5, end: 19 });
  });

  it("take a segment to the next row where it fits, as a drop there does", () => {
    const rows = (segments: readonly Segment[] | null) =>
      segments && Object.fromEntries(segments.map((s) => [s.id, s.lane]));
    const a = segment("a", { start: 0, end: 19 });
    const b = segment("b", { start: 10, end: 29 });
    const c = segment("c", { start: 40, end: 49, lane: 1 });
    // Over b, which is in the way, to below it
    expect(rows(shiftRow([a, b], "a", 1))).toEqual({ a: 1, b: 0 });
    // a is in the way of b, and nothing is above it
    expect(shiftRow([a, b], "b", -1)).toBeNull();
    expect(shiftRow([a, b], "b", 1)).toBeNull();
    expect(rows(shiftRow([a, b, c], "c", -1))).toEqual({ a: 0, b: 1, c: 0 });
    expect(rows(shiftRow([a, b, c], "c", 1))).toEqual({ a: 0, b: 1, c: 2 });
    // Alone on its row, it joins the one below
    expect(rows(shiftRow([a, { ...c, start: 30, end: 39 }], "a", 1))).toEqual({ a: 0, c: 0 });
    expect(a.lane).toBe(-1);
    expect(shiftRow([a], "gone", 1)).toBeNull();
  });
});

describe("a light moved by key or number", () => {
  const bounds = { x: 4, y: 4, z: 2.5 };
  const right: Arrow = { x: 1, y: 0, coarse: false };
  const line = {
    id: "l",
    name: "Strip",
    kind: "line",
    geometry: {
      kind: "line",
      path: [
        { x: -1, y: 1, z: 1 },
        { x: 1, y: 1, z: 1 },
      ],
      count: 30,
      positions: [],
    },
  } as unknown as Target;
  const path = (target: Target) => outline(target).points.map((p) => [p.x, p.y]);

  it("goes 5 or 50 cm, whole or by one point", () => {
    expect(partsOf(line)).toEqual([-1, 0, 1]);
    expect(path(nudgeTarget(line, -1, right, bounds))).toEqual([
      [-0.95, 1],
      [1.05, 1],
    ]);
    expect(path(nudgeTarget(line, 1, { x: 0, y: -1, coarse: true }, bounds))).toEqual([
      [-1, 1],
      [1, 0.5],
    ]);
    expect(describePlace(line, 1)).toBe("Strip end: 1.00 m right, 1.00 m forward");
  });

  it("stays inside the room, and one outside may only come back", () => {
    expect(path(moveInside(line, 5, 5, bounds))).toEqual([
      [0, 2],
      [2, 2],
    ]);
    expect(path(placeAt(line, 0, { x: -9, y: 9 }, bounds))[0]).toEqual([-2, 2]);
    const out = moveTarget(line, 2, 0);
    expect(path(moveInside(out, 1, 0, bounds))).toEqual(path(out));
    expect(path(moveInside(out, -1, 0, bounds))).toEqual([
      [0, 1],
      [2, 1],
    ]);
  });

  it("has limits on the 5 cm grid, which a number field counts its steps from", () => {
    expect([reach(4), reach(4.25), reach(4.2), reach(2.3)]).toEqual([2, 2.1, 2.1, 1.15]);
    const odd = { x: 4.25, y: 4.25, z: 2.5 };
    expect(path(placeAt(line, 1, { x: 9, y: 9 }, odd))[1]).toEqual([2.1, 2.1]);
    expect(path(placeAt(line, 0, { x: -9, y: 1 }, odd))[0]).toEqual([-2.1, 1]);
  });

  it("passes no wall in a room off the 10 cm grid", () => {
    const odd = { x: 4.25, y: 4.25, z: 2.5 };
    const at = (x: number, y: number): Target =>
      ({ ...line, geometry: { kind: "point", position: { x, y, z: 1 } } }) as unknown as Target;
    expect(path(nudgeTarget(at(2.1, 0), -1, right, odd))).toEqual([[2.1, 0]]);
    expect(path(moveInside(at(0, 0), 9, -9, odd))).toEqual([[2.1, -2.1]]);
    // On the wall itself, off the 5 cm steps: moving along it doesn't round it through
    expect(path(moveInside(at(2.125, 0), 0, 1, odd))).toEqual([[2.125, 1]]);
    const v = view(448, 448, odd);
    expect(toRoom(v, 9999, 9999)).toEqual({ x: 2.1, y: -2.1 });
    // One that only just fits stays put
    const tight = { ...line, geometry: { ...line.geometry, path: [-2.11, 2.11].map((x) => ({ x, y: 1, z: 1 })) } };
    expect(path(moveInside(tight as Target, 1, 0, odd))).toEqual(path(tight as Target));
  });

  it("longer than the room moves on, by drag and by key, while some of it stays in", () => {
    const long = moveTarget(
      { ...line, geometry: { ...line.geometry, path: [-2.5, 2.5].map((x) => ({ x, y: 1, z: 1 })) } } as Target,
      0,
      0,
    );
    expect(path(moveInside(long, 0.3, 0, bounds))).toEqual([
      [-2.2, 1],
      [2.8, 1],
    ]);
    expect(path(moveInside(long, -1, 0, bounds))[0]).toEqual([-3.5, 1]);
    expect(path(nudgeTarget(long, -1, right, bounds))[0]).toEqual([-2.45, 1]);
    expect(path(moveInside(long, 99, 0, bounds))[0]).toEqual([2, 1]);
    expect(path(moveInside(long, -99, 0, bounds))[1]).toEqual([-2, 1]);
    // Across it, where it fits, the walls hold as for any other
    expect(path(moveInside(long, 0, 9, bounds))[0]).toEqual([-2.5, 2]);
  });
});
