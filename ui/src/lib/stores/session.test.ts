import { get } from "svelte/store";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createClient } from "../api/client";
import type { LiveClient, LiveHandlers } from "../api/live";
import type { State } from "../api/types";
import { createSession, limiterOf, RETRY_MS, type Notice } from "./session";
import { SAVE_DEBOUNCE_MS } from "./document";

/** A node's documents over a fake fetch: clamps `master`, counts revisions. */
function fakeNode() {
  const state = {
    info: { id: "n" },
    zones: {
      schema_version: 2,
      revision: 1,
      server_id: "a",
      zones: [{ id: "z", name: "Desk", flash_limiter: { enabled: true } }],
    },
    show: { schema_version: 2, revision: 1, server_id: "a", active: {}, default_scene: "", scenes: [] },
    providers: { schema_version: 2, revision: 1, server_id: "a", providers: [] },
    sources: { schema_version: 2, revision: 1, server_id: "a", sources: [] },
    effects: [],
    system: {},
    flash_warning: { answered: false, held: true, limiter: false, answered_at: 0 },
  } as unknown as State;
  const log: string[] = [];
  /** Refuses reading the whole state, and nothing else. */
  const broken = { state: false };
  /** Requests whose answers wait to be let through. */
  const waiting: (() => void)[] = [];
  const node = {
    state,
    log,
    broken,
    waiting,
    hold: false,
    fail: false,
    release: async () => {
      waiting.shift()?.();
      await settle();
    },
    fetch: async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const path = String(input).replace(/^.*\/api\/v1/, "");
      const method = init?.method ?? "GET";
      log.push(`${method} ${path}`);
      if (node.hold && method !== "GET") await new Promise<void>((resolve) => waiting.push(resolve));
      if (node.fail || (broken.state && path === "/state"))
        return json({ error: { code: "internal", message: "no" } }, 500);
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      let answer: unknown;
      if (path === "/state") answer = state;
      else if (path === "/show") {
        if (method === "PUT") {
          state.show = { ...body, revision: state.show.revision + 1, server_id: state.show.server_id };
          // The node clamps what it stores
          if (state.show.default_scene === "junk") state.show.default_scene = "";
        }
        answer = state.show;
      } else if (path === "/zones") answer = state.zones;
      else if (path === "/zones/z" && method === "PUT") {
        // As the node does it (ADR-0049 D21, D22)
        const stored = state.zones.zones[0]?.flash_limiter ?? { enabled: false };
        const ifMatch = new Headers(init?.headers).get("If-Match");
        const off = stored.enabled && body.flash_limiter?.enabled === false;
        if (ifMatch === null ? off : Number(ifMatch) !== state.zones.revision)
          return json({ error: { code: "revision_mismatch", message: "no", details: {} } }, 412);
        const zone = { ...body, flash_limiter: body.flash_limiter ?? stored };
        state.zones = { ...state.zones, revision: state.zones.revision + 1, zones: [zone] };
        answer = zone;
      } else if (path === "/system/flash-warning") {
        state.flash_warning = { answered: true, held: false, limiter: body.limiter, answered_at: 1 };
        answer = state.flash_warning;
      } else if (path === "/show/reset") {
        state.show = { ...state.show, default_scene: "reset", revision: state.show.revision + 1 };
        answer = {};
      }
      return json(structuredClone(answer));
    },
  };
  return node;
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

const settle = async (): Promise<void> => {
  await vi.advanceTimersByTimeAsync(0);
};
const debounce = async (): Promise<void> => {
  await vi.advanceTimersByTimeAsync(SAVE_DEBOUNCE_MS);
};

async function setup() {
  const node = fakeNode();
  const notices: Notice[] = [];
  let handlers: LiveHandlers = {};
  const live: LiveClient = { start: vi.fn(), stop: vi.fn(), subscribe: vi.fn(() => () => undefined) };
  const limiterKept = vi.fn();
  const session = createSession({
    onLimiterKept: limiterKept,
    client: createClient({ fetch: node.fetch }),
    live: (given) => {
      handlers = given;
      return live;
    },
    onNotice: (notice) => notices.push(notice),
  });
  session.start();
  await settle();
  node.log.length = 0;
  const name = (text: string): void =>
    session.show.edit("show", (show) => {
      show.default_scene = text;
    });
  const scene = (): string | undefined => session.show.value?.default_scene;
  return { node, session, notices, live, handlers, name, scene, limiterKept };
}

