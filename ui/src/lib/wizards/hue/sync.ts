// A zone's Hue sync (docs/integrations/hue.md#screens): what a sync would change,
// the conflicts a person settles, and the steps between them. Nothing is stored or
// written to a bridge before `apply()`.

import { ApiError, type Client } from "../../api/client";
import type { ProviderInstance, Zone } from "../../api/types";
import { changeAdmin, list, record, text, type Values } from "../../devices/admin";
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

export interface Changes {
  zone: string[];
  bridge: string[];
}

/** What a preview says would change, on each side. */
export function changesOf(before: Zone, answer: Answer, area: string): Changes {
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
  for (const t of before.targets) if (!after.targets.some(same(t))) zone.push(`Removes ${t.name}.`);
  const made = [...after.name].slice(0, HUE_NAME).join("");
  const bridge = !answer.changesBridge
    ? []
    : answer.configurationId
      ? [`Changes the Hue area “${area}” to match.`]
      : [`Makes a new Hue area “${made}”.`];
  return { zone, bridge };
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
  sides: Resolutions;
  /** Names of lights the zone doesn't have. */
  names: Readonly<Record<string, string>>;
  busy: boolean;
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
  sides: {},
  names: {},
  busy: false,
  error: "",
  note: "",
};

export interface SyncHost {
  client: Client;
  /** The zone as it is now. */
  zone(): Zone;
  providers(): readonly ProviderInstance[];
  /** Stores the zone's `hue_sync`. */
  store(sync: HueSync): void;
  /** A request that changes documents: `session.run`. */
  run<T>(action: (client: Client) => Promise<T>): Promise<T>;
}

/** The person left the step while its request was under way. */
const LEFT = Symbol("left");

export function createSync(host: SyncHost, emit: (state: SyncState) => void) {
  let state = REST;
  /** The zone the preview or the conflicts are of. */
  let seen = "";
  /** The steps settle a sync that is on already, not a new one. */
  let linked = false;
  /** The conflicts the sides were chosen for, to go back to. */
  let open: Answer | null = null;
  /** Raised by leaving, so that an answer still to come changes nothing. */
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
      if (cause !== LEFT) set({ error: words(cause) });
    }
    if (mine === turn) set({ busy: false });
  }

  /** The answer of a request, unless the person left meanwhile. */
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

  const areaName = (): string => state.areas.find((a) => a.id === state.area)?.name ?? "";

  /** The names of the area's lights: an import's dry run has them, by the ids conflicts use. */
  async function namesOf(answer: Answer): Promise<Record<string, string>> {
    if (!unnamed(answer.conflicts, host.zone()).length) return {};
    try {
      const body = { mode: "import", configuration_id: state.area, dry_run: true };
      const area = record((await syncs(state.instance, body)).zone);
      return Object.fromEntries(list(area.targets).map((t) => [text(t.id), text(t.name)]));
    } catch (cause) {
      if (cause === LEFT) throw cause;
      // Their ids will do
      return {};
    }
  }

  async function show(answer: Answer): Promise<void> {
    if (!answer.conflicts.length) return set({ stage: "preview", answer });
    const names = await namesOf(answer);
    // A side chosen before is kept while its conflict is still there
    const sides = Object.fromEntries(
      Object.entries(state.sides).filter(([key]) => answer.conflicts.some((c) => c.key === key)),
    );
    open = answer;
    set({ stage: "conflicts", answer, names, sides });
  }

  async function ask(): Promise<void> {
    const zone = host.zone();
    const body = linked ? linkedBody(zone, true, state.sides) : draftBody(zone, state.mode, state.area, state.sides);
    seen = partsOf(zone);
    await show(readAnswer(await syncs(state.instance, body)));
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
    // The one it had before sync was switched off
    const before = host.zone().hue_sync.configuration_id;
    set({ areas, area: areas.some((a) => a.id === before) ? before : "" });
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
    bridge: (instance: string): Promise<void> => attempt(() => choose(instance)),
    area(area: string): void {
      open = null;
      set({ area, sides: {}, error: "" });
    },
    side: (key: string, side: Side): void => set({ sides: { ...state.sides, [key]: side } }),
    /** The preview, or the conflicts that come before it. */
    preview: (): Promise<void> => attempt(ask),

    /** Does what the preview showed. */
    apply: (): Promise<void> =>
      attempt(async () => {
        if (state.stage !== "preview") return;
        if (partsOf(host.zone()) !== seen) {
          await ask();
          set({ error: "The zone changed meanwhile, so this is a new preview." });
          return;
        }
        const { instance, sides, area } = state;
        const name = areaName() || host.zone().name;
        const first = !linked;
        if (first) host.store({ mode: state.mode, configuration_id: area });
        linked = true;
        let answer: Answer;
        try {
          answer = readAnswer(
            await answered(
              host.run((client) => changeAdmin(client, instance, "zone_sync", linkedBody(host.zone(), false, sides))),
            ),
          );
        } catch (cause) {
          if (cause === LEFT) throw cause;
          const unsaved = cause instanceof ApiError && cause.code === "unsaved";
          set({ stage: "idle", answer: null });
          throw first && !unsaved ? new Error(`Sync is on, but couldn't run yet: ${words(cause)}`) : cause;
        }
        // Something changed since the preview: nothing was written
        if (answer.conflicts.length) {
          seen = partsOf(host.zone());
          set({ area: answer.configurationId || area });
          await show(answer);
          return;
        }
        set({ stage: "idle", answer: null, sides: {}, note: `In step with “${name}”.` });
      }),

    /** Looks at a zone whose sync is on. Nothing is written. */
    check: (): Promise<void> =>
      attempt(async () => {
        const zone = host.zone();
        if (zone.hue_sync.mode === "off") return;
        linked = true;
        open = null;
        const { instance, areas } = await find(zone);
        set({ instance, areas, area: zone.hue_sync.configuration_id, mode: zone.hue_sync.mode, sides: {} });
        seen = partsOf(zone);
        const answer = readAnswer(await syncs(instance, linkedBody(zone, true)));
        if (answer.conflicts.length) return show(answer);
        const { zone: here, bridge } = changesOf(zone, answer, areaName());
        const waiting = here.length + bridge.length > 0;
        set({
          note: waiting ? "FOLO is about to bring both sides in step." : `In step with “${areaName() || zone.name}”.`,
        });
      }),

    /** Leaves the area on the bridge, and its id in the zone. */
    off(): void {
      host.store({ mode: "off", configuration_id: host.zone().hue_sync.configuration_id });
      linked = false;
      turn++;
      set({ ...REST, note: "Hue sync is off. The Hue area stays as it is." });
    },
    cancel(): void {
      turn++;
      set({ stage: "idle", answer: null, sides: {}, busy: false, error: "" });
    },
    back(): void {
      if (state.stage === "preview" && open) set({ stage: "conflicts", answer: open, error: "" });
      else set({ stage: linked ? "idle" : "area", answer: null, error: "" });
    },
  };
}
