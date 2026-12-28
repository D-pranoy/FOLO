// What the canvases share: colours, frequency labels and rounded rectangles.

/** `--muted`: what text on a canvas is drawn in, since `--faint` is too dark for it. */
export const MUTED = "#aaa8c2";

export type Rgb = readonly [number, number, number];

export const hexToRgb = (hex: string): Rgb => [
  parseInt(hex.slice(1, 3), 16),
  parseInt(hex.slice(3, 5), 16),
  parseInt(hex.slice(5, 7), 16),
];

export const rgba = (rgb: Rgb, alpha: number): string => `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${alpha})`;

/** A readable accent for a palette on the dark background. */
export function accentOf(palette: readonly string[]): Rgb {
  let best = hexToRgb(palette[0] ?? "#ffffff");
  let score = -1;
  for (const color of palette) {
    const rgb = hexToRgb(color);
    const s = Math.max(...rgb) * 2 + rgb[0] + rgb[1] + rgb[2];
    if (s > score) {
      score = s;
      best = rgb;
    }
  }
  const lum = (0.2126 * best[0] + 0.7152 * best[1] + 0.0722 * best[2]) / 255;
  const mix = lum < 0.3 ? 0.38 : 0.1;
  const lift = (c: number): number => Math.round(c + (255 - c) * mix);
  return [lift(best[0]), lift(best[1]), lift(best[2])];
}

/** A palette as a swatch's background. */
export const swatchOf = (palette: readonly string[]): string =>
  palette.length > 1 ? `linear-gradient(135deg, ${palette.join(",")})` : (palette[0] ?? "transparent");

export function fmtHz(f: number): string {
  if (f >= 1000) {
    const k = f / 1000;
    return `${k >= 10 ? Math.round(k) : Number(k.toFixed(1))} kHz`;
  }
  return `${Math.round(f)} Hz`;
}

/** To the three figures a frequency is kept at, where `fmtHz` would hide a small step. */
export const exactHz = (f: number): string =>
  f >= 1000 ? `${Number((f / 1000).toPrecision(3))} kHz` : `${Number(f.toPrecision(3))} Hz`;

export function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number): void {
  const radius = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.arcTo(x + w, y, x + w, y + h, radius);
  ctx.arcTo(x + w, y + h, x, y + h, radius);
  ctx.arcTo(x, y + h, x, y, radius);
  ctx.arcTo(x, y, x + w, y, radius);
  ctx.closePath();
}

/** Grab distance: a finger needs more than a pointer. */
export const tolerance = (pointerType: string): number => (pointerType === "touch" ? 16 : 6);
