import { describe, expect, it } from "vitest";

import { createClient } from "../../api/client";
import type { State } from "../../api/types";
import { createSession, type Session } from "../../stores/session";
import { captureAgain } from "./again";
import { newSetup, save, type Plan } from "./save";
import { activation, arrangement, canonical, noteScreens, takeBack, undoneText, type Change } from "./undo";

const screen = (id: string, enabled: boolean) => ({ id, enabled, profile: "video", black_bars: { preset: "auto" } });

/** The documents after the wizard gave TV the screen `one`, taking Music's lights. */
function after() {
  const surface = { id: "panel", kind: "canvas", role: "canvas.screen", sources: ["local", "desk"] };
  const zone = (id: string, name: string, active: boolean, lamp: string, surfaces: object[] = []) => ({
    id,
    name,
    active,
    targets: [{ id: lamp }],
    surfaces,
  });
  const doc = { schema_version: 2, revision: 5, server_id: "a" };
  return {
    info: { id: "n" },
    effects: [],
    system: {},
    providers: { ...doc, providers: [] },
    zones: {
      ...doc,
      zones: [
        zone("music", "Music", false, "lamp"),
        zone("tv", "TV", true, "lamp", [surface]),
        zone("den", "Den", true, "x"),
      ],
    },
    show: {
      ...doc,
      active: { tv: "copy", music: "calm" },
      default_scene: "",
      scenes: [
        { id: "calm", name: "Calm", layers_by_role: {} },
        {
          id: "copy",
          name: "Screen sync",
          layers_by_role: { "canvas.screen": [{ id: "l", effect: { id: "screen" }, enabled: true }] },
        },
      ],
    },
    sources: {
      ...doc,
      sources: [
        {
          id: "local",
          name: "Source",
          surfaces: ["s1", "panel"],
          inputs: { screens: [screen("one", true), screen("two", false)] },
        },
      ],
    },
  };
}
type Documents = ReturnType<typeof after>;

/** What the wizard noted, unless `over` says otherwise. */
function change(docs: Documents, over: Partial<Change> = {}): Change {
  const zones = docs.zones as unknown as State["zones"];
  const before = arrangement(zones).map((z) =>
    z.id === "music" ? { ...z, active: true } : z.id === "tv" ? { ...z, active: false } : z,
  );
  return {
    zone: { id: "tv", name: "TV" },
    source: "local",
    surface: "panel",
    screens: { was: ["two"], now: "one" },
    on: activation(before, zones, "tv", ["music"]),
    assigned: true,
    order: { was: ["desk", "local"], now: ["local", "desk"] },
    scene: { was: "calm", now: "copy", copy: canonical(docs.show.scenes[1]) },
    ...over,
  };
}

/** A node over a fake fetch, with activation as folo-node's zones.rs does it: the first zone keeps a light. */
async function load(docs: Documents, fail: { path?: string; paths?: string[] } = {}) {
  const log: string[] = [];
  const answer = (body: unknown, status = 200): Response =>
    new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
  const lamp = (id: string): string | undefined => docs.zones.zones.find((z) => z.id === id)?.targets[0]?.id;
  const client = createClient({
    fetch: (input, init) => {
      const path = String(input).replace(/^.*\/api\/v1/, "");
      const method = init?.method ?? "GET";
      const body = init?.body ? (JSON.parse(String(init.body)) as never) : undefined;
      if (method !== "GET") log.push(`${method} ${path}`);
      if (path === fail.path || fail.paths?.includes(path))
        return Promise.resolve(answer({ error: { code: "internal", message: "no" } }, 500));
      const [, list, id = "", action] = path.split("/");
      const zone = docs.zones.zones.find((z) => z.id === id);
      if (path === "/state") return Promise.resolve(answer(docs));
      if (action && zone) {
        docs.zones.revision++;
        if (action === "deactivate") zone.active = false;
        else {
          const conflicts = docs.zones.zones.filter((z) => z.id !== id && z.active && lamp(z.id) === lamp(id));
          const over = !!(body as { take_over?: boolean } | undefined)?.take_over;
          if (over) for (const each of conflicts) each.active = false;
          else if (conflicts.length)
            return Promise.resolve(answer({ zone: id, active: false, conflicts: conflicts.map((z) => z.id) }));
          zone.active = true;
        }
        return Promise.resolve(answer({ zone: id, active: zone.active, conflicts: [] }));
      }
      if (method === "PUT") {
        if (list === "show")
          docs.show = { ...(body as unknown as Documents["show"]), revision: docs.show.revision + 1 };
        if (list === "zones") {
          docs.zones.zones = docs.zones.zones.map((z) => (z.id === id ? (body as unknown as typeof z) : z));
          docs.zones.revision++;
        }
        if (list === "sources") {
          docs.sources.sources = docs.sources.sources.map((s) => (s.id === id ? (body as unknown as typeof s) : s));
          docs.sources.revision++;
        }
      }
      return Promise.resolve(answer(docs[list as "show"]));
    },
  });
  const quiet = { start: () => undefined, stop: () => undefined, subscribe: () => () => undefined };
  const session: Session = createSession({ client, live: () => quiet as never });
  session.start();
  await new Promise<void>((resolve) => {
    const stop = session.app.subscribe((app) => {
      if (app.loaded) setTimeout(() => (stop(), resolve()));
    });
  });
  return { session, log };
}

