// Taking back what the screen-sync wizard did. A leftover isn't harmless: an
// assigned surface or a screen left on can keep a computer's screen captured
// (ADR-0037 D3). So each part is put back by itself, only where it still is as
// the wizard left it, and whatever moved on elsewhere is named and left alone.

import type { ShowDocument, SourcesDocument, ZonesDocument } from "../../api/types";
import type { Session } from "../../stores/session";
import { activate } from "../../zones/draft";
import { inTurn, stopAsking } from "./turns";

/** Each zone's stored switch and lights, in the document's order: what decides which of them is on. */
export type Arrangement = readonly { id: string; active: boolean; targets: string }[];

export interface Activation {
  before: Arrangement;
  /** The zones that gave their lights up, and were lit until then. */
  lit: readonly string[];
  /** The zones that were on in the file only, as another one had their lights, and no longer are. */
  waiting: readonly string[];
}

/**
 * What one save changed. Each part is noted in the same step that changes it,
 * and lives only as long as the Undo of that save: a note of an earlier or an
 * abandoned run could switch on a screen that someone has switched off since.
 */
export interface Change {
  zone: { id: string; name: string };
  source: string;
  surface: string;
  /** The source's screens that were on, and the one the save switched on in their place. */
  screens?: { was: string[]; now: string };
  /** The zone was turned on. */
  on?: Activation;
  /** The surface was added to the source's own list. */
  assigned?: boolean;
  order?: { was: string[]; now: string[] };
  /** `copy`: the scene the wizard added, as the node stored it; empty until that is known. */
  scene?: { was: string | undefined; now: string; copy?: string };
}

/** JSON with its keys in order, to compare what may have been written by another. */
export const canonical = (value: unknown): string =>
  JSON.stringify(value, (_, v: unknown) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)))
      : v,
  );

const same = (a: readonly string[], b: readonly string[]): boolean => canonical(a) === canonical(b);
const sameSet = (a: readonly string[], b: readonly string[]): boolean => same([...a].sort(), [...b].sort());

export const arrangement = (doc: ZonesDocument): Arrangement =>
  doc.zones.map((z) => ({ id: z.id, active: z.active, targets: canonical(z.targets) }));

const nameIn = (doc: ZonesDocument, id: string): string => doc.zones.find((z) => z.id === id)?.name ?? id;

/** Whether there is anything to take back. */
export const changed = (change: Change): boolean =>
  !!(change.screens || change.on || change.assigned || change.order || change.scene);

/**
 * Notes that `now` is switched on in place of `on`. After a failed save the
 * second try finds what the first one wrote, and keeps its note; anything else
 * it finds is someone's choice since, and is what Undo goes back to.
 */
export function noteScreens(change: Change, on: readonly string[], now: string): void {
  const first = change.screens && sameSet(on, [change.screens.now]) ? change.screens.was : [...on];
  if (sameSet(first, [now])) delete change.screens;
  else change.screens = { was: first, now };
}

/** Each of these changes `doc` where it can, and answers what it had to leave. */
export function undoShow(doc: ShowDocument, change: Change): string[] {
  const { scene, zone } = change;
  if (!scene) return [];
  const left: string[] = [];
  const now = doc.active[zone.id];
  if (now === scene.now) {
    if (scene.was === undefined) {
      doc.active = Object.fromEntries(Object.entries(doc.active).filter(([id]) => id !== zone.id));
    } else if (doc.scenes.some((s) => s.id === scene.was)) {
      doc.active[zone.id] = scene.was;
    } else {
      // Its Screen layer mustn't stay on for want of the old scene
      doc.active = Object.fromEntries(Object.entries(doc.active).filter(([id]) => id !== zone.id));
      left.push(`the scene ${zone.name} had is gone, so it plays none`);
    }
  } else if (now !== scene.was) {
    left.push(`${zone.name} was given another scene since`);
  }
  if (scene.copy === undefined) return left;
  const made = doc.scenes.find((s) => s.id === scene.now);
  if (!made) return left;
  if (Object.values(doc.active).includes(made.id) || doc.default_scene === made.id) {
    left.push(`the scene ${made.name} is in use, so it is kept`);
  } else if (canonical(made) !== scene.copy) {
    left.push(`the scene ${made.name} was changed since, so it is kept`);
  } else {
    doc.scenes = doc.scenes.filter((s) => s.id !== made.id);
  }
  return left;
}

/**
 * Puts the screens that were on back only while exactly the wizard's is on.
 * Otherwise someone has switched since, and it switches none on: the wizard's
 * goes off, and the rest stays as it is.
 */
