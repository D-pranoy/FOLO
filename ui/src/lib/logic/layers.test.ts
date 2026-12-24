import { describe, expect, it } from "vitest";

import { effectLayer, ledRange, segmentsOf, toLayer, withSegments, type Layer } from "./layers";

const layer = (id: string, change: Partial<Layer> = {}): Layer => ({
  id,
  name: id,
  effect: { id: "audio-visualizer", version: "1.0.0" },
  params: { freq_lo: 40, freq_hi: 160, palette: ["#000000", "#FFFFFF"] } as unknown as Layer["params"],
  region: { kind: "relative", start: 0, end: 1 / 3, snap: "nearest" },
  blend: "max",
  axis: "linear_x",
  enabled: true,
  solo: false,
  lane: -1,
  ...change,
});

describe("layers", () => {
  it("rounds a relative region as the node does", () => {
    expect(ledRange({ kind: "relative", start: 1 / 3, end: 2 / 3, snap: "nearest" }, 50)).toEqual({
      start: 17,
      end: 32,
    });
    expect(ledRange({ kind: "relative", start: 1 / 3, end: 2 / 3 }, 50)).toEqual({ start: 16, end: 33 });
    expect(ledRange({ kind: "cells", start: 10, end: 1999 }, 60)).toEqual({ start: 10, end: 59 });
  });

  it("keeps a region until the LEDs change", () => {
    const [segment] = segmentsOf([layer("a")], 60);
    if (!segment) throw new Error("no segment");
    expect(segment).toMatchObject({ start: 0, end: 19, freq_lo: 40 });
    expect(toLayer({ ...segment, gain: 2 }, 60, layer("a")).region).toEqual(layer("a").region);
    expect(toLayer({ ...segment, end: 9 }, 60, layer("a")).region).toEqual({ kind: "cells", start: 0, end: 9 });
  });

  it("writes parameters only, never the segment's own fields", () => {
    const [segment] = segmentsOf([layer("a")], 60);
    if (!segment) throw new Error("no segment");
    const params = toLayer(segment, 60).params;
    for (const key of ["id", "name", "enabled", "solo", "start", "end", "lane"]) expect(params).not.toHaveProperty(key);
  });

  it("leaves other effects in place", () => {
    const blur = layer("blur", { effect: { id: "blur", version: "1.0.0" }, params: {} });
    const layers = [layer("a"), blur, layer("b")];
    const segments = segmentsOf(layers, 60);
    expect(segments.map((s) => s.id)).toEqual(["a", "b"]);
    expect(withSegments(layers, [], 60)).toEqual([blur]);
    const [first] = segments;
    if (!first) throw new Error("no segment");
    const added = { ...first, id: "c" };
    expect(withSegments(layers, [...segments, added], 60).map((l) => l.id)).toEqual(["a", "blur", "b", "c"]);
  });

  it("puts new segments under a layer that changes all of them", () => {
    const blur = layer("blur", { effect: { id: "blur", version: "1.0.0" }, params: {} });
    const [a, c] = segmentsOf([layer("a"), layer("c")], 60);
    if (!a || !c) throw new Error("no segment");
    expect(withSegments([layer("a"), blur], [a, c], 60).map((l) => l.id)).toEqual(["a", "c", "blur"]);
    expect(withSegments([blur], [a], 60).map((l) => l.id)).toEqual(["a", "blur"]);
  });

  it("makes a layer of any effect from its schema", () => {
    const params_schema = { properties: { radius: { type: "integer", minimum: 1, maximum: 16, default: 1 } } };
    expect(effectLayer({ id: "blur", version: "1.0.0", name: "Blur", params_schema }, "x")).toMatchObject({
      id: "x",
      name: "Blur",
      effect: { id: "blur", version: "1.0.0" },
      params: { radius: 1 },
      region: { kind: "relative", start: 0, end: 1 },
    });
  });
});
