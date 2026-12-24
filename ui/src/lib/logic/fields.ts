// The inspector's fields, made from an effect's parameter schema as the node
// serves it, so an effect that is new to the UI gets its controls by itself
// (docs/architecture/ui.md#advanced-editor-parity). A hint only names a field,
// or shapes its slider, for people; without one it is told from the schema.
import { rangeOf, type ParamsSchema } from "./params";

/** The parts of JSON Schema that the parameter schemas use (specs/schema/show.json). */
export interface FieldSchema {
  type?: string;
  enum?: readonly (string | number)[];
  description?: string;
  minimum?: number;
  maximum?: number;
  default?: unknown;
  maxLength?: number;
  maxItems?: number;
  properties?: Record<string, FieldSchema>;
  items?: { pattern?: string };
  "x-folo-decimals"?: number;
}

export type Params = Readonly<Record<string, unknown>>;
export type Option = readonly [value: string | number, text: string, title?: string];

export interface Hint {
  label?: string;
  /** The heading it is under; "More" without one. */
  section?: string;
  unit?: string;
  scale?: number;
  step?: number;
  digits?: number;
  log?: boolean;
  power?: number;
  /** Names for the values of a choice, with what each one does. */
  options?: readonly Option[];
  /** Says what the chosen value does. */
  explain?: Readonly<Record<string, string>>;
}

/** A hint may depend on the other parameters; `null` hides a field that does nothing now. */
export type Hints = Readonly<Record<string, (params: Params) => Hint | null>>;

interface Common {
  /** Where the value is in the parameters: a key, or keys into an object. */
  path: readonly string[];
  label: string;
  section: string;
  note: string;
  value: unknown;
}

export type Field = Common &
  (
    | {
        kind: "number";
        min: number;
        max: number;
        step: number;
        digits: number;
        unit: string;
        scale: number;
        log: boolean;
        power: number;
      }
    | { kind: "choice"; options: readonly Option[] }
    | { kind: "switch" }
    | { kind: "palette" }
    | { kind: "text"; maxLength: number }
  );

export const MORE = "More";

/** "edge_depth" as "Edge depth". */
export function humanize(key: string): string {
  const words = key.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function numberOf(schema: FieldSchema, hint: Hint, range: { min: number; max: number }) {
  const span = range.max - range.min;
  const whole = schema.type === "integer";
  const step = hint.step ?? (whole || span > 100 ? 1 : span > 10 ? 0.5 : span > 1 ? 0.05 : 0.01);
  const scale = hint.scale ?? 1;
  // As many places as a step needs, and no more than are kept
  const places = Math.max(0, Math.ceil(-Math.log10(step * scale) - 1e-9));
  const digits = hint.digits ?? Math.min(places, schema["x-folo-decimals"] ?? places);
  return { ...range, step, scale, digits, unit: hint.unit ?? "", log: hint.log ?? false, power: hint.power ?? 0 };
}

/** The limits of a number; one without any gets room around what it is, which grows with it. */
function openRange({ minimum, maximum, default: usual }: FieldSchema, value: unknown): { min: number; max: number } {
  const seen = [value, usual].filter((v) => typeof v === "number");
  const reach = Math.max(1, ...seen.map((v) => 2 * Math.abs(v)), 2 * Math.abs(minimum ?? 0));
  const min = minimum ?? (seen.some((v) => v < 0) ? -reach : 0);
  return { min, max: maximum ?? Math.max(reach, min + 1) };
}

const known = (value: unknown, schema: FieldSchema): unknown => (value === undefined ? schema.default : value);

/** One field per parameter in the schema's order; an object's own parameters are fields too. */
export function fieldsOf(schema: ParamsSchema | undefined, params: Params, hints: Hints = {}): Field[] {
  const trigger = typeof params.trigger === "string" ? params.trigger : undefined;

  function make(key: string, rule: FieldSchema, value: unknown, path: readonly string[], prefix: string): Field[] {
    const found = hints[key]?.(params);
    if (found === null) return [];
    const hint = found ?? {};
    const label = hint.label ?? (prefix ? `${prefix} ${humanize(key).toLowerCase()}` : humanize(key));
    const common: Common = {
      path,
      label,
      section: hint.section ?? MORE,
      note: hint.explain ? (hint.explain[String(value)] ?? "") : (rule.description ?? ""),
      value,
    };
    if (rule.enum) {
      const named = new Map((hint.options ?? []).map((option) => [option[0], option]));
      const options = rule.enum.map((v): Option => named.get(v) ?? [v, humanize(String(v))]);
      return [{ ...common, kind: "choice", options }];
    }
    if (rule.type === "boolean") return [{ ...common, kind: "switch" }];
    if (rule.type === "number" || rule.type === "integer") {
      const own = openRange(rule, value);
      const range = path.length === 1 ? rangeOf(schema, key, own, trigger) : own;
      return [{ ...common, kind: "number", ...numberOf(rule, hint, range) }];
    }
    if (rule.type === "array" && rule.items?.pattern?.includes("#")) return [{ ...common, kind: "palette" }];
    if (rule.type === "string") return [{ ...common, kind: "text", maxLength: rule.maxLength ?? 200 }];
    if (rule.properties) {
      const inner = (value ?? {}) as Params;
      return Object.entries(rule.properties).flatMap(([name, child]) =>
        make(name, child, known(inner[name], child), [...path, name], label),
      );
    }
    // Of a shape this UI can't edit: kept as it is
    return [];
  }

  const rules = (schema?.properties ?? {}) as Record<string, FieldSchema>;
  return Object.entries(rules).flatMap(([key, rule]) => make(key, rule, known(params[key], rule), [key], ""));
}

/** `params` with the value at `path` replaced. */
export function withValue(params: Params, path: readonly string[], value: unknown): Params {
  const [key, ...rest] = path;
  if (key === undefined) return params;
  if (!rest.length) return { ...params, [key]: value };
  return { ...params, [key]: withValue((params[key] ?? {}) as Params, rest, value) };
}

/** The defaults of an effect's parameters, for a new layer. */
export const defaultsOf = (schema: ParamsSchema | undefined): Params =>
  Object.fromEntries(
    Object.entries((schema?.properties ?? {}) as Record<string, FieldSchema>).flatMap(([key, rule]) =>
      rule.default === undefined ? [] : [[key, structuredClone(rule.default)]],
    ),
  );
