// One server document (zones, show, providers, sources) with optimistic edits,
// keeping the edit flow of docs/specs/ui-parity-checklist.md §3:
// - an edit changes the local document at once and is saved 60 ms later;
// - a server response replaces the local document only if no newer edit
//   happened and no drag is in progress;
// - a moved revision or server id is reloaded only when nothing is pending.
// Writes to one document go one after another, so an older one can't land last.

import { writable, type Readable } from "svelte/store";

import { ApiError } from "../api/client";

export const SAVE_DEBOUNCE_MS = 60;

/** `failed` keeps the edits: `retry()` sends them again, `discard()` drops them. */
export type SaveState = "saved" | "unsaved" | "failed";

/** Why the document was reloaded from the server. */
export type ReloadReason = "changed" | "restarted";

export interface Stamped {
  revision: number;
  server_id: string;
}

export interface DocumentSnapshot<D> {
  /** `null` until the first load. Replaced, never changed in place. */
  doc: D | null;
  save: SaveState;
  error: ApiError | null;
}

export interface DocumentHooks<D> {
  /**
   * Sends the changed parts of `doc`, and answers the server's document. A part
   * in `barred` isn't sent: it holds a refused edit. `refuse` tells of a part
   * that the server refuses for the key's scope, or that was barred.
   */
  write(doc: D, changed: ReadonlySet<string>, barred: ReadonlySet<string>, refuse: (key: string) => void): Promise<D>;
  read(): Promise<D>;
  dragging(): boolean;
  /** Something was saved. */
  saved?(): void;
  /** Called when the writes are done, so a waiting reload can happen. */
  idle(): void;
}

export class DocumentStore<D extends Stamped> implements Readable<DocumentSnapshot<D>> {
  private doc: D | null = null;
  private error: ApiError | null = null;
  private changed = new Set<string>();
  /**
   * Parts whose local state holds an edit that was refused for the key's scope,
   * until the server's document replaces it. They are never sent again: the
   * next key may belong to somebody else, who would save the edit unseen.
   */
  private readonly refused = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private writes = 0;
  private sequence = 0;
  private drops = 0;
  private chain: Promise<unknown> = Promise.resolve();
  /** A current response that arrived during a drag. */
  private held: D | null = null;
  /** Edits were dropped: the local document isn't the server's until it is read again. */
  private outdated = false;
  /** Server ids a newer one replaced: nothing from them is taken. */
  private readonly retired = new Set<string>();
  /** The newest the server is known to have. */
  private seen: Stamped = { revision: 0, server_id: "" };
  private readonly store = writable<DocumentSnapshot<D>>({ doc: null, save: "saved", error: null });

  constructor(private readonly hooks: DocumentHooks<D>) {}

  readonly subscribe = this.store.subscribe;

  get value(): D | null {
    return this.doc;
  }

  get editSequence(): number {
    return this.sequence;
  }

  get saveState(): SaveState {
    if (this.error) return "failed";
    return this.busy || this.outdated ? "unsaved" : "saved";
  }

  /** There are edits still to be sent. */
  get pending(): boolean {
    return this.changed.size > 0;
  }

  private get busy(): boolean {
    return this.timer !== null || this.writes > 0 || this.changed.size > 0;
  }

  get stale(): boolean {
    if (!this.doc) return false;
    if (this.outdated) return true;
    return this.seen.revision > this.doc.revision || this.seen.server_id !== this.doc.server_id;
  }

  /** Nothing pending, being saved or left unsaved, and no drag. */
  get free(): boolean {
    return !this.error && !this.busy && !this.hooks.dragging();
  }

  /** Changes the local document and schedules the save of the part `key` names. */
  edit(key: string, change: (doc: D) => void): void {
    if (!this.doc) throw new Error("the document isn't loaded yet");
    const next = structuredClone(this.doc);
    change(next);
    this.doc = next;
    this.changed.add(key);
    this.sequence++;
    this.held = null;
    this.cancelTimer();
    this.timer = setTimeout(() => void this.flush(), SAVE_DEBOUNCE_MS);
    this.emit();
  }

  /** Saves what is pending now; `false` when some of it couldn't be saved, or was refused. */
  async flush(): Promise<boolean> {
    this.cancelTimer();
    const release = await this.lock();
    try {
      return await this.save();
    } finally {
      release();
    }
  }

