// A zone's Hue sync (docs/integrations/hue.md#screens): what a sync would change,
// the conflicts a person settles, and the steps between them. Nothing is stored or
// written to a bridge before `apply()`.

import { type Client } from "../../api/client";
import type { ProviderInstance, Zone } from "../../api/types";
import { changeAdmin, list, text, type Values } from "../../devices/admin";
import { TYPES } from "../../zones/draft";
import { readAreas, type Area } from "./usage";

export type HueSync = Zone["hue_sync"];
export type Mode = HueSync["mode"];
export type Linked = Exclude<Mode, "off">;
export type Side = "folo" | "hue";
type Target = Zone["targets"][number];
type Bounds = Zone["bounds"];
interface Vec3 {
  x: number;
  y: number;
  z: number;
}

export const MODES: readonly (readonly [Mode, string, string])[] = [
  ["off", "Off", "This zone and the Hue app don't change each other."],
  ["import", "Import from Hue", "The zone follows a Hue area: changes in the Hue app come here."],
  ["export", "Export to Hue", "A Hue area follows this zone: changes here go to the Hue app."],
  ["two_way", "Two-way", "Changes on either side go to the other. FOLO asks when both changed the same thing."],
];

const HUE_TYPES: Record<string, string> = {
  screen: "TV or screen",
  music: "Music",
  "3dspace": "Room",
  other: "Desk or custom",
};

/** The bridge takes no longer name. */
const HUE_NAME = 32;

/** A part both sides changed: `name`, `type` or `light:<id>`. */
export interface Conflict {
  key: string;
  folo: unknown;
  hue: unknown;
}

export interface Answer {
  zone: Zone;
  changesBridge: boolean;
  configurationId: string;
  conflicts: Conflict[];
}

export function readAnswer(answer: Values): Answer {
  return {
    zone: answer.zone as Zone,
    changesBridge: answer.changes_bridge === true,
    configurationId: text(answer.configuration_id),
    conflicts: list(answer.conflicts).map(({ key, folo, hue }) => ({ key: text(key), folo, hue })),
  };
}

/** The bridges the zone can sync with, as the node picks them: those its lights are on, else any. */
export function bridgesFor(zone: Zone, providers: readonly ProviderInstance[]): ProviderInstance[] {
  const hue = providers.filter((p) => p.kind === "hue" && p.enabled);
  const own = hue.filter((p) => zone.targets.some((t) => t.provider.instance === p.id));
  return own.length ? own : hue;
}

const isLinkedTo = (zone: Zone, area: string): boolean =>
  zone.hue_sync.mode !== "off" && !!area && zone.hue_sync.configuration_id === area;

/** The other zone that syncs an area: the node syncs an area with one zone only. */
export const usedBy = (zones: readonly Zone[], zone: Zone, area: string): Zone | undefined =>
  zones.find((z) => z.id !== zone.id && isLinkedTo(z, area));

/** The zone that keeps a linked zone from being synced: an earlier one with the same area. */
export function heldBy(zones: readonly Zone[], zone: Zone): Zone | undefined {
  const first = zones.find((z) => isLinkedTo(z, zone.hue_sync.configuration_id));
  return zone.hue_sync.mode !== "off" && first && first.id !== zone.id ? first : undefined;
}

export type Resolutions = Readonly<Record<string, Side>>;

const settled = (resolutions: Resolutions): Values => (Object.keys(resolutions).length ? { resolutions } : {});

/** A preview of a sync the zone doesn't have yet. It is always a dry run. */
export const draftBody = (zone: Zone, mode: Linked, area: string, resolutions: Resolutions = {}): Values => ({
  mode,
  zone,
  ...(area ? { configuration_id: area } : {}),
  ...settled(resolutions),
  dry_run: true,
});

/** A sync of the zone as it is stored, or its preview. */
export const linkedBody = (zone: Zone, dryRun: boolean, resolutions: Resolutions = {}): Values => ({
  zone_id: zone.id,
  ...settled(resolutions),
  dry_run: dryRun,
});

/** What a sync reads of a zone: a preview holds only while this stays. */
export const partsOf = (zone: Zone): string =>
  JSON.stringify([zone.name, zone.type, zone.bounds, zone.targets, zone.hue_sync]);

function places(target: Target): readonly Vec3[] {
  const g = target.geometry;
  if (g.kind === "point") return [g.position];
  if (g.kind === "line") return g.positions.length ? g.positions : g.path;
  return [];
}