const zoneOf = (docs: Documents, id: string) => docs.zones.zones.find((z) => z.id === id);
const enabled = (docs: Documents) => docs.sources.sources[0]?.inputs.screens.filter((s) => s.enabled).map((s) => s.id);

describe("takeBack", () => {
  it("puts back all the wizard changed, and nothing else", async () => {
    const docs = after();
    const { session } = await load(docs);
    expect(await takeBack(session, change(docs))).toEqual({ left: [], failed: [] });
    expect(docs.zones.zones.map((z) => [z.id, z.active])).toEqual([
      ["music", true],
      ["tv", false],
      ["den", true],
    ]);
    expect(zoneOf(docs, "tv")?.surfaces).toMatchObject([{ sources: ["desk", "local"] }]);
    expect(docs.show.active).toEqual({ tv: "calm", music: "calm" });
    expect(docs.show.scenes.map((s) => s.id)).toEqual(["calm"]);
    expect(docs.sources.sources[0]?.surfaces).toEqual(["s1"]);
    expect(enabled(docs)).toEqual(["two"]);
    session.stop();
  });

  it("keeps what was changed elsewhere since, and says so", async () => {
    const docs = after();
    const noted = change(docs);
    docs.show.active.tv = "movie";
    docs.show.scenes.push({ id: "movie", name: "Movie", layers_by_role: {} });
    (docs.show.scenes[1] as { name: string }).name = "Mine";
    (zoneOf(docs, "tv")?.surfaces[0] as { sources: string[] }).sources = ["desk"];
    docs.sources.sources[0]?.inputs.screens.push(screen("three", true));
    // Another zone has Music's lamp now
    docs.zones.zones.push({ id: "bar", name: "Bar", active: true, targets: [{ id: "lamp" }], surfaces: [] });
    const { session } = await load(docs);
    const { left, failed } = await takeBack(session, noted);
    expect(failed).toEqual([]);
    expect(left).toEqual([
      "another screen of this computer was switched on since, and stays on",
      "TV was given another scene since",
      "the scene Mine was changed since, so it is kept",
      "the order of the sources of TV was changed since",
      "Music stays off, as Bar has its lights now",
    ]);
    expect(docs.show.active.tv).toBe("movie");
    expect(docs.show.scenes.map((s) => s.id)).toEqual(["calm", "copy", "movie"]);
    expect(zoneOf(docs, "tv")?.surfaces).toMatchObject([{ sources: ["desk"] }]);
    // The wizard's goes off, and none on
    expect(enabled(docs)).toEqual(["three"]);
    expect([zoneOf(docs, "music")?.active, zoneOf(docs, "bar")?.active]).toEqual([false, true]);
    // What only the wizard had added goes all the same
    expect(docs.sources.sources[0]?.surfaces).toEqual(["s1"]);
    session.stop();
  });

  it("lets a zone wait for its lights again, unless it would take them", async () => {
    const waited = (docs: Documents): Change => {
      const noted = change(docs);
      return {
        ...noted,
        on: { before: noted.on?.before.map((z) => ({ ...z, active: true })) ?? [], lit: ["music"], waiting: ["tv"] },
      };
    };
    const docs = after();
    const { session } = await load(docs);
    expect(await takeBack(session, waited(docs))).toEqual({ left: [], failed: [] });
    expect([zoneOf(docs, "music")?.active, zoneOf(docs, "tv")?.active]).toEqual([true, true]);
    session.stop();

    const moved = after();
    const noted = waited(moved);
    const den = zoneOf(moved, "den");
    if (den) den.active = false;
    const second = await load(moved);
    expect((await takeBack(second.session, noted)).left).toEqual([
      "TV was waiting for lights another zone had, and is off now",
    ]);
    expect([zoneOf(moved, "tv")?.active, zoneOf(moved, "den")?.active]).toEqual([false, false]);
    second.session.stop();
  });

  it("switches the screen off whatever else fails, and can be run again", async () => {
    const docs = after();
    const noted = change(docs);
    const fail: { path?: string } = { path: "/show" };
    const { session } = await load(docs, fail);
    // An unsaved edit of the show is in the way of nothing but the show
    session.show.edit("tv", (doc) => void (doc.default_scene = "calm"));
    const first = await takeBack(session, noted);
    expect(first.failed).toEqual(["TV may still play the added scene"]);
    expect(undoneText(first)).toMatch(/^Not undone yet: TV may/);
    expect(enabled(docs)).toEqual(["two"]);
    expect(docs.sources.sources[0]?.surfaces).toEqual(["s1"]);
    expect(zoneOf(docs, "tv")?.active).toBe(false);
    delete fail.path;
    expect(await takeBack(session, noted)).toEqual({ left: [], failed: [] });
    expect(docs.show.active.tv).toBe("calm");
    session.stop();
  });

  it("says that the screen may still be on when its save fails", async () => {
    const docs = after();
    const { session } = await load(docs, { path: "/sources/local" });
    expect((await takeBack(session, change(docs))).failed[0]).toBe("the screen of this computer may still be on");
    session.stop();
  });
});

