// A scene's knobs (macros, ADR-0038 D16): clients turn them, and write the
// parameters they drive with the scene. A parameter someone set by hand leaves
// its knob, alone, and the UI says so (docs/architecture/content.md).
import type { State } from "../api/types";
import { fieldsOf, withValue, type Params } from "./fields";
import { HINTS } from "./hints";
import type { Layer } from "./layers";
import type { Scene } from "./library";
import { ownRange, pairOf, roomOf, rounded } from "./node-rules";
import type { ParamsSchema } from "./params";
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

const layerOf = (scene: Scene, id: string): Layer | undefined => layersOf(scene).find((layer) => layer.id === id);
const keyOf = (macro: Macro, target: Pick<MacroTarget, "layer" | "param">): string =>
  `${macro.id}/${targetKey(target)}`;

/** What a knob says by itself: `min` + `value` x (`max` - `min`), written so that both ends are exact. */
const said = ({ min, max }: MacroTarget, value: number): number => min * (1 - value) + max * value;

/**
 * What a knob at `value` writes to a layer, by parameter. It stops where the
 * node would change the value, or the one it is paired with (a band's other
 * end, a threshold's ceiling): `targets` are those that follow the knob, and a
 * pair of which both do moves together.
 */
export function written(
  targets: readonly MacroTarget[],
  value: number,
  layer: Layer,
  effects: Effects,
): Map<string, number> {
  const schema = schemaOf(effects, layer);
  const params = paramsOf(layer);
  const out = new Map<string, number>();
  for (const target of targets) {
    const { min, max } = ownRange(schema, params, target.param);
    out.set(target.param, clamp(rounded(schema, target.param, said(target, value)), min, max));
  }
  for (const param of [...out.keys()]) {
    const now = out.get(param) ?? 0;
    const pair = pairOf(schema, param);
    const both = pair && out.has(pair.low) && out.has(pair.high);
    if (!both) {
      const { min, max } = roomOf(schema, params, param);
      out.set(param, clamp(now, min, max));
    } else if (param === pair.high) {
      // The high end gives way first, then the low one where there is no more room
      const high = roomOf(schema, { ...params, [pair.low]: out.get(pair.low) }, pair.high);
      out.set(pair.high, clamp(now, high.min, high.max));
      const low = roomOf(schema, { ...params, [pair.high]: out.get(pair.high) }, pair.low);
      out.set(pair.low, clamp(out.get(pair.low) ?? 0, low.min, low.max));
    }
  }
  return out;
}

/** What was last seen of a parameter that a knob drives. */
export interface Seen {
  now: unknown;
  /** Where its knob was. */
  knob: number;
  /** It was set by hand, and the knob leaves it. */
  out: boolean;
}

/**
 * The parameters the scene's knobs drive, and which of them left their knob. One
 * is out when its value isn't what the knob writes. While its value stays, so
 * does that: a knob that passes the value doesn't pick it up, and a limit that
 * moved under a knob doesn't look like a hand. `before` is the last answer.
 */
export function detached(
  scene: Scene,
  effects: Effects,
  before: ReadonlyMap<string, Seen> = new Map(),
): Map<string, Seen> {
  const layers = new Map(layersOf(scene).map((layer) => [layer.id, layer]));
  const seen = new Map<string, Seen>();
  for (const macro of scene.macros) {
    for (const target of macro.targets) {
      const layer = layers.get(target.layer);
      if (!layer) continue;
      const now = paramsOf(layer)[target.param];
      const key = keyOf(macro, target);
      const was = before.get(key);
      const same = was !== undefined && was.now === now;
      if (same && (was.out || was.knob === macro.value)) {
        seen.set(key, { ...was, knob: macro.value });
        continue;
      }
      // Alone, or with the parameter it is paired with on the same knob
      const mine = macro.targets.filter((t) => t.layer === target.layer);
      const follows = [[target], mine].some((targets) => {
        const value = written(targets, macro.value, layer, effects).get(target.param);
        return typeof now === "number" && value !== undefined && Math.abs(now - value) < 1e-6;
      });
      seen.set(key, { now, knob: macro.value, out: !follows });
    }
  }
  return seen;
}