/** Another client writes the show. */
function elsewhere(node: ReturnType<typeof fakeNode>, text: string): number {
  node.state.show = { ...node.state.show, default_scene: text, revision: node.state.show.revision + 1 };
  return node.state.show.revision;
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("loading", () => {
  it("retries every 2 s until the node answers, then opens the live channel", async () => {
    const node = fakeNode();
    node.fail = true;
    const live: LiveClient = { start: vi.fn(), stop: vi.fn(), subscribe: vi.fn() };
    const session = createSession({ client: createClient({ fetch: node.fetch }), live: () => live });
    session.start();
    await settle();
    expect(get(session.app)).toMatchObject({ loaded: false, error: { code: "internal" } });
    expect(live.start).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(RETRY_MS - 1);
    expect(node.log).toHaveLength(1);
    node.fail = false;
    await vi.advanceTimersByTimeAsync(1);
    expect(node.log).toHaveLength(2);
    expect(get(session.app)).toMatchObject({ loaded: true, error: null });
    expect(get(session.show).doc?.revision).toBe(1);
    expect(live.start).toHaveBeenCalledOnce();
    session.stop();
    expect(live.stop).toHaveBeenCalledOnce();
  });
});

describe("edits", () => {
  it("apply at once and save once, 60 ms after the last", async () => {
    const t = await setup();
    t.name("o");
    await vi.advanceTimersByTimeAsync(SAVE_DEBOUNCE_MS - 1);
    t.name("one");
    expect(t.scene()).toBe("one");
    expect(get(t.session.saveState)).toBe("unsaved");
    await vi.advanceTimersByTimeAsync(SAVE_DEBOUNCE_MS - 1);
    expect(t.node.log).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(t.node.log).toEqual(["PUT /show"]);
    expect(get(t.session.saveState)).toBe("saved");
    expect(get(t.session.show).doc?.revision).toBe(2);
  });

  it("replace the document with the server's cleaned up values", async () => {
    const t = await setup();
    t.name("junk");
    await debounce();
    expect(t.scene()).toBe("");
  });

  it("make a new document rather than change the old one", async () => {
    const t = await setup();
    const before = get(t.session.show).doc;
    t.name("one");
    expect(get(t.session.show).doc).not.toBe(before);
    expect(before?.default_scene).toBe("");
  });

  it("ignore a response older than a newer edit, and write one at a time", async () => {
    const t = await setup();
    t.node.hold = true;
    t.name("junk");
    await debounce();
    t.name("two");
    await debounce();
    // The second save waits for the first
    expect(t.node.log).toEqual(["PUT /show"]);
    await t.node.release();
    expect(t.scene()).toBe("two");
    expect(t.node.log).toEqual(["PUT /show", "PUT /show"]);
    await t.node.release();
    expect(t.node.state.show.default_scene).toBe("two");
    expect(get(t.session.show).doc?.revision).toBe(3);
  });

  it("keep a response back while a drag goes on", async () => {
    const t = await setup();
    const release = t.session.drag();
    t.name("junk");
    await debounce();
    expect(t.scene()).toBe("junk");
    t.node.log.length = 0;
    t.handlers.configChanged?.({ document: "show", revision: 2 });
    release();
    release();
    await settle();
    expect(t.scene()).toBe("");
    // Its own write is no reason to reload
    expect(t.node.log).toEqual([]);
    expect(t.notices).toEqual([]);
  });

  it("save a list document item by item, then read its revision", async () => {
    const t = await setup();
    t.session.zones.edit("z", (zones) => {
      (zones.zones[0] as { name: string }).name = "Room";
    });
    await debounce();
    expect(t.node.log).toEqual(["PUT /zones/z", "GET /zones"]);
    expect(get(t.session.zones).doc).toMatchObject({ revision: 2, zones: [{ name: "Room" }] });
  });

  it("stay, marked failed, until a retry gets through", async () => {
    const t = await setup();
    t.node.fail = true;
    t.name("one");
    await debounce();
    expect(get(t.session.show)).toMatchObject({ save: "failed", error: { code: "internal" } });
    expect(get(t.session.saveState)).toBe("failed");
    expect(t.scene()).toBe("one");
    // Another client's change doesn't take unsaved edits away
    t.handlers.configChanged?.({ document: "show", revision: 9 });
    await settle();
    expect(t.node.log).toEqual(["PUT /show"]);
    t.node.fail = false;
    await t.session.retry();
    expect(t.node.state.show.default_scene).toBe("one");
    expect(get(t.session.saveState)).toBe("saved");
  });

  it("stay when a discard can't read the document", async () => {
    const t = await setup();
    t.node.fail = true;
    t.name("one");
    await debounce();
    await expect(t.session.show.discard()).rejects.toMatchObject({ code: "internal" });
    expect(t.scene()).toBe("one");
    expect(get(t.session.saveState)).toBe("failed");
  });

  it("can be discarded after a failure", async () => {
    const t = await setup();
    t.node.fail = true;
    t.name("one");
    await debounce();
    t.node.fail = false;
    await t.session.show.discard();
    expect(t.scene()).toBe("");
    expect(get(t.session.saveState)).toBe("saved");
  });
});

describe("the server's revision and id", () => {
  it("reload when the revision moves and nothing is pending, and say why", async () => {
    const t = await setup();
    const revision = elsewhere(t.node, "theirs");
    t.handlers.configChanged?.({ document: "show", revision });
    await settle();
    expect(t.scene()).toBe("theirs");
    expect(t.notices).toEqual([{ reason: "changed", documents: ["show"] }]);
  });

  it("say nothing about a revision already held", async () => {
    const t = await setup();
    t.handlers.configChanged?.({ document: "show", revision: 1 });
    await settle();
    expect(t.node.log).toEqual([]);
  });

  it("reload a restarted node's documents when the stream is back", async () => {
    const t = await setup();
    for (const name of ["zones", "show", "providers", "sources"] as const) {
      Object.assign(t.node.state[name], { server_id: "b", revision: 0 });
    }
    t.handlers.state?.("online");
    await settle();
    expect(t.notices).toEqual([{ reason: "restarted", documents: ["zones", "show", "providers", "sources"] }]);
    expect(get(t.session.show).doc).toMatchObject({ server_id: "b", revision: 0 });
    t.node.log.length = 0;
    t.handlers.state?.("online");
    await settle();
    expect(t.node.log).toEqual(["GET /state"]);
    expect(t.notices).toHaveLength(1);
  });

  it("wait for a pending edit before reloading another client's change", async () => {
    const t = await setup();
    t.name("mine");
    const revision = elsewhere(t.node, "theirs");
    t.handlers.configChanged?.({ document: "show", revision });
    await settle();
    expect(t.node.log).toEqual([]);
    await debounce();
    // The last writer wins, and its answer is current
    expect(t.node.log).toEqual(["PUT /show"]);
    expect(t.scene()).toBe("mine");
    expect(t.notices).toEqual([]);
  });

  it("don't replace an edit made while the reload was on its way", async () => {
    const t = await setup();
    const revision = elsewhere(t.node, "theirs");
    t.handlers.configChanged?.({ document: "show", revision });
    t.name("mine");
    await settle();
    expect(t.scene()).toBe("mine");
    expect(t.notices).toEqual([]);
  });

  it("reload after a drag that held it off", async () => {
    const t = await setup();
    const release = t.session.drag();
    const revision = elsewhere(t.node, "theirs");
    t.handlers.configChanged?.({ document: "show", revision });
    await settle();
    expect(t.node.log).toEqual([]);
    release();
    await settle();
    expect(t.scene()).toBe("theirs");
  });
});

describe("a held response", () => {
  const restart = (node: ReturnType<typeof fakeNode>): void => {
    for (const name of ["zones", "show", "providers", "sources"] as const) {
      Object.assign(node.state[name], { server_id: "b", revision: 0 });
    }
    node.state.show.default_scene = "theirs";
  };

  it("from before a restart is discarded, and the new server's document read", async () => {
    const t = await setup();
    const release = t.session.drag();
    t.name("mine");
    await debounce();
    restart(t.node);
    let reads = 0;
    t.session.app.subscribe(() => reads++);
    t.handlers.state?.("online");
    // The restart must be known before the drag ends
    await vi.waitFor(() => expect(reads).toBe(2));
    release();
    // The old server's answer (revision 2) is not applied, even before the reload
    expect(t.session.show.value?.revision).toBe(1);
    await settle();
    expect(t.session.show.value?.server_id).toBe("b");
    expect(t.scene()).toBe("theirs");
  });

  it("from before a restart is discarded when it arrives after the restart is known", async () => {
    const t = await setup();
    const before = structuredClone(t.node.state.show);
    restart(t.node);
    t.handlers.state?.("online");
    await settle();
    t.session.show.respond(before, t.session.show.editSequence);
    expect(t.session.show.value?.server_id).toBe("b");
  });
});

describe("the live channel of a session", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("goes to the client's node, with its key", async () => {
    const opened: string[] = [];
    const sent: string[] = [];
    let socket: { onopen?: () => void } = {};
    vi.stubGlobal(
      "WebSocket",
      class {
        readyState = 1;
        constructor(url: string) {
          opened.push(url);
          socket = this as { onopen?: () => void };
        }
        send(text: string): void {
          sent.push(text);
        }
        close(): void {}
      },
    );
    vi.stubGlobal("document", { hidden: false, addEventListener: vi.fn(), removeEventListener: vi.fn() });
    const client = createClient({ origin: "https://node.test:8777", key: "folo_c_test", fetch: fakeNode().fetch });
    const session = createSession({ client });
    session.start();
    await settle();
    socket.onopen?.();
    expect(opened).toEqual(["wss://node.test:8777/api/v1/live"]);
    expect(sent[0]).toBe('{"auth":{"key":"folo_c_test"}}');
    session.stop();
  });
});

