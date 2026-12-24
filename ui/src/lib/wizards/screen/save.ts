// The zone step's saves, one after the other. The screen's switch comes last,
// once the zone and its scene are stored: until then nothing the wizard did has
// a screen captured that wasn't, however it ends. That holds without the notes
// too. They live in the page only, so a reload after a failed save loses them
// and the next run takes the zone as it finds it, but no screen was switched.

import type { ZonesDocument } from "../../api/types";
import type { ScreenInput } from "../../sources/sources";
import type { Session } from "../../stores/session";
import { writeSource, type Source } from "../../stores/source";
import { activate } from "../../zones/draft";
import { onlyScreen, putScreen, screenSurfaces, surfaceFor } from "./screen";
import { activation, arrangement, canonical, noteScreens, type Arrangement, type Change } from "./undo";

type Part = "on" | "place" | "scene" | "screen";

/** One setup, over all its tries: what it changed, and which of that the node has. */
export interface Setup {
  change: Change;
  stored: Set<Part>;
}

export interface Plan {
  source: Source;
  sourceName: string;
  /** What to switch on; without one the screens stay as they are. */
  screen?: { input: ScreenInput; name: string };
  /** Take the lights over from these zones, as was agreed to. */
  takeOver: readonly string[];
}

const newId = (): string =>
  Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, "0")).join("");

export const newSetup = (zone: { id: string; name: string }, source: string): Setup => ({
  change: { zone: { id: zone.id, name: zone.name }, source, surface: "" },
  stored: new Set(),
});

const switchedOn = (source: Source | undefined): string[] =>
  (source?.inputs.screens ?? []).filter((s) => s.enabled).map((s) => s.id);

/** Notes that the zone was turned on; what an earlier try noted stays. */
function noteOn(change: Change, before: Arrangement, after: ZonesDocument, held: readonly string[]): void {
  const on = activation(before, after, change.zone.id, held);
  change.on = {
    before: change.on?.before ?? before,
    lit: [...new Set([...(change.on?.lit ?? []), ...on.lit])],
    waiting: [...new Set([...(change.on?.waiting ?? []), ...on.waiting])],
  };
}

/** Turns the zone on; answers the zones that hold its lights when that wasn't agreed to. */
async function turnOn(session: Session, { change, stored }: Setup, agreed: readonly string[]): Promise<string[]> {
  const { zones, client } = session;
  const { id } = change.zone;
  let before: Arrangement | undefined;
  let held: string[] = [];
  let taking = false;
  try {
    const blocked = await session.run(async () => {
      before = arrangement(await client.get("/zones"));
      held = await activate(client, id, false);
      // Another zone may have taken the lights since the question
      if (!held.length || held.some((z) => !agreed.includes(z))) return held;
      taking = true;
      return activate(client, id, true);
    });
    // It saved what an earlier try couldn't
    if (change.order || change.assigned) stored.add("place");
    if (change.scene) stored.add("scene");
    if (before && zones.value && canonical(arrangement(zones.value)) !== canonical(before)) {
      noteOn(change, before, zones.value, held);
      stored.add("on");
    }
    return blocked;
  } catch (cause) {
    if (before) {
      // The answer may be all that was lost. What can't be read is noted as if it had
      // happened: Undo looks at each zone first, and passes over one that is as it was
      const was = before;
      const after = await client.get("/zones").catch(() => undefined);
      if (after && canonical(arrangement(after)) !== canonical(was)) {
        noteOn(change, was, after, held);
        stored.add("on");
      } else if (!after && (taking || !was.find((z) => z.id === id)?.active)) {
        const off = was.map((z) => ({ ...z, active: z.id === id || (z.active && !held.includes(z.id)) }));
        noteOn(change, was, { zones: off } as unknown as ZonesDocument, held);
      }
    }
    throw cause;
  }
}

