// Test patterns light real lights, so none is sent before the user confirms. A pattern ends
// by itself and the API has no stop, so the live one is short and renewed.

import type { components } from "../api/schema";
import { ApiError, type Client } from "../api/client";

export type Pattern = components["schemas"]["TestRequest"]["pattern"];

/** Sweeps by where the lights are in the room, not by how they are wired. */
export const ROOM_SWEEPS: readonly (readonly [Pattern, string])[] = [
  ["left_right", "Left to right"],
  ["front_back", "Front to back"],
  ["floor_ceiling", "Floor to ceiling"],
];

export const LIVE_SECONDS = 10;
export const LIVE_RENEW_MS = 8000;
export const TEST_SECONDS = 6;

export interface PatternState {
  allowed: boolean;
  /** The positions are being shown, renewed until turned off. */
  live: boolean;
  error: string;
}

export function createPatterns(client: Client, zone: string, emit: (state: PatternState) => void) {
  let state: PatternState = { allowed: false, live: false, error: "" };
  let timer: ReturnType<typeof setInterval> | null = null;
  const set = (change: Partial<PatternState>): void => emit((state = { ...state, ...change }));

  async function send(pattern: Pattern, target: string, seconds: number): Promise<boolean> {
    if (!state.allowed) return false;
    try {
      await client.post("/zones/{id}/test", { path: { id: zone }, body: { pattern, target, seconds } });
      set({ error: "" });
      return true;
    } catch (cause) {
      const busy = cause instanceof ApiError && cause.code === "target_busy";
      set({
        error: busy
          ? "Another zone that is on drives these lights. Turn it off to test them here."
          : (cause as Error).message,
      });
      return false;
    }
  }

  function halt(): void {
    if (timer !== null) clearInterval(timer);
    timer = null;
    if (state.live) set({ live: false });
  }

  return {
    allow: (): void => set({ allowed: true }),
    /** Stops renewing and takes the confirmation back. */
    revoke(): void {
      halt();
      set({ allowed: false });
    },
    run: (pattern: Pattern, target = ""): Promise<boolean> => send(pattern, target, TEST_SECONDS),
    async show(): Promise<void> {
      if (!state.allowed || timer !== null) return;
      set({ live: true });
      timer = setInterval(() => {
        if (typeof document !== "undefined" && document.hidden) return;
        void send("position", "", LIVE_SECONDS).then((sent) => {
          if (!sent) halt();
        });
      }, LIVE_RENEW_MS);
      if (!(await send("position", "", LIVE_SECONDS))) halt();
    },
    hide: halt,
  };
}
