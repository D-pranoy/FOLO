// What the UI holds of one controller: the documents with their edit flow, the
// live data, the first load and the reloads (docs/specs/ui-parity-checklist.md §3).

import { derived, writable, type Readable } from "svelte/store";

import { ApiError, createClient, type Client } from "../api/client";
import {
  createLiveClient,
  liveUrl,
  type FrameHandler,
  type LiveClient,
  type LiveHandlers,
  type LiveState,
} from "../api/live";
import type {
  ConfigChanged,
  FlashWarning,
  Levels,
  LiveEvent,
  LiveStatus,
  ProvidersDocument,
  ShowDocument,
  SourcesDocument,
  State,
  Zone,
  ZonesDocument,
} from "../api/types";
import { DocumentStore, type DocumentHooks, type ReloadReason, type SaveState, type Stamped } from "./document";

export const RETRY_MS = 2000;

const NAMES = ["zones", "show", "providers", "sources"] as const;
export type DocumentName = (typeof NAMES)[number];

/** The page reloaded from the server, for the UI to say why. */
export interface Notice {
  reason: ReloadReason;
  documents: DocumentName[];
}

export interface AppSnapshot {
  loaded: boolean;
  /** Why the newest load failed; it is tried again every 2 s. */
  error: ApiError | null;
  info: State["info"] | null;
  effects: State["effects"];
  system: State["system"] | null;
  /** The photosensitivity warning, which a controller's light output waits for (ADR-0049). */
  flashWarning: FlashWarning | null;
}

export interface LiveSnapshot {
  state: LiveState;
  /** `null` while the stream is down. */
  status: LiveStatus | null;
  /** Surface id: its newest levels. */
  levels: Record<string, Levels>;
}

/** The part of the zones an edit names when it switches a zone's flash limiter. */
export const limiterOf = (zoneId: string): string => `flash_limiter ${zoneId}`;

export interface SessionOptions {
  client?: Client;
  live?: (handlers: LiveHandlers) => LiveClient;
  onNotice?: (notice: Notice) => void;
  onEvent?: (event: LiveEvent) => void;
  onConfigChanged?: (change: ConfigChanged) => void;
  /** A flash limiter wasn't switched off, because the zones had changed elsewhere. */
  onLimiterKept?: () => void;
}

