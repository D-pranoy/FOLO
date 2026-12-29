// The scope of the browser's session, followed for as long as the page is open.
// Every tab shares the session's cookie, so another tab can change it. This
// page's live channel then closes and comes back, which is when it is read again.

import { writable, type Readable } from "svelte/store";

import type { Session } from "../stores/session";
import { readScope, type Scope } from "./access";

export interface ScopeStore extends Readable<Scope | null> {
  /** Whether the node said it, rather than that it couldn't be read. */
  readonly known: Readable<boolean>;
  stop(): void;
}

/** How long until a scope that couldn't be read is asked for again. */
export const AGAIN_MS = 5000;

/** `null` until it is known, and while signed out. */
export function followScope({ client, app, live }: Pick<Session, "client" | "app" | "live">): ScopeStore {
  const store = writable<Scope | null>(null);
  const known = writable(false);
  let inside = false;
  let online = false;
  let asked = 0;
  let again: ReturnType<typeof setTimeout> | undefined;

  async function read(): Promise<void> {
    const mine = ++asked;
    clearTimeout(again);
    const found = await readScope(client);
    if (mine !== asked) return;
    if (found) known.set(true);
    else again = setTimeout(() => void read(), AGAIN_MS);
    // Unknown: what was known stays, and else nothing is hidden, since the node refuses anyway
    store.update((before) => found ?? before ?? "admin");
  }

  // Any refusal says it, whichever request met it. A reading under way still
  // counts: the refusal may be a late one, of the session before
  client.onrefused = () => {
    if (!inside) return;
    known.set(true);
    store.set("control");
  };

  const unfollow = [
    app.subscribe(({ loaded, signedOut }) => {
      const now = loaded && !signedOut;
      if (now === inside) return;
      inside = now;
      if (now) void read();
      else {
        asked++;
        clearTimeout(again);
        known.set(false);
        store.set(null);
      }
    }),
    live.subscribe(({ state }) => {
      const now = state === "online";
      if (now && !online && inside) void read();
      online = now;
    }),
  ];

  return {
    subscribe: store.subscribe,
    known: { subscribe: known.subscribe },
    stop() {
      asked++;
      clearTimeout(again);
      delete client.onrefused;
      for (const end of unfollow) end();
    },
  };
}