function moved(a: Target, b: Target): boolean {
  const [from, to] = [places(a), places(b)];
  const near = (p: Vec3, q: Vec3): boolean =>
    Math.abs(p.x - q.x) < 0.01 && Math.abs(p.y - q.y) < 0.01 && Math.abs(p.z - q.z) < 0.01;
  return from.length !== to.length || from.some((p, i) => !near(p, to[i] as Vec3));
}

const typeName = (type: Zone["type"]): string => TYPES.find(([id]) => id === type)?.[1] ?? type;

/** The type of Hue area a zone type is; Hue can't tell a desk from a custom one. */
const hueType = (type: Zone["type"]): string =>
  type === "screen" || type === "music" ? type : type === "room" ? "3dspace" : "other";

/** Where Hue has a light: its first and last place, in Hue's [-1, 1]. */
function hueEnds(target: Target, { x, y, z }: Bounds): Vec3[] {
  const all = places(target);
  const [first, last] = [all[0], all.at(-1)];
  const clamped = (n: number): number => Math.min(1, Math.max(-1, n));
  return (first && last ? (all.length > 1 ? [first, last] : [first]) : []).map((p) => ({
    x: clamped((2 * p.x) / x),
    y: clamped((2 * p.y) / y),
    z: clamped((2 * p.z) / z - 1),
  }));
}

function sameEnds(a: readonly Vec3[], b: readonly Vec3[]): boolean {
  const near = (p: Vec3, q: Vec3): boolean => Math.max(...[p.x - q.x, p.y - q.y, p.z - q.z].map(Math.abs)) <= 2e-3;
  return a.length === b.length && a.every((p, i) => near(p, b[i] as Vec3));
}

const hueName = (zone: Zone): string => [...zone.name].slice(0, HUE_NAME).join("");

/** What the Hue area `hue` (as an import reads it) becomes when it is written from `after`. */
function areaChanges(after: Zone, instance: string, hue: Zone): string[] {
  const changes: string[] = [];
  if (hueName(after) !== hue.name) changes.push(`Its name changes from “${hue.name}” to “${hueName(after)}”.`);
  const [from, to] = [hueType(hue.type), hueType(after.type)];
  if (from !== to) changes.push(`Its type changes from ${HUE_TYPES[from]} to ${HUE_TYPES[to]}.`);
  const own = after.targets.filter((t) => t.provider.instance === instance);
  for (const t of hue.targets) if (!own.some((o) => o.id === t.id)) changes.push(`Removes ${t.name}.`);
  for (const t of own) {
    const old = hue.targets.find((o) => o.id === t.id);
    if (!old) changes.push(`Adds ${t.name}.`);
    else if (!sameEnds(hueEnds(old, hue.bounds), hueEnds(t, after.bounds))) changes.push(`Moves ${t.name}.`);
  }
  return changes.length ? changes : ["Its lights are written again."];
}

export interface Changes {
  zone: string[];
  bridge: string[];
  /** The area `bridge` is about; empty for a new one. */
  area: string;
}

/** What a preview says would change, on each side; `hue` is the area as it is, when there is one. */
export function changesOf(before: Zone, answer: Answer, instance: string, hue: Zone | null): Changes {
  const after = answer.zone;
  const zone: string[] = [];
  if (after.name !== before.name) zone.push(`Its name becomes “${after.name}”.`);
  if (after.type !== before.type) zone.push(`Its type becomes ${typeName(after.type)}.`);
  const same = (t: Target) => (o: Target) => o.id === t.id && o.provider.instance === t.provider.instance;
  for (const t of after.targets) {
    const old = before.targets.find(same(t));
    if (!old) zone.push(`Adds ${t.name}.`);
    else if (moved(old, t)) zone.push(`Moves ${t.name}.`);
  }
  for (const t of before.targets) {
    if (!after.targets.some(same(t))) zone.push(`Removes ${t.name}, with its settings here.`);
  }
  let bridge: string[] = [];
  if (answer.changesBridge && hue) bridge = areaChanges(after, instance, hue);
  else if (answer.changesBridge) {
    const lights = after.targets.filter((t) => t.provider.instance === instance).map((t) => t.name);
    bridge = [`Makes a new Hue area “${hueName(after)}” with ${lights.join(", ")}.`];
  }
  return { zone, bridge, area: hue?.name ?? "" };
}

const LIGHT = "light:";

/** The lights in conflict that the zone hasn't: only the bridge knows their names. */
export const unnamed = (conflicts: readonly Conflict[], zone: Zone): string[] =>
  conflicts
    .filter((c) => c.key.startsWith(LIGHT))
    .map((c) => c.key.slice(LIGHT.length))
    .filter((id) => !zone.targets.some((t) => t.id === id));

