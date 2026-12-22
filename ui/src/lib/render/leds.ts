// LED colours as one row of pixels, stretched over the LED shapes with
// smoothing off: one drawImage instead of a shape per LED
// (docs/specs/visual-design.md#performance-rules).

import type { SurfaceFrame } from "../api/frames";

export type Pixels = SurfaceFrame["pixels"];

/** 0-255 per channel, whatever the frame's pixel format. */
function byte(pixels: Pixels, i: number): number {
  const value = pixels[i] ?? 0;
  if (pixels instanceof Uint16Array) return value >> 8;
  return value;
}

/** Fills RGBA from `count` cells of RGB; unlit cells stay transparent. */
export function toRgba(pixels: Pixels, count: number, out: Uint8ClampedArray): void {
  for (let i = 0; i < count; i++) {
    const r = byte(pixels, i * 3);
    const g = byte(pixels, i * 3 + 1);
    const b = byte(pixels, i * 3 + 2);
    out[i * 4] = r;
    out[i * 4 + 1] = g;
    out[i * 4 + 2] = b;
    out[i * 4 + 3] = r + g + b > 0 ? 255 : 0;
  }
}

export function createLedRow(make: () => HTMLCanvasElement = () => document.createElement("canvas")) {
  const canvas = make();
  let image: ImageData | null = null;
  return {
    /** The row of `count` cells, ready to stretch. */
    paint(pixels: Pixels, count: number): HTMLCanvasElement {
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("no 2D context");
      const width = Math.max(1, count);
      if (!image || image.width !== width) {
        canvas.width = width;
        canvas.height = 1;
        image = ctx.createImageData(width, 1);
      }
      toRgba(pixels, width, image.data);
      ctx.putImageData(image, 0, 0);
      return canvas;
    },
  };
}
