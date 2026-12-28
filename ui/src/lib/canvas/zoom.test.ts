import { describe, expect, it } from "vitest";

import { ledGeometry, PAD, trackKey, WHOLE, type TrackModel } from "./track";
import { cameraAt, createPinch, fitSpan, MAX_MAP_ZOOM, maxSpanZoom, spanAt, wheelFactor, wheelPan } from "./zoom";
import { drawTargets, HOME, toRoom, toScreen, view, type Target } from "./zonemap";

const WIDTH = 620;
const LEDS = 60;

describe("the fingers on a canvas", () => {
  it("pinch when the second lands, however far the first has moved", () => {
    const pinch = createPinch();
    expect(pinch.down(1, { x: 100, y: 50 })).toBe(false);
    expect(pinch.move(1, { x: 160, y: 50 })).toBeNull();
    expect(pinch.move(1, { x: 104, y: 50 })).toBeNull();
    expect(pinch.down(2, { x: 200, y: 50 })).toBe(true);
    const move = pinch.move(2, { x: 296, y: 50 });
    expect(move?.factor).toBeCloseTo(2);
    expect(move?.from.x).toBe(152);
    expect(move?.to.x).toBe(200);
  });

  it("don't drag with the one left of a pinch, and can pinch again with it", () => {
    const pinch = createPinch();
    pinch.down(1, { x: 100, y: 50 });
    pinch.down(2, { x: 200, y: 50 });
    pinch.up(2);
    expect(pinch.move(1, { x: 150, y: 50 })).toBeNull();
    expect(pinch.pinching).toBe(true);
    expect(pinch.down(3, { x: 250, y: 50 })).toBe(true);
    expect(pinch.move(3, { x: 350, y: 50 })?.factor).toBeCloseTo(2);
    pinch.up(1);
    pinch.up(3);
    expect(pinch.pinching).toBe(false);
    expect(pinch.down(4, { x: 0, y: 0 })).toBe(false);
  });

  it("don't jump when they meet", () => {
    const pinch = createPinch();
    pinch.down(1, { x: 100, y: 50 });
    pinch.down(2, { x: 100, y: 50 });
    expect(pinch.move(2, { x: 101, y: 50 })?.factor).toBe(1);
  });
});

describe("the zoomed track", () => {
  it("is the whole strip at first, as it was without a zoom", () => {
    const g = ledGeometry(WIDTH, LEDS);
    expect(g).toMatchObject({ n: LEDS, cw: 10 });
    expect(g.x(0)).toBe(PAD);
    expect(g.index(PAD + 25)).toBe(2);
    expect(g.edge(PAD + 26)).toBe(3);
  });

  it("keeps the LED under the gesture where it is", () => {
    const x = 310;
    const led = ledGeometry(WIDTH, LEDS).at(x);
    const span = spanAt(WIDTH, LEDS, 3, led, x);
    const g = ledGeometry(WIDTH, LEDS, span);
    expect(g.at(x)).toBeCloseTo(led);
    expect(g.cw).toBeCloseTo(30);
    expect(g.index(g.x(31) + 1)).toBe(31);
    expect(g.edge(g.x(31) + 1)).toBe(31);
  });

  it("stops at both ends, at the whole strip and at eight LEDs", () => {
    expect(spanAt(WIDTH, LEDS, 2, 0, 400)).toEqual({ zoom: 2, from: 0 });
    expect(spanAt(WIDTH, LEDS, 2, LEDS, 0)).toEqual({ zoom: 2, from: 30 });
    expect(spanAt(WIDTH, LEDS, 0.2, 30, 100)).toEqual(WHOLE);
    expect(spanAt(WIDTH, LEDS, 99, 0, PAD).zoom).toBe(maxSpanZoom(LEDS));
    // A strip shorter than that isn't zoomed
    expect(maxSpanZoom(5)).toBe(1);
    // The strip got shorter meanwhile
    expect(fitSpan({ zoom: 4, from: 200 }, LEDS)).toEqual({ zoom: 4, from: 45 });
  });

  it("is drawn anew when it moves", () => {
    const model: TrackModel = {
      segments: [],
      selected: null,
      lanes: { lanes: {}, count: 0 },
      dragging: false,
      creating: null,
    };
    const key = (from: number, zoom = 2) => trackKey(ledGeometry(WIDTH, LEDS, { zoom, from }), model);
    expect(key(0)).toBe(key(0));
    expect(key(0)).not.toBe(key(5));
    expect(key(0)).not.toBe(key(0, 3));
  });
});

