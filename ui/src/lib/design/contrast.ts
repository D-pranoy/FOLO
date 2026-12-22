/** WCAG 2.2 contrast of the tokens (docs/specs/visual-design.md#focus-and-accessibility). */

export interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** A `#rrggbb` or `rgba()` colour. */
export function parseColor(value: string): Rgba {
  const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value);
  if (hex) {
    const [, r = "", g = "", b = ""] = hex;
    return { r: parseInt(r, 16), g: parseInt(g, 16), b: parseInt(b, 16), a: 1 };
  }
  const rgba = /^rgba?\(([^)]+)\)$/.exec(value);
  const [r, g, b, a = 1] = rgba?.[1]?.split(",").map(Number) ?? [];
  if (r === undefined || g === undefined || b === undefined || [r, g, b, a].some(Number.isNaN)) {
    throw new Error(`not a colour: ${value}`);
  }
  return { r, g, b, a };
}

/** `top` over the opaque `bottom`. */
export function over(top: Rgba, bottom: Rgba): Rgba {
  const mix = (t: number, b: number): number => t * top.a + b * (1 - top.a);
  return { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a: 1 };
}

export function luminance({ r, g, b }: Rgba): number {
  const linear = (channel: number): number => {
    const c = channel / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

export function contrast(a: Rgba, b: Rgba): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/** The panel over the brightest glow, and each surface that carries text on it. */
export function surfaces(tokens: Readonly<Record<string, string>>): Record<string, Rgba> {
  const token = (name: string): string => {
    const value = tokens[name];
    if (value === undefined) throw new Error(`no token --${name}`);
    return value;
  };
  const bg = parseColor(token("bg"));
  const glows = Object.keys(tokens).filter((name) => name.startsWith("glow-"));
  const backdrop = glows
    .map((name) => over(parseColor(token(name)), bg))
    .reduce((a, b) => (luminance(b) > luminance(a) ? b : a), bg);

  // --glass is a gradient over a base colour, the last of its colours
  const colors = (token("glass").match(/rgba?\([^)]+\)/g) ?? []).map(parseColor);
  const base = colors.pop();
  if (!base) throw new Error("--glass has no base colour");
  const panel = colors
    .map((stop) => over(stop, over(base, backdrop)))
    .reduce((a, b) => (luminance(b) > luminance(a) ? b : a), over(base, backdrop));

  const on = (name: string): Rgba => over(parseColor(token(name)), panel);
  return {
    glass: panel,
    panel: on("panel"),
    "panel-2": on("panel-2"),
    hover: on("hover"),
    well: on("well"),
    "panel-3": on("panel-3"),
  };
}