export function conflictTitle(conflict: Conflict, zone: Zone, names: Readonly<Record<string, string>>): string {
  if (conflict.key === "name") return "Name";
  if (conflict.key === "type") return "Type";
  const id = conflict.key.slice(LIGHT.length);
  return zone.targets.find((t) => t.id === id)?.name ?? names[id] ?? `Light ${id}`;
}

/** Hue's [-1, 1] in the zone's box, in words (docs/architecture/spatial-model.md#coordinate-conversion-with-hue). */
function placeText(value: unknown, bounds: Bounds): string {
  const { x, y, z } = value as Vec3;
  const metres = (n: number): string => `${Math.abs(n).toFixed(1)} m`;
  const across = (x * bounds.x) / 2;
  const along = (y * bounds.y) / 2;
  const up = ((z + 1) * bounds.z) / 2;
  const parts = [
    Math.abs(across) < 0.05 ? "" : `${metres(across)} ${across > 0 ? "right" : "left"}`,
    Math.abs(along) < 0.05 ? "" : `${metres(along)} ${along > 0 ? "to the front" : "to the back"}`,
  ].filter(Boolean);
  return `${parts.join(", ") || "in the middle"}, ${metres(up)} up`;
}

/** One side of a conflict, in words. */
export function sideText(conflict: Conflict, side: Side, zone: Zone): string {
  const value = conflict[side];
  if (conflict.key === "name") return `“${text(value)}”`;
  if (conflict.key === "type") return HUE_TYPES[text(value)] ?? text(value);
  if (!Array.isArray(value) || !value.length) return side === "folo" ? "Not in this zone" : "Not in the Hue area";
  return value.map((p) => placeText(p, zone.bounds)).join(" → ");
}

export interface SyncState {
  stage: "idle" | "area" | "conflicts" | "preview";
  mode: Linked;
  /** The bridge it syncs through. */
  instance: string;
  areas: readonly Area[];
  /** The chosen area; empty for a new one. */
  area: string;
  answer: Answer | null;
  /** What the preview shows. */
  changes: Changes | null;
  sides: Resolutions;
  /** Names of lights the zone doesn't have. */
  names: Readonly<Record<string, string>>;
  busy: boolean;
  /** Being written: too late to leave or to choose again. */
  applying: boolean;
  /** The check found conflicts that nobody settled. */
  unsettled: boolean;
  /** The last sync didn't work, and may not be repeated by itself. */
  failed: boolean;
  error: string;
  note: string;
}

export const REST: SyncState = {
  stage: "idle",
  mode: "two_way",
  instance: "",
  areas: [],
  area: "",
  answer: null,
  changes: null,
  sides: {},
  names: {},
  busy: false,
  applying: false,
  unsettled: false,
  failed: false,
  error: "",
  note: "",
};

export interface SyncHost {
  client: Client;
  /** The zone as it is now. */
  zone(): Zone;
  providers(): readonly ProviderInstance[];
  zones(): readonly Zone[];
  /** Stores the zone's `hue_sync`; it fails when the node doesn't have it. */
  store(sync: HueSync): Promise<void>;
  /** A request that changes documents: `session.run`. */
  run<T>(action: (client: Client) => Promise<T>): Promise<T>;
}

/** The person left the step while its request was under way. */
const LEFT = Symbol("left");

/** One look at what a sync would do. */
interface Look {
  answer: Answer;
  changes: Changes;
  names: Readonly<Record<string, string>>;
  /** All that it depends on and says: the same again only when nothing changed. */
  print: string;
}