export function createSession(options: SessionOptions = {}) {
  const client = options.client ?? createClient();
  const { key, origin } = client;
  let drags = 0;
  let stopped = true;
  /** Each start, so a request from before a stop changes nothing. */
  let generation = 0;
  let loadTimer: ReturnType<typeof setTimeout> | null = null;
  let checkTimer: ReturnType<typeof setTimeout> | null = null;
  let checking = false;
  let checkAgain = false;

  let appNow: AppSnapshot = {
    loaded: false,
    error: null,
    info: null,
    effects: [],
    system: null,
    flashWarning: null,
  };
  /** The parts of the state that aren't documents. */
  const rest = (state: State): Partial<AppSnapshot> => ({
    error: null,
    info: state.info,
    effects: state.effects,
    system: state.system,
    flashWarning: state.flash_warning,
  });
  const app = writable(appNow);
  const setApp = (change: Partial<AppSnapshot>): void => app.set((appNow = { ...appNow, ...change }));

  let liveNow: LiveSnapshot = { state: "stopped", status: null, levels: {} };
  const liveStore = writable(liveNow);
  const setLive = (change: Partial<LiveSnapshot>): void => liveStore.set((liveNow = { ...liveNow, ...change }));

  const documentStore = <D extends Stamped>(hooks: Pick<DocumentHooks<D>, "write" | "read">): DocumentStore<D> =>
    new DocumentStore<D>({
      ...hooks,
      dragging: () => drags > 0,
      idle: () => checkStale(),
    });

  // The list documents save item by item, then read the whole document back
  // for its new revision
  /** What this page's own writes made of the revision it has. */
  let moved = { server_id: "", from: 0, to: 0 };
  const zones = documentStore<ZonesDocument>({
    async write(doc, changed) {
      const own = moved.server_id === doc.server_id && moved.from === doc.revision;
      let revision = own ? moved.to : doc.revision;
      let kept = false;
      const put = async (body: Zone, ifMatch?: number): Promise<void> => {
        await client.put("/zones/{id}", {
          path: { id: body.id },
          body,
          ...(ifMatch === undefined ? {} : { ifMatch }),
        });
        revision++;
      };
      for (const item of doc.zones) {
        const switched = changed.has(limiterOf(item.id));
        if (!switched && !changed.has(item.id)) continue;
        // Left out, the node keeps its own: a copy from before someone
        // turned it on can't turn it off (ADR-0049 D21, D22)
        const rest = { ...item, flash_limiter: undefined } as unknown as Zone;
        if (!switched) await put(rest);
        else if (item.flash_limiter.enabled) await put(item);
        else {
          try {
            await put(item, revision);
          } catch (cause) {
            if (!(cause instanceof ApiError && cause.code === "revision_mismatch")) throw cause;
            kept = true;
            await put(rest);
          }
        }
      }
      const answer = await client.get("/zones");
      // Another revision than these writes give means that someone else wrote
      if (answer.revision === revision) moved = { server_id: doc.server_id, from: doc.revision, to: revision };
      if (kept) options.onLimiterKept?.();
      return answer;
    },
    read: () => client.get("/zones"),
  });
  const show = documentStore<ShowDocument>({
    // No If-Match: the last writer wins, as in the studio
    write: (doc) => client.put("/show", { body: doc }),
    read: () => client.get("/show"),
  });
  const providers = documentStore<ProvidersDocument>({
    async write(doc, changed) {
      for (const item of doc.providers.filter((p) => changed.has(p.id))) {
        await client.put("/providers/{id}", { path: { id: item.id }, body: item });
      }
      return client.get("/providers");
    },
    read: () => client.get("/providers"),
  });
  const sources = documentStore<SourcesDocument>({
    async write(doc, changed) {
      for (const item of doc.sources.filter((s) => changed.has(s.id))) {
        await client.put("/sources/{id}", { path: { id: item.id }, body: item });
      }
      return client.get("/sources");
    },
    read: () => client.get("/sources"),
  });
  const documents = { zones, show, providers, sources };
  // The four share everything used here but their document's type
  const all = NAMES.map((name) => documents[name] as unknown as DocumentStore<Stamped>);

  const handlers: LiveHandlers = {
    state(state) {
      setLive(state === "online" ? { state } : { state, status: null, levels: {} });
      // A restart or a change while the stream was down sends no message
      if (state === "online") void check();
    },
    status: (status) => setLive({ status }),
    levels: (levels) => setLive({ levels: { ...liveNow.levels, [levels.surface]: levels } }),
    configChanged(change) {
      options.onConfigChanged?.(change);
      if (change.document === "system") void check();
      else if (change.document in documents) {
        documents[change.document as DocumentName].told(change.revision);
        checkStale();
      }
    },
    event: (event) => options.onEvent?.(event),
  };
  const live =
    options.live?.(handlers) ??
    createLiveClient({ handlers, ...(key ? { key } : {}), ...(origin ? { url: liveUrl(origin) } : {}) });
  // Every section reads it: source links, zones and providers. The node sends
  // nothing that wasn't asked for, and the client asks again on a reconnect
  live.subscribe("status");

  function checkStale(): void {
    if (all.some((d) => d.stale && d.free)) void check();
  }

  /** Fetches the state, and takes what moved where nothing local is in the way. */
  async function check(): Promise<void> {
    if (stopped || !appNow.loaded) return;
    if (checking) {
      checkAgain = true;
      return;
    }
    checking = true;
    if (checkTimer !== null) clearTimeout(checkTimer);
    checkTimer = null;
    const run = generation;
    try {
      const state = await client.get("/state");
      if (run !== generation) return;
      setApp(rest(state));
      const moved: DocumentName[] = [];
      let reason: ReloadReason = "changed";
      NAMES.forEach((name, i) => {
        const why = all[i]?.offer(state[name]);
        if (!why) return;
        moved.push(name);
        if (why === "restarted") reason = why;
      });
      if (moved.length) options.onNotice?.({ reason, documents: moved });
    } catch (cause) {
      if (run !== generation) return;
      setApp({ error: cause as ApiError });
      checkTimer = setTimeout(() => void check(), RETRY_MS);
    } finally {
      checking = false;
      if (checkAgain) {
        checkAgain = false;
        void check();
      }
    }
  }

  async function load(run: number): Promise<void> {
    try {
      const state = await client.get("/state");
      if (run !== generation) return;
      NAMES.forEach((name, i) => all[i]?.offer(state[name]));
      setApp({ loaded: true, ...rest(state) });
      live.start();
    } catch (cause) {
      if (run !== generation) return;
      setApp({ error: cause as ApiError });
      loadTimer = setTimeout(() => void load(run), RETRY_MS);
    }
  }

  const saveState: Readable<SaveState> = derived([zones, show, providers, sources], (snapshots) => {
    const states = snapshots.map((s) => s.save);
    if (states.includes("failed")) return "failed";
    return states.includes("unsaved") ? "unsaved" : "saved";
  });

  /**
   * A request that changes documents other than by editing them (add,
   * delete, activate, apply, reset). With every document's writes held back,
   * pending edits are saved first, except in the documents `drop` names,
   * whose edits it replaces; after the action every document is read back.
   */
  async function run<T>(action: (client: Client) => Promise<T>, drop: DocumentName[] = []): Promise<T> {
    const dropped = drop.map((name) => documents[name]);
    const kept = all.filter((_, i) => !drop.includes(NAMES[i] as DocumentName));
    // Before waiting, so that no queued save sends what is being replaced
    for (const document of dropped) document.drop();
    const releases: (() => void)[] = [];
    try {
      for (const document of all) releases.push(await document.lock());
      // An edit can reach a document while another one is being saved
      while (kept.some((d) => d.pending)) {
        for (const document of kept) {
          if (!(await document.save())) {
            throw new ApiError(0, "unsaved", "there are changes that couldn't be saved");
          }
        }
      }
      for (const document of dropped) document.drop();
      const sent = all.map((d) => d.editSequence);
      try {
        return await action(client);
      } finally {
        try {
          const state = await client.get("/state");
          NAMES.forEach((name, i) => all[i]?.respond(state[name], sent[i] ?? 0));
        } catch {
          // Dropped documents stay stale, so releasing them starts a check
          // that repeats until it reads them; the live channel tells of others
        }
      }
    } finally {
      for (const release of releases) release();
    }
  }

  return {
    client,
    zones,
    show,
    providers,
    sources,
    app: { subscribe: app.subscribe } as Readable<AppSnapshot>,
    live: { subscribe: liveStore.subscribe } as Readable<LiveSnapshot>,
    /** The worst of the four documents, for the "unsaved / save failed" sign. */
    saveState,

    start(): void {
      if (!stopped) return;
      stopped = false;
      void load(++generation);
    },

    stop(): void {
      stopped = true;
      generation++;
      if (loadTimer !== null) clearTimeout(loadTimer);
      if (checkTimer !== null) clearTimeout(checkTimer);
      loadTimer = checkTimer = null;
      live.stop();
      for (const document of all) document.stop();
    },

    subscribe: (topic: string, frames?: FrameHandler): (() => void) => live.subscribe(topic, frames),

    /** Marks a drag in progress until the returned function is called. */
    drag(): () => void {
      drags++;
      let over = false;
      return () => {
        if (over) return;
        over = true;
        if (--drags) return;
        for (const document of all) document.released();
        checkStale();
      };
    },

    async retry(): Promise<void> {
      await Promise.all(all.filter((d) => d.saveState === "failed").map((d) => d.retry()));
    },

    run,

    /**
     * Answers the photosensitivity warning on the node, which then drives its
     * lights. With `limiter` the node limits every zone, now and later: this
     * page's edits are saved before and the zones read back after, so that none
     * of them can take the limiter away again.
     */
    async answerWarning(limiter: boolean): Promise<void> {
      const flashWarning = await run((c) => c.post("/system/flash-warning", { body: { limiter } }));
      setApp({ flashWarning });
    },
  };
}

export type Session = ReturnType<typeof createSession>;