  /** `flush()` for a caller that holds the lock. */
  async save(): Promise<boolean> {
    this.cancelTimer();
    if (!this.doc || !this.changed.size) return !this.error;
    const keys = this.changed;
    this.changed = new Set();
    const sent = this.sequence;
    const drops = this.drops;
    let refused = false;
    const refuse = (key: string): void => {
      if (drops !== this.drops) return;
      refused = true;
      this.refused.add(key);
      keys.delete(key);
    };
    try {
      const answer = await this.hooks.write(this.doc, keys, new Set(this.refused), refuse);
      this.error = null;
      if (keys.size) this.hooks.saved?.();
      this.respond(answer, sent);
      return !refused;
    } catch (cause) {
      // Dropped on the way: its failure brings nothing back
      if (drops !== this.drops) return true;
      if (refused && !keys.size && !this.changed.size) {
        // Nothing is left to send, only the server's document to take again
        this.error = null;
        this.outdated = true;
        return false;
      }
      for (const key of keys) this.changed.add(key);
      this.error = cause instanceof ApiError ? cause : new ApiError(0, "client", String(cause));
      return false;
    }
  }

  retry(): Promise<boolean> {
    return this.flush();
  }

  /** Drops the unsaved edits and takes the server's document again; keeps them if it can't be read. */
  async discard(): Promise<void> {
    const release = await this.lock();
    try {
      const answer = await this.hooks.read();
      this.drop();
      this.respond(answer, this.sequence);
    } finally {
      release();
    }
  }

  /** Forgets pending edits, and any response still on its way. */
  drop(): void {
    this.cancelTimer();
    this.changed.clear();
    this.error = null;
    this.held = null;
    this.outdated = true;
    this.sequence++;
    this.drops++;
    this.emit();
  }

  /**
   * Waits for the writes before this one and holds the later ones back until
   * the returned function is called.
   */
  async lock(): Promise<() => void> {
    this.writes++;
    this.emit();
    const before = this.chain;
    let open = (): void => undefined;
    this.chain = new Promise<void>((resolve) => (open = resolve));
    await before;
    return () => {
      open();
      this.writes--;
      this.emit();
      if (!this.writes) this.hooks.idle();
    };
  }

  /** A response to a request sent at edit sequence `sent`. */
  respond(answer: D, sent: number): void {
    if (sent !== this.sequence) return;
    if (this.hooks.dragging()) this.held = answer;
    else this.adopt(answer);
  }

  /** The drag ended. */
  released(): void {
    const held = this.held;
    this.held = null;
    if (held) this.adopt(held);
  }

  /** A `config_changed` message. */
  told(revision: number): void {
    this.seen.revision = Math.max(this.seen.revision, revision);
  }

  /**
   * The server's document, fetched to see whether it moved. Takes it when it
   * did and nothing local is in the way, and answers why it took it.
   */
  offer(server: D): ReloadReason | null {
    if (!this.doc) {
      this.adopt(server);
      return null;
    }
    if (this.retired.has(server.server_id)) return null;
    const restarted = server.server_id !== this.doc.server_id;
    const moved = restarted || server.revision > this.doc.revision;
    if (!moved && !this.outdated) return null;
    if (!this.free) {
      this.see(server);
      return null;
    }
    this.adopt(server);
    if (!moved) return null;
    return restarted ? "restarted" : "changed";
  }

  stop(): void {
    this.cancelTimer();
  }

  /** Forgets the document and every edit, as before the first load: they were another person's. */
  reset(): void {
    this.drop();
    this.doc = null;
    this.outdated = false;
    this.refused.clear();
    this.seen = { revision: 0, server_id: "" };
    this.retired.clear();
    this.emit();
  }

  private see({ server_id, revision }: Stamped): void {
    if (server_id === this.seen.server_id) {
      this.seen.revision = Math.max(this.seen.revision, revision);
      return;
    }
    // A restarted node's revisions start from what it has, not from what the old one said
    if (this.seen.server_id) this.retired.add(this.seen.server_id);
    this.seen = { server_id, revision };
  }

  private adopt(server: D): void {
    // An answer from before a restart; the newer server's document is still to be read
    if (this.retired.has(server.server_id)) return;
    this.see(server);
    this.outdated = false;
    this.refused.clear();
    this.doc = server;
    this.held = null;
    this.emit();
  }

  private cancelTimer(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
  }

  private emit(): void {
    this.store.set({ doc: this.doc, save: this.saveState, error: this.error });
  }
}