export function createSync(host: SyncHost, emit: (state: SyncState) => void) {
  let state = REST;
  /** The `print` of the preview that is shown. */
  let shown = "";
  /** The steps settle a sync that is on already, not a new one. */
  let linked = false;
  /** Every conflict met so far: the node tells only those that no side was chosen for. */
  let open: Answer | null = null;
  /** Raised by leaving or choosing again, so that an answer still to come changes nothing. */
  let turn = 0;
  const set = (change: Partial<SyncState>): void => emit((state = { ...state, ...change }));
  const words = (cause: unknown): string => (cause instanceof Error ? cause.message : String(cause));

  /** One at a time; a failure is shown and leaves the step as it is. */
  async function attempt(action: () => Promise<void>): Promise<void> {
    if (state.busy) return;
    const mine = turn;
    set({ busy: true, error: "", note: "" });
    try {
      await action();
    } catch (cause) {
      if (cause !== LEFT && mine === turn) set({ error: words(cause) });
    }
    if (mine === turn) set({ busy: false, applying: false });
  }

  /** The answer of a request, unless the person left or chose again meanwhile. */
  async function answered<T>(request: Promise<T>): Promise<T> {
    const mine = turn;
    let result: T;
    try {
      result = await request;
    } catch (cause) {
      throw mine === turn ? cause : LEFT;
    }
    if (mine !== turn) throw LEFT;
    return result;
  }
  const syncs = (instance: string, body: Values): Promise<Values> =>
    answered(changeAdmin(host.client, instance, "zone_sync", body));
  const areasOf = (instance: string): Promise<Area[]> => answered(readAreas(host.client, instance));

  /** What is still loading or shown was asked for with other choices. */
  function drop(): void {
    turn++;
    shown = "";
    set({ busy: false, changes: null, error: "" });
  }

  const areaOf = (zone: Zone): string => (linked ? zone.hue_sync.configuration_id : state.area);

  /** The other zone this area belongs to, as the node sees it. */
  function owner(): Zone | undefined {
    const zone = host.zone();
    return linked ? heldBy(host.zones(), zone) : usedBy(host.zones(), zone, state.area);
  }

  /** The area as it is on the bridge, by an import's dry run into no zone. */
  const hueSide = async (area: string): Promise<Zone> =>
    readAnswer(await syncs(state.instance, { mode: "import", configuration_id: area, dry_run: true })).zone;

  async function look(): Promise<Look> {
    const zone = host.zone();
    const area = areaOf(zone);
    const body = linked ? linkedBody(zone, true, state.sides) : draftBody(zone, state.mode, state.area, state.sides);
    const answer = readAnswer(await syncs(state.instance, body));
    let hue: Zone | null = null;
    // What the bridge loses has to be told, so a failure here is one of the preview
    if (answer.changesBridge && answer.configurationId) hue = await hueSide(answer.configurationId);
    else if (area && unnamed(answer.conflicts, zone).length) {
      hue = await hueSide(area).catch((cause: unknown) => {
        if (cause === LEFT) throw cause;
        // The lights' ids will do
        return null;
      });
    }
    return {
      answer,
      changes: changesOf(zone, answer, state.instance, hue),
      names: Object.fromEntries((hue?.targets ?? []).map((t) => [t.id, t.name])),
      print: JSON.stringify([partsOf(zone), partsOf(answer.zone), hue && partsOf(hue), answer]),
    };
  }

  /** Keeps the conflicts of a look beside the earlier ones, whose sides stay chosen. */
  function collect({ answer, names }: Look): Partial<SyncState> {
    const earlier = (open?.conflicts ?? []).filter((c) => !answer.conflicts.some((n) => n.key === c.key));
    open = { ...answer, conflicts: [...earlier, ...answer.conflicts] };
    return { answer: open, changes: null, names: { ...state.names, ...names } };
  }

  function show(seen: Look): void {
    if (seen.answer.conflicts.length) return set({ stage: "conflicts", ...collect(seen) });
    shown = seen.print;
    set({ stage: "preview", answer: seen.answer, changes: seen.changes });
  }

  /** The bridge that has the zone's area, with its areas. */
  async function find(zone: Zone): Promise<{ instance: string; areas: Area[] }> {
    const bridges = bridgesFor(zone, host.providers());
    let failure: unknown;
    for (const { id } of bridges) {
      try {
        const areas = await areasOf(id);
        if (bridges.length === 1 || areas.some((a) => a.id === zone.hue_sync.configuration_id))
          return { instance: id, areas };
      } catch (cause) {
        if (cause === LEFT) throw cause;
        failure = cause;
      }
    }
    throw failure ?? new Error("No connected bridge has this zone's Hue area.");
  }

  async function choose(instance: string): Promise<void> {
    set({ instance, areas: [], area: "" });
    const areas = await areasOf(instance);
    // The one it had before sync was switched off, unless another zone has it now
    const before = host.zone().hue_sync.configuration_id;
    const free = areas.some((a) => a.id === before) && !usedBy(host.zones(), host.zone(), before);
    set({ areas, area: free ? before : "" });
  }

  /** Stores the link; when that fails, the zone reads as the node has it. */
  async function store(sync: HueSync): Promise<void> {
    const before = host.zone().hue_sync;
    try {
      await host.store(sync);
    } catch (cause) {
      host.store(before).catch(() => undefined);
      throw cause;
    }
  }

  return {
    /** Opens the steps for a mode; the zone isn't changed yet. */
    begin(mode: Linked): Promise<void> {
      return attempt(async () => {
        linked = false;
        open = null;
        const [first] = bridgesFor(host.zone(), host.providers());
        set({ ...REST, busy: true, stage: "area", mode });
        if (first) await choose(first.id);
      });
    },
    bridge(instance: string): Promise<void> {
      if (state.applying) return Promise.resolve();
      drop();
      open = null;
      set({ sides: {}, answer: null });
      return attempt(() => choose(instance));
    },
    area(area: string): void {
      if (state.applying || usedBy(host.zones(), host.zone(), area)) return;
      drop();
      open = null;
      set({ area, sides: {} });
    },
    side(key: string, side: Side): void {
      if (state.applying) return;
      drop();
      set({ sides: { ...state.sides, [key]: side } });
    },
    /** The preview, or the conflicts that come before it. */
    preview: (): Promise<void> => attempt(async () => show(await look())),

    /** Does what the preview showed, and nothing else. */
    apply: (): Promise<void> =>
      attempt(async () => {
        if (state.stage !== "preview" || !shown) return;
        set({ applying: true });
        const other = owner();
        if (other) {
          set({ stage: linked ? "idle" : "area", changes: null, area: "" });
          throw new Error(`The zone ${other.name} syncs this Hue area now.`);
        }
        // Either side may have changed while the person read
        const again = await look();
        if (again.print !== shown) {
          show(again);
          set({ error: "Something changed meanwhile. This is how it is now." });
          return;
        }
        const { instance, sides, area } = state;
        const name = again.changes.area || state.areas.find((a) => a.id === area)?.name || hueName(again.answer.zone);
        if (!linked) await store({ mode: state.mode, configuration_id: area });
        linked = true;
        let answer: Answer;
        try {
          answer = readAnswer(
            await host.run((client) =>
              changeAdmin(client, instance, "zone_sync", linkedBody(host.zone(), false, sides)),
            ),
          );
        } catch (cause) {
          set({ stage: "idle", answer: null, changes: null, failed: true });
          throw new Error(`Sync is on, but it didn't work: ${words(cause)}`, { cause });
        }
        // Something changed in between: nothing was written
        if (answer.conflicts.length) return show({ ...again, answer });
        open = null;
        set({ ...REST, busy: true, note: `In step with “${name}”.` });
      }),

    /** After a sync that failed: a new preview first, as things may have changed. */
    again: (): Promise<void> =>
      attempt(async () => {
        linked = true;
        if (!state.instance) set(await find(host.zone()));
        set({ mode: host.zone().hue_sync.mode as Linked });
        show(await look());
        set({ failed: false });
      }),

    /** Looks at a zone whose sync is on. Nothing is written, and the person isn't led away. */
    check: (): Promise<void> =>
      attempt(async () => {
        const zone = host.zone();
        // Another zone has its area: the node doesn't sync it, and neither may a person here
        if (zone.hue_sync.mode === "off" || heldBy(host.zones(), zone)) return;
        linked = true;
        open = null;
        const { instance, areas } = await find(zone);
        set({ ...REST, busy: true, instance, areas, mode: zone.hue_sync.mode });
        const seen = await look();
        if (seen.answer.conflicts.length) return set({ ...collect(seen), unsettled: true });
        const { zone: here, bridge } = seen.changes;
        const name = areas.find((a) => a.id === zone.hue_sync.configuration_id)?.name ?? zone.name;
        if (seen.answer.changesBridge && !seen.answer.configurationId) {
          // The node makes an area once: after a failure only a changed zone is tried again
          set({ failed: true, note: "Its Hue area hasn't been made yet." });
        } else if (here.length + bridge.length) set({ note: "FOLO is about to bring both sides in step." });
        else set({ note: `In step with “${name}”.` });
      }),

    /** Opens the conflicts that the check found. */
    settle(): void {
      if (state.unsettled && open) set({ stage: "conflicts", answer: open, error: "", note: "" });
    },

    /** Leaves the area on the bridge, and its id in the zone. */
    off(): Promise<void> {
      if (state.applying) return Promise.resolve();
      drop();
      return attempt(async () => {
        try {
          await store({ mode: "off", configuration_id: host.zone().hue_sync.configuration_id });
        } catch (cause) {
          throw new Error(`Hue sync is still on: ${words(cause)}`, { cause });
        }
        linked = false;
        open = null;
        set({ ...REST, busy: true, note: "Hue sync is off. The Hue area stays as it is." });
      });
    },
    cancel(): void {
      if (state.applying) return;
      drop();
      set({ stage: "idle", answer: null, sides: {}, unsettled: linked && !!open });
    },
    back(): void {
      if (state.applying) return;
      const settling = state.stage === "preview" && open;
      drop();
      if (settling) set({ stage: "conflicts", answer: open });
      else set({ stage: linked ? "idle" : "area", answer: null });
    },
  };
}
