// The panels' segments as a scene stores them: the audio-visualizer layers of
// one surface's role (docs/architecture/spatial-model.md, ADR-0038).
import type { components } from "../api/schema";
import type { Segment } from "./segment";
import { newSegment } from "./segments";

export type Layer = components["schemas"]["show"]["$defs"]["Layer"];
type Region = Layer["region"];
export interface LedRange {
  start: number;
  end: number;
}

const VISUALIZER = "audio-visualizer";
export const isVisualizer = (layer: Layer): boolean => layer.effect.id === VISUALIZER;

/** The LEDs a region covers on a strip of `count` cells (the node's rounding). */
export function ledRange(region: Region, count: number): LedRange {
  const last = count - 1;
  const within = (v: number): number => Math.min(last, Math.max(0, v));
  if (region.kind === "cells") return { start: within(region.start ?? 0), end: within(region.end ?? last) };
  if (region.kind !== "relative") return { start: 0, end: last };
  const from = (region.start ?? 0) * count;
  const to = (region.end ?? 1) * count;
  const start = within(region.snap === "nearest" ? Math.round(from) : Math.floor(from));
  const end = within((region.snap === "nearest" ? Math.round(to) : Math.ceil(to)) - 1);
  return { start, end: Math.max(start, end) };
}

export function toSegment(layer: Layer, count: number): Segment {
  // A parameter a document leaves out takes the value of a new segment
  const fallback = newSegment([], count, { id: layer.id }, [["#FFFFFF", "#FFFFFF"]]);
  return {
    ...fallback,
    // The schema leaves a layer's parameters to its effect
    ...(layer.params as unknown as Partial<Segment>),
    ...ledRange(layer.region, count),
    id: layer.id,
    name: layer.name,
    enabled: layer.enabled,
    solo: layer.solo,
    lane: layer.lane,
  };
}

/** `segment` written over `layer`; a region stays as it is until its LEDs change. */
export function toLayer(segment: Segment, count: number, layer?: Layer): Layer {
  const { id, name, enabled, solo, start, end, lane, ...params } = segment;
  const was = layer && ledRange(layer.region, count);
  const region: Region = was && was.start === start && was.end === end ? layer.region : { kind: "cells", start, end };
  return {
    blend: "max",
    axis: "linear_x",
    ...layer,
    effect: layer?.effect ?? { id: VISUALIZER, version: "1.0.0" },
    id,
    name,
    enabled,
    solo,
    lane,
    region,
    params: { ...layer?.params, ...params } as unknown as Layer["params"],
  };
}

export const segmentsOf = (layers: readonly Layer[], count: number): Segment[] =>
  layers.filter(isVisualizer).map((layer) => toSegment(layer, count));

/**
 * `layers` with `segments` as its visualizer layers, in their order. Layers of
 * other effects keep their places among them.
 */
export function withSegments(layers: readonly Layer[], segments: readonly Segment[], count: number): Layer[] {
  const old = new Map(layers.filter(isVisualizer).map((layer) => [layer.id, layer]));
  const queue = segments.map((segment) => toLayer(segment, count, old.get(segment.id)));
  const result: Layer[] = [];
  for (const layer of layers) {
    if (!isVisualizer(layer)) result.push(layer);
    else {
      const next = queue.shift();
      if (next) result.push(next);
    }
  }
  return [...result, ...queue];
}