/** Runs the saves; answers the zones that hold the lights, when they weren't agreed to. */
export async function save(session: Session, setup: Setup, plan: Plan, here: () => boolean): Promise<string[]> {
  const { zones, show, sources } = session;
  const { change, stored } = setup;
  const { id: zoneId, name } = change.zone;
  const keep = async (store: { flush(): Promise<boolean> }): Promise<void> => {
    if (!(await store.flush())) throw new Error();
  };
  const blocked = await turnOn(session, setup, plan.takeOver);
  if (blocked.length) return blocked;

  // As they are now: the documents were read anew
  const zone = zones.value?.zones.find((z) => z.id === zoneId);
  const surface = zone && show.value ? surfaceFor(zone, show.value) : undefined;
  if (!here() || !zone || !surface) throw new Error(`${name} was changed elsewhere meanwhile.`);
  const own = (): Source => sources.value?.sources.find((s) => s.id === plan.source.id) ?? plan.source;
  change.surface = surface.id;

  const was = [...surface.sources];
  if (was[0] !== change.source) {
    const now = [change.source, ...was.filter((each) => each !== change.source)];
    change.order = { was, now };
    zones.edit(zoneId, (doc) => {
      const at = doc.zones.find((z) => z.id === zoneId)?.surfaces.find((s) => s.id === surface.id);
      if (at) at.sources = now;
    });
    await keep(zones);
  }
  if (!own().surfaces.includes(surface.id)) {
    change.assigned = true;
    writeSource(session, plan.source, (s) => s.surfaces.push(surface.id));
    await keep(sources);
  }
  if (change.order || change.assigned) stored.add("place");

  const before = show.value;
  const scene = before?.active[zoneId];
  show.edit(zoneId, (doc) => putScreen(doc, zone, surface.role, newId));
  const plays = show.value?.active[zoneId];
  if (plays && plays !== scene) {
    // A first try may have added it already
    const mine = change.scene?.now === plays && change.scene.copy !== undefined;
    const added = mine || !before?.scenes.some((s) => s.id === plays);
    change.scene = { was: scene, now: plays, ...(added ? { copy: "" } : {}) };
  }
  await keep(show);
  if (change.scene) {
    stored.add("scene");
    if (change.scene.copy !== undefined) {
      // As the node stored it, to know later whether anyone changed it
      change.scene.copy = canonical(show.value?.scenes.find((s) => s.id === change.scene?.now));
    }
  }

  // Last, see above
  if (plan.screen) await switchOn(session, setup, own(), plan.screen.input);
  return [];
}

async function switchOn(session: Session, setup: Setup, source: Source, screen: ScreenInput): Promise<void> {
  const { sources } = session;
  const on = switchedOn(source);
  noteScreens(setup.change, on, screen.id);
  if (on.length === 1 && on[0] === screen.id) return;
  const input = source.inputs.screens.find((s) => s.id === screen.id) ?? screen;
  writeSource(session, source, (s) => (s.inputs.screens = onlyScreen(s.inputs.screens, input)));
  if (await sources.flush()) {
    setup.stored.add("screen");
    return;
  }
  // A failed save is kept for later, and that one would switch the screen on out of the blue.
  // So it is taken back, which also undoes one of which only the answer was lost
  writeSource(session, source, (s) => {
    for (const each of s.inputs.screens) each.enabled = on.includes(each.id);
  });
  await sources.flush();
  throw new Error();
}

/** What a failed save has done and what not, looked up where it can be. */
export async function report(session: Session, { change, stored }: Setup, plan: Plan, cause: unknown): Promise<string> {
  const { zone } = change;
  const { zones, show, sources } = session;
  const nameOf = (id: string): string => zones.value?.zones.find((z) => z.id === id)?.name ?? id;
  const lit = (change.on?.lit ?? []).map(nameOf).join(", ");
  const saved: string[] = [];
  const not: string[] = [];

  if (stored.has("on")) saved.push(lit ? `${zone.name} is on, and ${lit} off` : `${zone.name} is on`);
  else if (change.on || !zones.value?.zones.find((z) => z.id === zone.id)?.active) not.push(`turning ${zone.name} on`);

  if (stored.has("place")) saved.push(`${plan.sourceName} drives its screen surface`);
  const at = zones.value?.zones.find((z) => z.id === zone.id);
  const surface = at && show.value ? surfaceFor(at, show.value) : undefined;
  const assigned =
    !!surface && !!sources.value?.sources.find((s) => s.id === change.source)?.surfaces.includes(surface.id);
  if (!stored.has("place") && (change.order || change.assigned || surface?.sources[0] !== change.source || !assigned)) {
    not.push(`giving its screen surface to ${plan.sourceName}`);
  }

  if (stored.has("scene")) saved.push("it plays a scene with the screen");
  else if (change.scene || !at || !show.value || !screenSurfaces(at, show.value).length)
    not.push("its scene with the screen");

  let screens = "";
  if (plan.screen) {
    not.push(`switching ${plan.screen.name} on`);
    const own = await session.client.get("/sources").then(
      (doc) => switchedOn(doc.sources.find((s) => s.id === change.source)),
      () => undefined,
    );
    // Before its own step the wizard has written nothing about a screen
    if (!change.screens) screens = ` No screen of ${plan.sourceName} was switched.`;
    else if (!own) screens = ` Whether ${plan.screen.name} is on can't be told, as FOLO doesn't answer.`;
    else if (own.includes(plan.screen.input.id)) screens = ` ${plan.screen.name} is on all the same.`;
    else screens = ` The screens of ${plan.sourceName} are as they were.`;
  }
  const why = cause instanceof Error && cause.message ? ` (${cause.message.replace(/\.$/, "")})` : "";
  return (
    (saved.length
      ? `Not everything could be saved${why}. Saved: ${saved.join("; ")}.`
      : `Nothing could be saved${why}.`) + ` Not saved: ${not.join("; ")}.${screens}`
  );
}
