// What the node makes of an effect's numbers when it saves them: limits, the
// rules between two of them, and rounding (crates/folo-protocol/src/clamp.rs,
// docs/specs/config-model.md). Held to the node's own corpus by the tests, so
// that nothing here writes a value the node would change.
import type { FieldSchema, Params } from "./fields";
import { BAND_RATIO } from "./limits";
import { rangeOf, type ParamsSchema, type Range } from "./params";
import { clamp } from "./segment";

/** Python's `round(x, digits)`: exact ties go to the even digit. */
export function roundLikeNode(x: number, digits: number): number {
  const scaled = x * 10 ** digits;
  // Only a tie that the number holds exactly is one
  if (Math.abs(scaled % 1) === 0.5 && Number.isInteger(x * 2 ** (digits + 1))) {
    return (2 * Math.round(scaled / 2)) / 10 ** digits;
  }
  return Number(x.toFixed(digits));
}

const ruleOf = (schema: ParamsSchema | undefined, param: string): FieldSchema | undefined =>
  schema?.properties?.[param] as FieldSchema | undefined;
const triggerOf = (params: Params): string | undefined =>
  typeof params.trigger === "string" ? params.trigger : undefined;

/** The limits of one number by itself. */
export const ownRange = (schema: ParamsSchema | undefined, params: Params, param: string): Range =>
  rangeOf(schema, param, { min: -Infinity, max: Infinity }, triggerOf(params));

/** The number as the node keeps it, before the rules between two. */
export function rounded(schema: ParamsSchema | undefined, param: string, value: number): number {
  const rule = ruleOf(schema, param);
  if (rule?.type === "integer") return roundLikeNode(value, 0);
  const digits = rule?.["x-folo-decimals"];
  return digits === undefined ? value : roundLikeNode(value, digits);
}

export interface Pair {
  low: string;
  high: string;
  /** The most `low` can be under this `high`, and the least `high` over this `low`. */
  most: (high: number) => number;
  least: (low: number) => number;
}

/** The two numbers that limit each other, when `param` is one of them. */
export function pairOf(schema: ParamsSchema | undefined, param: string): Pair | null {
  const band = schema?.["x-folo-band"];
  if (band && (param === band.low || param === band.high)) {
    // The inspector keeps them further apart than the node asks for
    const ratio = Math.max(band.ratio, BAND_RATIO);
    return { low: band.low, high: band.high, most: (high) => high / ratio, least: (low) => low * ratio };
  }
  const thresholds = schema?.["x-folo-thresholds"];
  if (thresholds && (param === "threshold" || param === "ceiling")) {
    const gap = thresholds.gap ?? 0;
    return { low: "threshold", high: "ceiling", most: (high) => high - gap, least: (low) => low + gap };
  }
  return null;
}

/** Rounded to the parameter's digits, never past the limit it stops at. */
function stop(schema: ParamsSchema | undefined, param: string, value: number, up: boolean): number {
  const digits = ruleOf(schema, param)?.["x-folo-decimals"];
  if (digits === undefined) return value;
  const scaled = value * 10 ** digits;
  // A hair of room for what the arithmetic itself loses
  return Number(((up ? Math.ceil(scaled - 1e-6) : Math.floor(scaled + 1e-6)) / 10 ** digits).toFixed(digits));
}

/** Where a number can go with the one it is paired with left as it is. */
export function roomOf(schema: ParamsSchema | undefined, params: Params, param: string): Range {
  const own = ownRange(schema, params, param);
  const pair = pairOf(schema, param);
  if (!pair) return own;
  const other = params[param === pair.low ? pair.high : pair.low];
  if (typeof other !== "number") return own;
  return param === pair.low
    ? { min: own.min, max: clamp(stop(schema, param, pair.most(other), false), own.min, own.max) }
    : { min: clamp(stop(schema, param, pair.least(other), true), own.min, own.max), max: own.max };
}

/** The numbers of `params` as the node saves them; the rest stays. */
export function settled(schema: ParamsSchema | undefined, params: Params): Params {
  const out: Record<string, unknown> = { ...params };
  const number = (key: string): number => out[key] as number;
  for (const key of Object.keys(schema?.properties ?? {})) {
    if (typeof out[key] !== "number") continue;
    const { min, max } = ownRange(schema, params, key);
    const value = ruleOf(schema, key)?.type === "integer" ? roundLikeNode(number(key), 0) : number(key);
    out[key] = clamp(value, min, max);
  }
  const band = schema?.["x-folo-band"];
  if (band && typeof out[band.low] === "number" && typeof out[band.high] === "number") {
    let low = Math.min(number(band.low), number(band.high));
    let high = Math.max(number(band.low), number(band.high));
    if (high < low * band.ratio) {
      high = Math.min(ownRange(schema, params, band.high).max, low * band.ratio);
      low = high / band.ratio;
    }
    Object.assign(out, { [band.low]: low, [band.high]: high });
  }
  const gap = schema?.["x-folo-thresholds"]?.gap;
  if (gap !== undefined && typeof out.threshold === "number" && typeof out.ceiling === "number") {
    out.ceiling = Math.max(out.ceiling, out.threshold + gap);
  }
  for (const key of Object.keys(schema?.properties ?? {})) {
    if (typeof out[key] === "number") out[key] = rounded(schema, key, number(key));
  }
  return out;
}