export function undoSources(doc: SourcesDocument, change: Change): string[] {
  const source = doc.sources.find((s) => s.id === change.source);
  if (!source) return [];
  if (change.assigned) source.surfaces = source.surfaces.filter((id) => id !== change.surface);
  if (!change.screens) return [];
  const { was, now } = change.screens;
  const { screens } = source.inputs;
  const on = screens.filter((s) => s.enabled).map((s) => s.id);
  if (sameSet(on, was)) return [];
  // Only the switches: what was set about the bars meanwhile stays
  if (sameSet(on, [now])) {
    for (const screen of screens) screen.enabled = was.includes(screen.id);
    return [];
  }
  for (const screen of screens) if (screen.id === now) screen.enabled = false;
  const whose = change.source === "local" ? "this computer" : source.name;
  return on.some((id) => id !== now)
    ? [`another screen of ${whose} was switched on since, and stays on`]
    : [`the screen of ${whose} was switched off since, so none is on now`];
}

export function undoOrder(doc: ZonesDocument, change: Change): string[] {
  const { order, zone } = change;
  const surface = doc.zones.find((z) => z.id === zone.id)?.surfaces.find((s) => s.id === change.surface);
  if (!order || !surface || same(surface.sources, order.was)) return [];
  if (!same(surface.sources, order.now)) return [`the order of the sources of ${zone.name} was changed since`];
  surface.sources = [...order.was];
  return [];
}

/**
 * The zones to switch on again in the file only: they had lost their lights to
 * a zone before them. They light up nothing as long as every other zone is as
 * it was then; otherwise one could take lights that are in use now.
 */
export function stillWaiting(doc: ZonesDocument, { before, waiting }: Activation): { ids: string[]; left: string[] } {
  const now = arrangement(doc);
  const ids = waiting.filter((id) => now.some((z) => z.id === id && !z.active));
  const then = before.map((b) => (ids.includes(b.id) ? { ...b, active: false } : b));
  if (canonical(then) === canonical(now)) return { ids, left: [] };
  return {
    ids: [],
    left: ids.map((id) => `${nameIn(doc, id)} was waiting for lights another zone had, and is off now`),
  };
}

/** What turning `zone` on did to the others; `lit` are those that held its lights. */
export function activation(
  before: Arrangement,
  after: ZonesDocument,
  zone: string,
  lit: readonly string[],
): Activation {
  const off = (id: string): boolean =>
    before.some((z) => z.id === id && z.active) && after.zones.some((z) => z.id === id && !z.active);
  return {
    before,
    lit: lit.filter(off),
    waiting: before.filter((b) => b.active && (b.id === zone || (!lit.includes(b.id) && off(b.id)))).map((b) => b.id),
  };
}

type Store<D> = { value: D | null; edit(key: string, change: (doc: D) => void): void };

/** Saves nothing when there is nothing to put back. */
function apply<D>(store: Store<D>, key: string, change: (doc: D) => string[]): string[] {
  if (!store.value) throw new Error("the documents aren't loaded");
  const tried = structuredClone(store.value);
  const left = change(tried);
  if (canonical(tried) !== canonical(store.value)) store.edit(key, (doc) => void change(doc));
  return left;
}

/**
 * Puts back all of it, and answers what couldn't be. It can be run again after
 * a failure: what is back already is passed over.
 */
export function takeBack(session: Session, change: Change): Promise<string[]> {
  stopAsking(session);
  return inTurn(session, () => undoNow(session, change));
}

async function undoNow(session: Session, change: Change): Promise<string[]> {
  const { zones, show, sources } = session;
  const left: string[] = [];
  // Reads every document anew first, to compare with how things are now
  await session.run((client) => client.get("/state"));

  if (change.scene?.copy === "") {
    // Its save had failed, and went through just now
    change.scene.copy = canonical(show.value?.scenes.find((s) => s.id === change.scene?.now));
  }
  // What captures the screen goes first, and is saved before anything else can fail
  left.push(...apply<SourcesDocument>(sources, change.source, (doc) => undoSources(doc, change)));
  left.push(...apply<ShowDocument>(show, change.zone.id, (doc) => undoShow(doc, change)));
  for (const document of [sources, show]) {
    if (!(await document.flush())) throw new Error("it couldn't be saved");
  }
  left.push(...apply<ZonesDocument>(zones, change.zone.id, (doc) => undoOrder(doc, change)));

  const { on, zone } = change;
  if (on) {
    // This saves the edits above before it does anything
    await session.run(async (client) => {
      const doc = zones.value;
      const one = (id: string): ZonesDocument["zones"][number] | undefined => doc?.zones.find((z) => z.id === id);
      if (!doc || !one(zone.id)) return;
      if (one(zone.id)?.active) await client.post("/zones/{id}/deactivate", { path: { id: zone.id } });
      for (const id of on.lit) {
        const other = one(id);
        if (!other || other.active) continue;
        // Never takes over: the lights may have found other use
        const holders = await activate(client, id, false);
        if (!holders.length) continue;
        left.push(`${other.name} stays off, as ${holders.map((h) => nameIn(doc, h)).join(", ")} has its lights now`);
      }
    });
    if (zones.value) {
      const waiting = stillWaiting(zones.value, on);
      for (const id of waiting.ids) {
        zones.edit(id, (doc) => {
          for (const each of doc.zones) if (each.id === id) each.active = true;
        });
      }
      left.push(...waiting.left);
    }
  }
  if (!(await zones.flush())) throw new Error("it couldn't be saved");
  return left;
}
