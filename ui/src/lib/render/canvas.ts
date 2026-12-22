// Canvases at the screen's pixel density, with their static parts cached
// offscreen and redrawn only when they are resized or invalidated.

import { frames, type Scheduler } from "./scheduler";

export interface Surface2D {
  ctx: CanvasRenderingContext2D;
  /** CSS pixels. */
  width: number;
  height: number;
}

const context = (canvas: HTMLCanvasElement): CanvasRenderingContext2D => {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2D context");
  return ctx;
};

const density = (): number => globalThis.devicePixelRatio || 1;

/** Sizes the backing store to the element and the screen; draw in CSS pixels. */
export function fitCanvas(canvas: HTMLCanvasElement, dpr: number = density()): Surface2D {
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  const pw = Math.round(width * dpr);
  const ph = Math.round(height * dpr);
  if (canvas.width !== pw || canvas.height !== ph) {
    canvas.width = pw;
    canvas.height = ph;
  }
  const ctx = context(canvas);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, width, height };
}

/**
 * A static layer of a canvas (a grid, LED shapes, track segments): drawn into
 * its own canvas once, and again only when the size or `key` changes.
 */
export function createLayer(make: () => HTMLCanvasElement = () => document.createElement("canvas")) {
  let layer: HTMLCanvasElement | null = null;
  let drawn = "";
  return (
    target: HTMLCanvasElement,
    key: string,
    draw: (ctx: CanvasRenderingContext2D, width: number, height: number) => void,
    dpr: number = density(),
  ): HTMLCanvasElement => {
    const full = `${target.width}x${target.height}@${dpr}|${key}`;
    if (layer && drawn === full) return layer;
    layer ??= make();
    // Setting the size clears it, even to the same size
    layer.width = target.width;
    layer.height = target.height;
    const ctx = context(layer);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    draw(ctx, target.width / dpr, target.height / dpr);
    drawn = full;
    return layer;
  };
}

/** Calls back when the element's size or the screen's pixel density changes. */
export function watchSize(element: Element, changed: () => void): () => void {
  const observer = new ResizeObserver(changed);
  observer.observe(element);
  let query: MediaQueryList | null = null;
  const moved = (): void => {
    follow();
    changed();
  };
  // A query matches one density, so a new one follows each change
  const follow = (): void => {
    query?.removeEventListener("change", moved);
    query = matchMedia(`(resolution: ${density()}dppx)`);
    query.addEventListener("change", moved);
  };
  follow();
  return () => {
    observer.disconnect();
    query?.removeEventListener("change", moved);
  };
}

export interface Drawing {
  draw: () => void;
  /** Read by the component's effect: a new value redraws. */
  version?: unknown;
  scheduler?: Scheduler;
}

/**
 * Svelte action: draws a canvas when it appears, changes size or gets a new
 * `version`. A canvas without a size (a collapsed card) isn't drawn.
 */
export function drawing(canvas: HTMLCanvasElement, options: Drawing) {
  let current = options;
  const job = (options.scheduler ?? frames).add(() => {
    if (canvas.clientWidth) current.draw();
  });
  const unwatch = watchSize(canvas, job.invalidate);
  return {
    update(next: Drawing) {
      current = next;
      job.invalidate();
    },
    destroy() {
      unwatch();
      job.dispose();
    },
  };
}