it("switches no screen on when the wizard's is off by now", async () => {
  const docs = after();
  const noted = change(docs);
  for (const each of docs.sources.sources[0]?.inputs.screens ?? []) each.enabled = false;
  const { session } = await load(docs);
  expect((await takeBack(session, noted)).left).toEqual([
    "the screen of this computer was switched off since, so none is on now",
  ]);
  expect(enabled(docs)).toEqual([]);
  session.stop();
});

it("ends a retry that is waiting, which then switches nothing on", async () => {
  const docs = after();
  const { session } = await load(docs);
  const own = session.sources.value?.sources[0];
  if (!own) throw new Error("no source");
  // Its live status never comes, so it would wait for 3 s
  const retry = captureAgain(session, own);
  await expect.poll(() => enabled(docs)).toEqual([]);
  await takeBack(session, change(docs));
  await retry;
  expect(enabled(docs)).toEqual([]);
  expect(docs.show.active.tv).toBe("calm");
  session.stop();
});

describe("save", () => {
  /** The documents before the wizard, with the surface TV's already: only the zone and the screen are to do. */
  const start = (): Documents => {
    const docs = after();
    for (const z of docs.zones.zones) z.active = z.id !== "tv";
    docs.sources.sources[0]?.inputs.screens.forEach((s) => (s.enabled = s.id === "two"));
    return docs;
  };
  const plan = (session: Session): Plan => ({
    source: session.sources.value?.sources[0] as Plan["source"],
    sourceName: "This computer",
    screen: { input: screen("one", false) as NonNullable<Plan["screen"]>["input"], name: "Desk" },
    screenName: (id) => id,
    takeOver: ["music"],
  });

  it("keeps a zone it turned on in its notes when the documents can't be read after it", async () => {
    const docs = start();
    const fail: { path?: string } = {};
    const { session } = await load(docs, fail);
    const setup = newSetup({ id: "tv", name: "TV" }, "local");
    fail.path = "/state";
    await expect(save(session, setup, plan(session), () => true)).rejects.toThrow("couldn't be read");
    expect(zoneOf(docs, "tv")?.active).toBe(true);
    expect(setup.change.on?.lit).toEqual(["music"]);
    expect(enabled(docs)).toEqual(["two"]);
    delete fail.path;
    await takeBack(session, setup.change);
    expect([zoneOf(docs, "music")?.active, zoneOf(docs, "tv")?.active]).toEqual([true, false]);
    session.stop();
  });

  it("leaves the screens off when it can't tell which one is on", async () => {
    const docs = start();
    const fail: { paths?: string[] } = { paths: ["/sources/local", "/sources"] };
    const { session } = await load(docs, fail);
    const setup = newSetup({ id: "tv", name: "TV" }, "local");
    await expect(save(session, setup, plan(session), () => true)).rejects.toThrow();
    expect(setup.change.screens).toEqual({ was: [], now: "one", lost: true });
    delete fail.paths;
    // Someone switches the old one off before the node answers this page again
    docs.sources.sources[0]?.inputs.screens.forEach((s) => (s.enabled = false));
    const { left, failed } = await takeBack(session, setup.change);
    expect(enabled(docs)).toEqual([]);
    expect([left, failed]).toEqual([
      ["the screens of this computer stay off, as it couldn't be told which was on"],
      [],
    ]);
    session.stop();
  });
});

it("notes the screens a save changes, and keeps the note only for its second try", () => {
  const noted = change(after());
  delete noted.screens;
  noteScreens(noted, ["two"], "one");
  expect(noted.screens).toEqual({ was: ["two"], now: "one" });
  noteScreens(noted, ["one"], "one");
  expect(noted.screens).toEqual({ was: ["two"], now: "one" });
  // Switched off by someone in between: that is what it goes back to
  noteScreens(noted, [], "one");
  expect(noted.screens).toEqual({ was: [], now: "one" });
  noteScreens(noted, ["three"], "three");
  expect(noted.screens).toBeUndefined();
});

it("doesn't light a zone again that was off before the take-over", () => {
  const before = [
    { id: "a", active: false, targets: "" },
    { id: "tv", active: false, targets: "" },
  ];
  const zones = before.map((z) => ({ ...z, active: z.id === "tv" }));
  expect(activation(before, { zones } as unknown as State["zones"], "tv", ["a"]).lit).toEqual([]);
});

it("tells the zones that gave up lights from those that waited for them", () => {
  const before = [
    { id: "a", active: true, targets: "" },
    { id: "b", active: true, targets: "" },
    { id: "c", active: false, targets: "" },
    { id: "tv", active: true, targets: "" },
  ];
  const zones = before.map((z) => ({ ...z, active: z.id === "tv" }));
  const made = activation(before, { zones } as unknown as State["zones"], "tv", ["a"]);
  expect([made.lit, made.waiting]).toEqual([["a"], ["b", "tv"]]);
});
