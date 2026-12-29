// What the UI holds of one controller: the documents with their edit flow, the
// live data, the first load and the reloads (docs/specs/ui-parity-checklist.md §3).

import { derived, writable, type Readable } from "svelte/store";

import { ApiError, createClient, NEEDS_ADMIN, type Client } from "../api/client";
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
  /** Why the newest load failed; it is tried again every 2 s, unless signed out. */
  error: ApiError | null;
  /** The node wants a key: nothing is asked until `signedIn()`. */
  signedOut: boolean;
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

/** An edit that was refused for the key's scope and taken back, for the UI to say so. */
export interface Refusal {
  document: DocumentName;
  id: string;
  name: string;
  /** The parts of the item that differed from the node's, when that could be read. */
  fields: string[];
}

/** What the pages of one browser tell each other: they share the session's cookie. */
export type TabMessage =
  /** Somebody is signing out: whatever a 401 finds unsaved from now on is theirs. */
  | "leaving"
  /** The sign-out got no answer, or an error: the session may go on. */
  | "stuck"
  /** The session has ended. */
  | "left"
  /** Somebody signed in. */
  | "entered";

/** A `BroadcastChannel`, as far as it is used here. */
export interface Tabs {
  postMessage(message: TabMessage): void;
  onmessage: ((event: MessageEvent) => void) | null;
}

/** The part of the zones an edit names when it switches a zone's flash limiter. */
export const limiterOf = (zoneId: string): string => `flash_limiter ${zoneId}`;

export interface SessionOptions {
  client?: Client;
  live?: (handlers: LiveHandlers) => LiveClient;
  tabs?: Tabs;
  onNotice?: (notice: Notice) => void;
  onEvent?: (event: LiveEvent) => void;
  onConfigChanged?: (change: ConfigChanged) => void;
  /** A flash limiter wasn't switched off, because the zones had changed elsewhere. */
  onLimiterKept?: () => void;
}

/** One request of a save. */
interface Part<T> {
  /** What the edit named, and what is refused with it. */
  key: string;
  item: T;
  /** Another key: this isn't sent when that one was refused. */
  needs?: string;
  send(): Promise<unknown>;
}

/** Items that are saved whole, under their id. */
const whole = <T extends { id: string }>(items: readonly T[], send: (item: T) => Promise<unknown>): Part<T>[] =>
  items.map((item) => ({ key: item.id, item, send: () => send(item) }));