describe("live data", () => {
  it("is kept while online and dropped when the stream goes", async () => {
    const t = await setup();
    t.handlers.state?.("online");
    t.handlers.status?.({ sources: {}, zones: {}, providers: {} });
    t.handlers.levels?.({ source: "local", surface: "main", layers: {} });
    expect(get(t.session.live)).toMatchObject({ state: "online", levels: { main: { source: "local" } } });
    expect(get(t.session.live).status).not.toBeNull();
    t.handlers.state?.("offline");
    expect(get(t.session.live)).toEqual({ state: "offline", status: null, levels: {} });
  });
});

describe("actions", () => {
  it("save pending edits first, then read everything back", async () => {
    const t = await setup();
    t.name("mine");
    await t.session.run((client) => client.post("/show/reset", { body: { zones: [] } }));
    expect(t.node.log).toEqual(["PUT /show", "POST /show/reset", "GET /state"]);
    expect(t.scene()).toBe("reset");
    expect(t.notices).toEqual([]);
  });

  it("drop the pending edits they replace", async () => {
    const t = await setup();
    t.name("mine");
    await t.session.run((client) => client.post("/show/reset", { body: { zones: [] } }), ["show"]);
    await debounce();
    expect(t.node.log).toEqual(["POST /show/reset", "GET /state"]);
    expect(t.scene()).toBe("reset");
  });

  it("don't bring back dropped edits when their save fails", async () => {
    const t = await setup();
    t.node.hold = true;
    t.name("mine");
    await debounce();
    const action = t.session.run(async () => undefined, ["show"]);
    t.node.hold = false;
    t.node.fail = true;
    await t.node.release();
    await action;
    // Not failed: nothing to send again, only the document to read
    expect(get(t.session.saveState)).toBe("unsaved");
    t.node.fail = false;
    await vi.advanceTimersByTimeAsync(RETRY_MS);
    expect(get(t.session.saveState)).toBe("saved");
    expect(t.scene()).toBe(t.node.state.show.default_scene);
  });

  it("save an edit made while another document was being saved", async () => {
    const t = await setup();
    const rename = (name: string): void =>
      t.session.zones.edit("z", (zones) => {
        (zones.zones[0] as { name: string }).name = name;
      });
    t.node.hold = true;
    t.name("mine");
    const action = t.session.run((client) => client.post("/show/reset", { body: { zones: [] } }));
    await settle();
    expect(t.node.log).toEqual(["PUT /show"]);
    // The zones have nothing pending at this point of the action
    rename("Room");
    t.node.hold = false;
    await t.node.release();
    await action;
    await debounce();
    expect(t.node.log.indexOf("PUT /zones/z")).toBeGreaterThan(-1);
    expect(t.node.log.indexOf("PUT /zones/z")).toBeLessThan(t.node.log.indexOf("POST /show/reset"));
    expect(t.session.zones.value?.zones[0]?.name).toBe("Room");
    expect(get(t.session.saveState)).toBe("saved");
  });

  it("reload what they dropped until a read succeeds, when they and the read-back fail", async () => {
    const t = await setup();
    t.name("mine");
    t.node.broken.state = true;
    const action = t.session.run(async () => {
      throw new Error("refused");
    }, ["show"]);
    await expect(action).rejects.toThrow("refused");
    await settle();
    expect(t.scene()).toBe("mine");
    expect(get(t.session.saveState)).toBe("unsaved");
    await vi.advanceTimersByTimeAsync(RETRY_MS);
    expect(get(t.session.saveState)).toBe("unsaved");
    t.node.broken.state = false;
    await vi.advanceTimersByTimeAsync(RETRY_MS);
    expect(t.scene()).toBe("");
    expect(get(t.session.saveState)).toBe("saved");
    expect(t.notices).toEqual([]);
  });

  it("aren't run over edits that can't be saved", async () => {
    const t = await setup();
    t.node.fail = true;
    t.name("mine");
    const action = vi.fn(async () => undefined);
    await expect(t.session.run(action)).rejects.toMatchObject({ code: "unsaved" });
    expect(action).not.toHaveBeenCalled();
  });
});

