// Pinch, pan and zoom of the track and the zone map
// (docs/architecture/ui.md#responsive-and-touch-rules). Pure: the canvases keep
// what they show, and ask here for the next one.

import { clamp } from "../logic/segment";
import { PAD, ledGeometry, type Span } from "./track";
import { ROOM_PAD, view, type Bounds, type Camera } from "./zonemap";

export interface Point {
  x: number;
  y: number;
}

/** What a move of one of two fingers did: from the old middle to the new one. */
export interface Pinch {
  from: Point;
  to: Point;
  factor: number;
}

/** A drag that got this far, in pixels, is meant; another finger no longer ends it. */
const SLOP = 8;
/** Fingers closer than this, in pixels, count as this far apart. */
const CLOSEST = 24;

/** The fingers on a canvas. One drags, two pinch. */
export function createPinch() {
  const fingers = new Map<number, Point>();
  let start: Point | null = null;
  let strayed = false;
  let pinched = false;

  const measure = (): { at: Point; apart: number } => {
    const [a = { x: 0, y: 0 }, b = a] = [...fingers.values()];
    return {
      at: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      apart: Math.max(CLOSEST, Math.hypot(a.x - b.x, a.y - b.y)),
    };
  };

  return {
    /** True when this finger is part of a pinch, which ends the first one's drag. */
    down(id: number, at: Point): boolean {
      if (!fingers.size) {
        start = at;
        strayed = pinched = false;
      } else if (!pinched && strayed) {
        return false;
      }
      if (fingers.size < 2) fingers.set(id, at);
      pinched ||= fingers.size === 2;
      return pinched;
    },
    move(id: number, at: Point): Pinch | null {
      if (!fingers.has(id)) return null;
      if (fingers.size < 2) {
        fingers.set(id, at);
        if (start && Math.hypot(at.x - start.x, at.y - start.y) > SLOP) strayed = true;
        return null;
      }
      const before = measure();
      fingers.set(id, at);
      const after = measure();
      return { from: before.at, to: after.at, factor: after.apart / before.apart };
    },
    up(id: number): void {
      fingers.delete(id);
      if (!fingers.size) pinched = false;
    },
    /** Two fingers are down, or one is left of them: no drag until it is lifted too. */
    get pinching(): boolean {
      return pinched;
    },
  };
}

/** The zoom a wheel turn asks for; a trackpad's pinch arrives as one with Ctrl. */
export const wheelFactor = (deltaY: number): number => Math.exp(-clamp(deltaY, -100, 100) * 0.01);

/** As close as the track goes: eight LEDs across. */
export const maxSpanZoom = (count: number): number => Math.max(1, count / 8);

/** A span that fits the strip, which may have another length by now. */
export function fitSpan(span: Span, count: number): Span {
  const zoom = clamp(span.zoom, 1, maxSpanZoom(count));
  return { zoom, from: clamp(span.from, 0, count - count / zoom) };
}

/** The strip at `zoom`, with the place `led` (of LEDs, not whole ones) at `x`. */
export function spanAt(width: number, count: number, zoom: number, led: number, x: number): Span {
  const near = clamp(zoom, 1, maxSpanZoom(count));
  const { cw } = ledGeometry(width, count, { zoom: near, from: 0 });
  return fitSpan({ zoom: near, from: led - (x - PAD) / cw }, count);
}

/** As close as the map goes. */
export const MAX_MAP_ZOOM = 8;

/** The room at `zoom`, with the place `room` (metres) at `at` on the canvas. */
export function cameraAt(width: number, height: number, bounds: Bounds, zoom: number, room: Point, at: Point): Camera {
  const near = clamp(zoom, 1, MAX_MAP_ZOOM);
  const { scale } = view(width, height, bounds, { zoom: near, x: 0, y: 0 });
  // The room's edge stops at the canvas's
  const reach = (metres: number, size: number): number => Math.max(0, (metres * scale - (size - ROOM_PAD * 2)) / 2);
  const [rx, ry] = [reach(bounds.x, width), reach(bounds.y, height)];
  return {
    zoom: near,
    x: clamp(at.x - room.x * scale - width / 2, -rx, rx),
    y: clamp(at.y + room.y * scale - height / 2, -ry, ry),
  };
}
