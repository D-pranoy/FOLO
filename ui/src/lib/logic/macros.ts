// A scene's knobs (macros, ADR-0038 D16): clients turn them, and write the
// parameters they drive with the scene. A parameter someone set by hand leaves
// its knob, alone, and the UI says so (docs/architecture/content.md).
import type { State } from "../api/types";
import { fieldsOf, withValue, type FieldSchema, type Params } from "./fields";
import { HINTS } from "./hints";
import type { Layer } from "./layers";
import type { Scene } from "./library";
import { rangeOf, type ParamsSchema } from "./params";
import { clamp } from "./segment";

export type Macro = Scene["macros"][number];
export type MacroTarget = Macro["targets"][number];
type Effects = State["effects"];

export const MAX_MACROS = 8;
export const MAX_TARGETS = 16;

const layersOf = (scene: Scene): Layer[] => Object.values(scene.layers_by_role).flat();
const paramsOf = (layer: Layer): Params => layer.params as unknown as Params;
const schemaOf = (effects: Effects, layer: Layer): ParamsSchema | undefined =>
  effects.find((e) => e.id === layer.effect.id)?.params_schema as ParamsSchema | undefined;
export const targetKey = (target: Pick<MacroTarget, "layer" | "param">): string => `${target.layer}/${target.param}`;

/** What a knob at `value` writes: within the effect's limits, and rounded as the node keeps it. */
export function driven(target: MacroTarget, value: number, layer: Layer, effects: Effects): number {
  const schema = schemaOf(effects, layer);
  const rule = schema?.properties?.[target.param] as FieldSchema | undefined;
  const raw = target.min + value * (target.max - target.min);
  const trigger = paramsOf(layer).trigger;
  const range = rangeOf(
    schema,
    target.param,
    { min: -Infinity, max: Infinity },
    typeof trigger === "string" ? trigger : undefined,
  );
  const scale = 10 ** (rule?.type === "integer" ? 0 : (rule?.["x-folo-decimals"] ?? 4));
  return clamp(Math.round(raw * scale) / scale, range.min, range.max);
}

/**
 * The parameters that left the scene's knobs, each with its value. One that a
 * knob passes on its way stays out while it keeps its value: `before` is the
 * answer for the scene as it was.
 */
export function detached(scene: Scene, effects: Effects, before: ReadonlyMap<string, unknown> = new Map()) {
  const layers = new Map(layersOf(scene).map((layer) => [layer.id, layer]));
  const out = new Map<string, unknown>();
  for (const macro of scene.macros) {
    for (const target of macro.targets) {
      const layer = layers.get(target.layer);
      if (!layer) continue;
      const now = paramsOf(layer)[target.param];
      const key = `${macro.id}/${targetKey(target)}`;
      const follows = typeof now === "number" && Math.abs(now - driven(target, macro.value, layer, effects)) < 1e-6;
      if (!follows || (before.has(key) && before.get(key) === now)) out.set(key, now);
    }
  }
  return out;
}

/** The scene with values written to layers, by layer id. */
function writeParams(scene: Scene, values: readonly { layer: string; param: string; value: number }[]): Scene {
  const layers_by_role = Object.fromEntries(
    Object.entries(scene.layers_by_role).map(([role, layers]) => [
      role,
      layers.map((layer) =>
        values
          .filter((v) => v.layer === layer.id)
          .reduce<Layer>(
            (l, { param, value }) => ({
              ...l,
              params: withValue(paramsOf(l), [param], value) as unknown as Layer["params"],
            }),
            layer,
          ),
      ),
    ]),
  );
  return { ...scene, layers_by_role };
}

/** The scene with a knob turned to `value`. Parameters in `out` stay as they are. */
export function turn(scene: Scene, id: string, value: number, effects: Effects, out: ReadonlyMap<string, unknown>) {
  const macro = scene.macros.find((m) => m.id === id);
  if (!macro) return scene;
  const layers = new Map(layersOf(scene).map((layer) => [layer.id, layer]));
  const to = clamp(value, 0, 1);
  const written = macro.targets.flatMap((target) => {
    const layer = layers.get(target.layer);
    if (!layer || out.has(`${id}/${targetKey(target)}`)) return [];
    return [{ layer: target.layer, param: target.param, value: driven(target, to, layer, effects) }];
  });
  const next = writeParams(scene, written);
  return { ...next, macros: scene.macros.map((m) => (m.id === id ? { ...m, value: to } : m)) };
}

/** The scene with a parameter back at what its knob says. */
export function follow(scene: Scene, id: string, target: MacroTarget, effects: Effects): Scene {
  const macro = scene.macros.find((m) => m.id === id);
  const layer = layersOf(scene).find((l) => l.id === target.layer);
  if (!macro || !layer) return scene;
  const value = driven(target, macro.value, layer, effects);
  return writeParams(scene, [{ layer: target.layer, param: target.param, value }]);
}

export interface Drivable {
  param: string;
  label: string;
}

/** The numbers a knob can drive in some of the layers, by the inspector's names, each once. */
export function drivable(layers: readonly Layer[], effects: Effects): Drivable[] {
  const found = new Map<string, string>();
  for (const layer of layers) {
    for (const field of fieldsOf(schemaOf(effects, layer), paramsOf(layer), HINTS[layer.effect.id])) {
      const [param, ...deeper] = field.path;
      if (field.kind !== "number" || param === undefined || deeper.length || found.has(param)) continue;
      found.set(param, field.label);
    }
  }
  return [...found].map(([param, label]) => ({ param, label }));
}

/**
 * A knob over one parameter of several layers that changes nothing yet: in its
 * middle, with as much room up as down. Where every layer is at a limit, the
 * knob starts at that end. `null` when none of them has the parameter.
 */
export function newMacro(
  id: string,
  { param, label }: Drivable,
  layers: readonly Layer[],
  effects: Effects,
): Macro | null {
  const able = layers.flatMap((layer) => {
    const params = paramsOf(layer);
    const now = params[param];
    if (typeof now !== "number") return [];
    const trigger = typeof params.trigger === "string" ? params.trigger : undefined;
    return [{ layer: layer.id, now, ...rangeOf(schemaOf(effects, layer), param, { min: 0, max: 1 }, trigger) }];
  });
  if (!able.length) return null;
  const middle = able.filter((a) => a.now > a.min && a.now < a.max);
  const name = label.slice(0, 24);
  if (middle.length) {
    const targets = middle.slice(0, MAX_TARGETS).map(({ layer, now, min, max }) => {
      const room = Math.min(now - min, max - now);
      return { layer, param, min: now - room, max: now + room };
    });
    return { id, name, value: 0.5, targets };
  }
  const low = able.filter((a) => a.now <= a.min);
  const ends = low.length ? low : able;
  const targets = ends.slice(0, MAX_TARGETS).map(({ layer, min, max }) => ({ layer, param, min, max }));
  return { id, name, value: low.length ? 0 : 1, targets };
}
