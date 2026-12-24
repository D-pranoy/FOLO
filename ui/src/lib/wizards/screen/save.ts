// The zone step's saves, one after the other. The screen's switch comes last,
// once the zone and its scene are stored, so a setup that ends before that has
// switched no screen. That holds without the notes too: they live in the page
// only, and a reload after a failed save loses them, so that the next run takes
// the zone as it finds it.
//
// It doesn't mean that nothing new is captured. With another screen of the
// source on already, the zone shows that one from the scene's save until the
// switch, and when the switch fails, until Undo or a retry. The report says so.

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
  /** Whether the last try got as far as the screen's switch. */
  switching: boolean;
  /** After a failed try, the screen that is captured for the zone though it wasn't chosen. */
  captured: string;
}

export interface Plan {
  source: Source;
  sourceName: string;
  /** What to switch on; without one the screens stay as they are. */
  screen?: { input: ScreenInput; name: string };
  /** The names of the source's screens. */
  screenName: (id: string) => string;
  /** Take the lights over from these zones, as was agreed to. */
  takeOver: readonly string[];
}

const newId = (): string =>
  Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, "0")).join("");

export const newSetup = (zone: { id: string; name: string }, source: string): Setup => ({
  change: { zone: { id: zone.id, name: zone.name }, source, surface: "" },
  stored: new Set(),
  switching: false,
  captured: "",
});

const switchedOn = (source: Source | undefined): string[] =>
  (source?.inputs.screens ?? []).filter((s) => s.enabled).map((s) => s.id);

/** Whether the source has the zone's surface: first on it, and assigned to it. */
function placed({ zones, sources }: Session, change: Change, surface: string): boolean {
  const zone = zones.value?.zones.find((z) => z.id === change.zone.id);
  const source = sources.value?.sources.find((s) => s.id === change.source);
  return (
    zone?.surfaces.find((s) => s.id === surface)?.sources[0] === change.source && !!source?.surfaces.includes(surface)
  );
}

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
    if ((change.order || change.assigned) && placed(session, change, change.surface)) stored.add("place");
    if (change.scene) stored.add("scene");
    if (blocked.length) return blocked;
    const after = arrangement(await client.get("/zones"));
    // `run` passes over a failed read. Going on with a zone that is off here would write it so
    if (!zones.value || canonical(arrangement(zones.value)) !== canonical(after)) {
      throw new Error("the zones couldn't be read");
    }
    if (before && canonical(after) !== canonical(before)) {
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
  setup.switching = false;
  setup.captured = "";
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
  const { change } = setup;
  const on = switchedOn(source);
  const earlier = change.screens;
  setup.switching = true;
  noteScreens(change, on, screen.id);
  if (on.length === 1 && on[0] === screen.id) return;
  const input = source.inputs.screens.find((s) => s.id === screen.id) ?? screen;
  writeSource(session, source, (s) => (s.inputs.screens = onlyScreen(s.inputs.screens, input)));
  if (await sources.flush()) {
    setup.stored.add("screen");
    return;
  }
  // A failed save is kept for later, and that one would switch the screen on out of the blue.
  // So it is taken back, which also undoes one of which only the answer was lost
  const only = (ids: readonly string[]): void =>
    writeSource(session, source, (s) => {
      for (const each of s.inputs.screens) each.enabled = ids.includes(each.id);
    });
  only(on);
  let back = await sources.flush();
  if (!back) {
    try {
      // Drops the edit that waits, and shows which one the node has
      await sources.discard();
      back = !switchedOn(sources.value?.sources.find((s) => s.id === source.id)).includes(screen.id);
    } catch {
      // In doubt they go off: the edit that waits and Undo switch none of them on
      only([]);
      change.screens = { was: [], now: screen.id, ...(on.length ? { lost: true } : {}) };
      throw new Error();
    }
  }
  if (back) {
    // The switch didn't happen, so nothing of it is left for Undo
    if (earlier) change.screens = earlier;
    else delete change.screens;
  }
  throw new Error();
}

/** What a failed save has done and what not, looked up where it can be. */
export async function report(session: Session, setup: Setup, plan: Plan, cause: unknown): Promise<string> {
  const { change, stored } = setup;
  const { zone } = change;
  const { zones, show } = session;
  const nameOf = (id: string): string => zones.value?.zones.find((z) => z.id === id)?.name ?? id;
  const lit = (change.on?.lit ?? []).map(nameOf).join(", ");
  const saved: string[] = [];
  const not: string[] = [];

  if (stored.has("on")) saved.push(lit ? `${zone.name} is on, and ${lit} off` : `${zone.name} is on`);
  else if (change.on || !zones.value?.zones.find((z) => z.id === zone.id)?.active) not.push(`turning ${zone.name} on`);

  const at = zones.value?.zones.find((z) => z.id === zone.id);
  const surface = at && show.value ? surfaceFor(at, show.value) : undefined;
  if (stored.has("place")) saved.push(`${plan.sourceName} drives its screen surface`);
  else if (change.order || change.assigned || !surface || !placed(session, change, surface.id)) {
    not.push(`giving its screen surface to ${plan.sourceName}`);
  }

  if (stored.has("scene")) saved.push("it plays a scene with the screen");
  else if (change.scene || !at || !show.value || !screenSurfaces(at, show.value).length)
    not.push("its scene with the screen");

  let screens = "";
  if (plan.screen) {
    const { name, input } = plan.screen;
    const on = await session.client.get("/sources").then(
      (doc) => switchedOn(doc.sources.find((s) => s.id === change.source)),
      () => undefined,
    );
    // All but the switch is there, so what is on is captured
    const ready = !not.length;
    if (on?.includes(input.id)) screens = ` ${name} is on${setup.switching ? " all the same" : " already"}.`;
    else {
      not.push(`switching ${name} on`);
      if (on || !setup.switching) screens = ` No screen of ${plan.sourceName} was switched.`;
      else
        screens = ` Whether ${name} is on can't be told, as FOLO doesn't answer. All its screens go off once it does.`;
    }
    // The first that is on is the one captured
    if (ready && on?.[0] && on[0] !== input.id) {
      setup.captured = plan.screenName(on[0]);
      screens += ` ${setup.captured} is still on, so it is being captured for ${zone.name} now, until you undo this or try again.`;
    }
  }
  const why = cause instanceof Error && cause.message ? ` (${cause.message.replace(/\.$/, "")})` : "";
  return (
    (saved.length
      ? `Not everything could be saved${why}. Saved: ${saved.join("; ")}.`
      : `Nothing could be saved${why}.`) +
    (not.length ? ` Not saved: ${not.join("; ")}.` : "") +
    screens
  );
}
