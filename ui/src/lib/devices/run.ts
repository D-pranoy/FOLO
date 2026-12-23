// Reads and confirmed changes of one provider's administration, for a panel.

import { changeAdmin, readAdmin, record, text, type Change, type Values } from "./admin";
import type { Client } from "../api/client";

export interface AdminState {
  /** Action to its newest read. */
  values: Readonly<Record<string, Values>>;
  /** The change waiting for a confirmation. */
  pending: Change | null;
  busy: boolean;
  error: string;
  /** What the last change answered with a warning. */
  note: string;
}

export function createAdmin(client: Client, id: string, actions: readonly string[], emit: (state: AdminState) => void) {
  let state: AdminState = { values: {}, pending: null, busy: false, error: "", note: "" };
  const set = (change: Partial<AdminState>): void => emit((state = { ...state, ...change }));
  const message = (cause: unknown): string => (cause instanceof Error ? cause.message : String(cause));

  async function load(): Promise<void> {
    set({ busy: true, error: "" });
    const values: Record<string, Values> = {};
    let error = "";
    // One at a time: a small device answers one request at a time best
    for (const action of actions) {
      try {
        values[action] = await readAdmin(client, id, action);
      } catch (cause) {
        error = message(cause);
      }
    }
    set({ values, error, busy: false });
  }

  return {
    load,
    /** Holds a change until `confirm()`. */
    ask: (pending: Change): void => set({ pending, note: "", error: "" }),
    cancel: (): void => set({ pending: null }),
    async confirm(): Promise<void> {
      const change = state.pending;
      if (!change || state.busy) return;
      set({ pending: null, busy: true, error: "" });
      try {
        const answer = await changeAdmin(client, id, change.action, change.body);
        set({ note: text(record(answer).warning) || "Done." });
        await load();
      } catch (cause) {
        set({ error: message(cause), busy: false });
      }
    },
  };
}