/** The parts of an item that aren't as the node has them. */
function differing(item: object, stored: object | undefined): string[] {
  if (!stored) return [];
  const now = stored as Record<string, unknown>;
  return Object.entries(item)
    .filter(([key, value]) => JSON.stringify(value) !== JSON.stringify(now[key]))
    .map(([key]) => key);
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
  /**
   * Somebody asked to sign out, in this page or another, so nothing unsaved
   * outlives the session. `unsure`: that failed, and the next save shows that
   * they stayed.
   */
  let leaving: "here" | "elsewhere" | "unsure" | null = null;
  /** Each person, so a save under way stops at the next one. */
  let person = 0;

  let appNow: AppSnapshot = {
    loaded: false,
    error: null,
    signedOut: false,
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
      saved() {
        if (leaving === "unsure") leaving = null;
      },
      idle: () => checkStale(),
    });

  const refusals = writable<readonly Refusal[]>([]);

  function tell(news: readonly Refusal[]): void {
    if (!news.length) return;
    refusals.update((told) => {
      const about = (a: Refusal, b: Refusal): boolean => a.document === b.document && a.id === b.id;
      const joined = news.map((n) => ({
        ...n,
        fields: [...new Set([...(told.find((t) => about(t, n))?.fields ?? []), ...n.fields])],
      }));
      return [...told.filter((t) => !news.some((n) => about(t, n))), ...joined];
    });
  }

  /**
   * Sends one item after another, but none under the next person's key, and
   * reads the document back. An item refused for the key's scope is told of
   * and never sent again; the others go on.
   */
  async function save<T extends { id: string; name?: string }, D>(
    document: DocumentName,
    parts: readonly Part<T>[],
    barred: ReadonlySet<string>,
    refuse: (key: string) => void,
    read: () => Promise<D>,
    listed: (doc: D) => readonly T[],
  ): Promise<D> {
    const whose = person;
    const lost: T[] = [];
    const denied = new Set<string>(barred);
    let answer: D | undefined;
    try {
      for (const { key: name, item, needs, send } of parts) {
        if (whose !== person) throw new ApiError(0, "signed_out", "signed out before everything was saved");
        try {
          if (denied.has(name) || (needs !== undefined && denied.has(needs)))
            throw new ApiError(403, "insufficient_scope", NEEDS_ADMIN);
          await send();
        } catch (cause) {
          if (!(cause instanceof ApiError && cause.code === "insufficient_scope")) throw cause;
          if (!lost.includes(item)) lost.push(item);
          denied.add(name);
          refuse(name);
        }
      }
      return (answer = await read());
    } finally {
      const now = answer ? listed(answer) : [];
      if (whose === person) {
        tell(
          lost.map((item) => ({
            document,
            id: item.id,
            name: item.name || item.id,
            fields: differing(
              item,
              now.find(({ id }) => id === item.id),
            ),
          })),
        );
      }
    }
  }

  // The list documents save item by item, then read the whole document back
  // for its new revision
  /** What this page's own writes made of the revision it has. */
  let moved = { server_id: "", from: 0, to: 0 };
  const zones = documentStore<ZonesDocument>({
    write(doc, changed, barred, refuse) {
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
      const parts = doc.zones.flatMap((item): Part<Zone>[] => [
        {
          key: item.id,
          item,
          // Without the limiter the node keeps its own: a copy from before
          // someone turned it on can't turn it off (ADR-0049 D21, D22)
          send: () => put({ ...item, flash_limiter: undefined } as unknown as Zone),
        },
        {
          key: limiterOf(item.id),
          item,
          // It sends the whole zone, so never with an edit of it that was refused
          needs: item.id,
          async send() {
            if (item.flash_limiter.enabled) return put(item);
            try {
              await put(item, revision);
            } catch (cause) {
              if (!(cause instanceof ApiError && cause.code === "revision_mismatch")) throw cause;
              kept = true;
            }
          },
        },
      ]);
      return save(
        "zones",
        // A zone counts when either of its keys changed
        parts.filter(({ key }) => changed.has(key)),
        barred,
        refuse,
        async () => {
          const answer = await client.get("/zones");
          // Another revision than these writes give means that someone else wrote
          if (answer.revision === revision)
            moved = {
              server_id: doc.server_id,
              from: doc.revision,
              to: revision,
            };
          if (kept) options.onLimiterKept?.();
          return answer;
        },
        (answer) => answer.zones,
      );
    },
    read: () => client.get("/zones"),
  });
  const show = documentStore<ShowDocument>({
    // No If-Match: the last writer wins, as in the studio
    write: (doc) => client.put("/show", { body: doc }),
    read: () => client.get("/show"),
  });
  const providers = documentStore<ProvidersDocument>({
    write: (doc, changed, barred, refuse) =>
      save(
        "providers",
        whole(
          doc.providers.filter((p) => changed.has(p.id)),
          (item) =>
            client.put("/providers/{id}", {
              path: { id: item.id },
              body: item,
            }),
        ),
        barred,
        refuse,
        () => client.get("/providers"),
        (answer) => answer.providers,
      ),
    read: () => client.get("/providers"),
  });
  const sources = documentStore<SourcesDocument>({
    write: (doc, changed, barred, refuse) =>
      save(
        "sources",
        whole(
          doc.sources.filter((s) => changed.has(s.id)),
          (item) => client.put("/sources/{id}", { path: { id: item.id }, body: item }),
        ),
        barred,
        refuse,
        () => client.get("/sources"),
        (answer) => answer.sources,
      ),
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
    createLiveClient({
      handlers,
      ...(key ? { key } : {}),
      ...(origin ? { url: liveUrl(origin) } : {}),
    });
  // Every section reads it: source links, zones and providers. The node sends
  // nothing that wasn't asked for, and the client asks again on a reconnect
  live.subscribe("status");

  /** The session ended, or there is none: stops asking, and keeps unsaved edits unless somebody signed out. */
  function signedOut(): void {
    if (leaving) {
      if (leaving === "here") tabs?.postMessage("left");
      return forget();
    }
    if (stopped || appNow.signedOut) return;
    if (loadTimer !== null) clearTimeout(loadTimer);
    if (checkTimer !== null) clearTimeout(checkTimer);
    loadTimer = checkTimer = null;
    live.stop();
    setApp({ signedOut: true });
  }
  client.onunauthorized = signedOut;

  /** After a sign-out: the next person starts from an empty page, with nothing of this one's. */
  function forget(): void {
    if (stopped) return;
    leaving = null;
    person++;
    refusals.set([]);
    // An answer still on its way is this person's
    generation++;
    if (loadTimer !== null) clearTimeout(loadTimer);
    if (checkTimer !== null) clearTimeout(checkTimer);
    loadTimer = checkTimer = null;
    checkAgain = false;
    live.stop();
    for (const document of all) document.reset();
    setApp({
      loaded: false,
      signedOut: true,
      error: null,
      info: null,
      effects: [],
      system: null,
      flashWarning: null,
    });
  }

  const tabs = options.tabs;
  if (tabs) {
    tabs.onmessage = ({ data }: MessageEvent) => {
      if (data === "leaving") leaving = "elsewhere";
      else if (data === "stuck" && leaving) leaving = "unsure";
      else if (data === "left") forget();
      // Edits of a session that ran out wait for the person at this page
      else if (data === "entered" && appNow.signedOut && !all.some((d) => d.pending)) void enter();
    };
  }

  /** Goes on where the 401 came, or loads. `false` when the node still wants a key. */
  async function enter(): Promise<boolean> {
    leaving = null;
    setApp({ signedOut: false, error: null });
    if (appNow.loaded) {
      live.start();
      await check();
      if (!appNow.signedOut) await retry();
    } else await load(generation);
    return !appNow.signedOut;
  }

  function checkStale(): void {
    if (all.some((d) => d.stale && d.free)) void check();
  }

  /** Fetches the state, and takes what moved where nothing local is in the way. */
  async function check(): Promise<void> {
    if (stopped || !appNow.loaded || appNow.signedOut) return;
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
      if (appNow.signedOut) return;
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
      if (appNow.signedOut) return;
      loadTimer = setTimeout(() => void load(run), RETRY_MS);
    }
  }

  const saveState: Readable<SaveState> = derived([zones, show, providers, sources], (snapshots) => {
    const states = snapshots.map((s) => s.save);
    if (states.includes("failed")) return "failed";
    return states.includes("unsaved") ? "unsaved" : "saved";
  });

  const retry = async (): Promise<void> => {
    await Promise.all(all.filter((d) => d.saveState === "failed").map((d) => d.retry()));
  };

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
    /** The edits that were refused for the key's scope, until they are dismissed. */
    refusals: { subscribe: refusals.subscribe } as Readable<readonly Refusal[]>,
    dismissRefusals: (): void => refusals.set([]),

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

    retry,

    /** Reads the state again, for a change the live channel doesn't tell of. */
    refresh: check,

    /** After a login. `false` when the node still wants a key. */
    async signedIn(): Promise<boolean> {
      const inside = await enter();
      if (inside) tabs?.postMessage("entered");
      return inside;
    },

    /**
     * Ends the browser's session. Edits that can't be saved first go with it,
     * also when the session had ended already (401) or no answer comes: from
     * the moment it is asked for, a 401 forgets this person. Once that has
     * happened the browser's session may be the next person's, so nothing more
     * is sent for this one.
     */
    async signOut(): Promise<void> {
      const mine = person;
      leaving = "here";
      tabs?.postMessage("leaving");
      await Promise.all(all.map((d) => d.flush()));
      if (mine !== person) return;
      try {
        await client.post("/auth/logout");
      } catch (cause) {
        if (!(cause instanceof ApiError && cause.status === 401)) {
          if (mine === person) {
            leaving = "unsure";
            tabs?.postMessage("stuck");
          }
          throw cause;
        }
      }
      if (mine !== person) return;
      tabs?.postMessage("left");
      forget();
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