describe("the zoomed map", () => {
  const bounds = { x: 4, y: 4, z: 2.5 };

  it("keeps the place under the gesture where it is", () => {
    const at = { x: 300, y: 120 };
    const before = view(500, 340, bounds);
    const room = { x: (at.x - before.cx) / before.scale, y: (before.cy - at.y) / before.scale };
    const v = view(500, 340, bounds, cameraAt(500, 340, bounds, 4, room, at));
    expect(v.scale).toBeCloseTo(before.scale * 4);
    expect(toScreen(v, room)[0]).toBeCloseTo(at.x);
    expect(toScreen(v, room)[1]).toBeCloseTo(at.y);
    // Drags read the same places at any zoom
    expect(toRoom(v, ...toScreen(v, { x: 1, y: -0.5 }))).toEqual({ x: 1, y: -0.5 });
  });

  it("stays on the same place when the canvas changes size", () => {
    const lamp = { x: -1.5, y: 0.4 };
    const camera = cameraAt(666, 280, bounds, 2, lamp, { x: 333, y: 140 });
    // The phone is turned
    const [x, y] = toScreen(view(294, 333, bounds, camera), lamp);
    expect(x).toBeGreaterThan(24);
    expect(x).toBeLessThan(270);
    expect(y).toBeGreaterThan(24);
    expect(y).toBeLessThan(309);
  });

  it("writes a light's name where it fits", () => {
    const texts: [string, string, number][] = [];
    const ctx = new Proxy({ canvas: { clientWidth: 294 } } as Record<string, unknown>, {
      get: (target, key: string) => {
        if (key === "measureText") return (text: string) => ({ width: text.length * 6 });
        if (key === "fillText") return (text: string, x: number) => texts.push([text, String(target.textAlign), x]);
        return key in target ? target[key] : () => undefined;
      },
    }) as unknown as CanvasRenderingContext2D;
    const light = (name: string, x: number) =>
      ({ id: name, name, geometry: { kind: "point", position: { x, y: 0, z: 0 } } }) as unknown as Target;
    drawTargets(ctx, view(294, 333, bounds), [light("Left lamp", -1.5), light("Right lamp", 1.5)], null);
    expect(texts.map(([text, align]) => [text, align])).toEqual([
      ["Left lamp", "left"],
      ["Right lamp", "right"],
    ]);
  });

  it("doesn't lose the room", () => {
    const far = cameraAt(500, 340, bounds, 2, { x: 0, y: 0 }, { x: 5000, y: -5000 });
    const v = view(500, 340, bounds, far);
    expect(toScreen(v, { x: -2, y: 0 })[0]).toBeLessThan(250);
    expect(toScreen(v, { x: 0, y: -2 })[1]).toBeGreaterThan(170);
    const home = cameraAt(500, 340, bounds, 0.5, { x: 1, y: 1 }, { x: 0, y: 0 });
    expect(home.zoom).toBe(HOME.zoom);
    expect(Math.abs(home.x) + Math.abs(home.y)).toBe(0);
    expect(cameraAt(500, 340, bounds, 99, { x: 0, y: 0 }, { x: 250, y: 170 }).zoom).toBe(MAX_MAP_ZOOM);
  });
});

it("a wheel turn pans only sideways, or with Shift", () => {
  const turn = { deltaX: 0, deltaY: 0, shiftKey: false };
  expect(wheelPan({ ...turn, deltaX: -4, deltaY: 60 })).toBe(0);
  expect(wheelPan({ ...turn, deltaX: -40, deltaY: 6 })).toBe(-40);
  expect(wheelPan({ ...turn, deltaY: 60, shiftKey: true })).toBe(60);
});

it("a wheel turn towards the page zooms in, and back out by as much", () => {
  expect(wheelFactor(-10)).toBeGreaterThan(1);
  expect(wheelFactor(-10) * wheelFactor(10)).toBeCloseTo(1);
  expect(wheelFactor(-5000)).toBeLessThan(3);
});
