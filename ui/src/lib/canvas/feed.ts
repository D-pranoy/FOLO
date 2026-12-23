// The live data the canvases draw: the newest of it, and a call when it
// changes. It doesn't go through component state, so 30 updates a second
// redraw canvases and nothing else.

import type { Session } from "../stores/session";
import type { Pixels } from "../render/leds";
import { createSmoother, type Levels } from "./analyzer";

export interface Feed {
  levels(): Levels;
  spectrum(): { smooth: Float32Array; peaks: Float32Array } | null;
  /** The surface's cells, or `null` without a frame. */
  leds(): { pixels: Pixels; count: number } | null;
  /** Calls back on new data; returns the remover. The last one gone ends the subscriptions. */
  watch(changed: () => void): () => void;
}

/** Data that doesn't move: the gallery and the tests. */
export function staticFeed(
  levels: Levels = {},
  spectrum: readonly number[] = [],
  pixels: Uint8Array = new Uint8Array(0),
): Feed {
  const smoother = createSmoother();
  if (spectrum.length) smoother.push(spectrum);
  return {
    levels: () => levels,
    spectrum: smoother.value,
    leds: () => (pixels.length ? { pixels, count: pixels.length / 3 } : null),
    watch: () => () => undefined,
  };
}

/** One surface's spectrum, levels and cells from a source. */
export function liveFeed(session: Session, surface: string, source = "local"): Feed {
  const smoother = createSmoother();
  const listeners = new Set<() => void>();
  let levels: Levels = {};
  let cells: { pixels: Pixels; count: number } | null = null;
  let stop: (() => void)[] = [];
  const tell = (): void => listeners.forEach((changed) => changed());

  function start(): void {
    stop = [
      session.subscribe(`spectrum:${source}`, (frame) => {
        if (frame.kind !== "signal") return;
        smoother.push(frame.values);
        tell();
      }),
      session.subscribe(`surface:${surface}`, (frame) => {
        if (frame.kind !== "surface") return;
        cells = { pixels: frame.pixels, count: frame.width };
        tell();
      }),
      session.subscribe(`levels:${source}`),
      session.live.subscribe((live) => {
        const next = live.levels[surface]?.layers ?? {};
        // A stream that went down leaves nothing to show
        if (live.state !== "online") {
          smoother.clear();
          cells = null;
        }
        levels = next;
        tell();
      }),
    ];
  }

  return {
    levels: () => levels,
    spectrum: smoother.value,
    leds: () => cells,
    watch(changed) {
      if (!listeners.size) start();
      listeners.add(changed);
      return () => {
        if (!listeners.delete(changed) || listeners.size) return;
        stop.forEach((end) => end());
        stop = [];
      };
    },
  };
}