/** Whether a parameter left its knob. */
export const isOut = (seen: ReadonlyMap<string, Seen>, macro: Macro, target: MacroTarget): boolean =>
  seen.get(keyOf(macro, target))?.out === true;

/** `seen` without a parameter, so that the knob takes it back. */
export const released = (seen: ReadonlyMap<string, Seen>, macro: Macro, target: MacroTarget): Map<string, Seen> =>
  new Map([...seen].filter(([key]) => key !== keyOf(macro, target)));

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

/** The scene with a knob turned to `value`. What left the knob stays as it is, and so does everything it doesn't drive. */
export function turn(
  scene: Scene,
  id: string,
  value: number,
  effects: Effects,
  seen: ReadonlyMap<string, Seen> = new Map(),
): Scene {
  const macro = scene.macros.find((m) => m.id === id);
  if (!macro) return scene;
  const to = clamp(value, 0, 1);
  const following = macro.targets.filter((target) => !isOut(seen, macro, target));
  const values = [...new Set(following.map((t) => t.layer))].flatMap((of) => {
    const layer = layerOf(scene, of);
    const targets = following.filter((t) => t.layer === of);
    return layer ? [...written(targets, to, layer, effects)].map(([param, v]) => ({ layer: of, param, value: v })) : [];
  });
  const next = writeParams(scene, values);
  return { ...next, macros: scene.macros.map((m) => (m.id === id ? { ...m, value: to } : m)) };
}

/** The scene with a parameter back at what its knob says. */
export function follow(scene: Scene, id: string, target: MacroTarget, effects: Effects): Scene {
  const macro = scene.macros.find((m) => m.id === id);
  const layer = layerOf(scene, target.layer);
  const value = macro && layer && written([target], macro.value, layer, effects).get(target.param);
  return value === undefined ? scene : writeParams(scene, [{ layer: target.layer, param: target.param, value }]);
}

/**
 * How to take a change of the knobs back: the knobs as they were, and only the
 * parameters that changed with them. What was edited since stays.
 */
export function undoOf(before: Scene, after: Scene): (now: Scene) => Scene {
  const values = layersOf(after).flatMap((layer) => {
    const was = layerOf(before, layer.id);
    if (!was) return [];
    return Object.entries(paramsOf(was)).flatMap(([param, value]) =>
      typeof value === "number" && paramsOf(layer)[param] !== value ? [{ layer: layer.id, param, value }] : [],
    );
  });
  return (now) => ({ ...writeParams(now, values), macros: before.macros });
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
    const { min, max } = roomOf(schemaOf(effects, layer), params, param);
    // One that is nearer to its pair than the editor allows would jump
    return typeof now === "number" && now >= min && now <= max ? [{ layer, now, min, max }] : [];
  });
  if (!able.length) return null;
  const name = label.slice(0, 24);
  const middle = able.flatMap(({ layer, now, min, max }) => {
    const target = centred(layer, param, now, Math.min(now - min, max - now), effects);
    return target ? [target] : [];
  });
  if (middle.length) return { id, name, value: 0.5, targets: middle.slice(0, MAX_TARGETS) };
  const low = able.filter((a) => a.now === a.min);
  const ends = low.length ? low : able.filter((a) => a.now === a.max);
  if (!ends.length) return null;
  const targets = ends.slice(0, MAX_TARGETS).map(({ layer, min, max }) => ({ layer: layer.id, param, min, max }));
  return { id, name, value: low.length ? 0 : 1, targets };
}

/** A target with `now` in its middle to the last bit, so that a knob brought back there restores it. */
function centred(layer: Layer, param: string, now: number, room: number, effects: Effects): MacroTarget | null {
  if (room <= 0) return null;
  // Ends without the arithmetic's own noise first; then as they come, with a little less room until it is exact
  const clean = (v: number): number => Number(v.toPrecision(12));
  const tries = [[clean(now - room), clean(now + room)] as const].concat(
    Array.from({ length: 80 }, (_, i) => room * (1 - i / 2048)).map((reach) => [now - reach, now + reach] as const),
  );
  for (const [min, max] of tries) {
    const target = { layer: layer.id, param, min, max };
    if (written([target], 0.5, layer, effects).get(param) === now) return target;
  }
  return null;
}