describe("the live topics", () => {
  it("asks for the status, without which the node sends none", async () => {
    const { live, session } = await setup();
    expect(live.subscribe).toHaveBeenCalledWith("status");
    session.stop();
  });
});

describe("the photosensitivity warning", () => {
  it("is answered after this page's edits are saved, and the zones are read back", async () => {
    const { node, session } = await setup();
    expect(get(session.app).flashWarning?.held).toBe(true);
    session.zones.edit("z", (doc) => {
      if (doc.zones[0]) doc.zones[0].name = "Shelf";
    });
    await session.answerWarning(true);
    expect(node.log).toEqual(["PUT /zones/z", "GET /zones", "POST /system/flash-warning", "GET /state"]);
    expect(get(session.app).flashWarning).toEqual({ answered: true, held: false, limiter: true, answered_at: 1 });
  });

  it("follows an answer given elsewhere", async () => {
    const { node, session, handlers } = await setup();
    node.state.flash_warning = { answered: true, held: false, limiter: false, answered_at: 2 };
    handlers.configChanged?.({ document: "system", revision: 1 });
    await settle();
    expect(get(session.app).flashWarning?.answered).toBe(true);
  });
});

describe("a zone's flash limiter", () => {
  const rename = ({ session }: Awaited<ReturnType<typeof setup>>, name: string): void =>
    session.zones.edit("z", (doc) => {
      if (doc.zones[0]) doc.zones[0].name = name;
    });
  const limit = ({ session }: Awaited<ReturnType<typeof setup>>, enabled: boolean): void =>
    session.zones.edit(limiterOf("z"), (doc) => {
      if (doc.zones[0]) doc.zones[0].flash_limiter.enabled = enabled;
    });
  const stored = ({ node }: Awaited<ReturnType<typeof setup>>) => node.state.zones.zones[0];

  it("isn't sent with other edits, so an old page can't turn it off", async () => {
    const page = await setup();
    limit(page, false);
    await page.session.zones.flush();
    // Turned on elsewhere; this page hasn't heard of it
    const zone = stored(page);
    if (zone)
      page.node.state.zones = {
        ...page.node.state.zones,
        revision: 9,
        zones: [{ ...zone, flash_limiter: { enabled: true } }],
      };
    rename(page, "Shelf");
    expect(await page.session.zones.flush()).toBe(true);
    expect(stored(page)).toMatchObject({ name: "Shelf", flash_limiter: { enabled: true } });
    expect(page.session.zones.value?.zones[0]?.flash_limiter.enabled).toBe(true);
  });

  it("is switched off by the person, also after this page's own edits", async () => {
    const page = await setup();
    rename(page, "Shelf");
    await page.session.zones.flush();
    limit(page, false);
    expect(await page.session.zones.flush()).toBe(true);
    expect(stored(page)?.flash_limiter.enabled).toBe(false);
    limit(page, true);
    await page.session.zones.flush();
    expect(stored(page)?.flash_limiter.enabled).toBe(true);
    expect(page.limiterKept).not.toHaveBeenCalled();
  });

  it("stays on when the zones changed elsewhere, and the other edits are kept", async () => {
    const page = await setup();
    page.node.state.zones = { ...page.node.state.zones, revision: 9 };
    rename(page, "Shelf");
    limit(page, false);
    expect(await page.session.zones.flush()).toBe(true);
    expect(stored(page)).toMatchObject({ name: "Shelf", flash_limiter: { enabled: true } });
    expect(page.session.zones.value?.zones[0]?.flash_limiter.enabled).toBe(true);
    expect(page.limiterKept).toHaveBeenCalledTimes(1);
  });
});
