// Pairing without an invite, on both sides (ADR-0045, docs/architecture/ui.md#join-requests).
// The node makes the code and decides when there is one; here is only what the
// two screens make of its answers.

import type { components } from "../api/schema";

type Schemas = components["schemas"];
export type JoinRequest = Schemas["JoinRequest"];
/** The source's own request, as its node tells it. */
export type Asked = Schemas["AskedController"];
/** A controller to ask, as it advertises itself. */
export type Controller = Schemas["AskController"];

// ---------------------------------------------------------------- the controller

export interface Shown {
  request: JoinRequest;
  /** How many answers in a row didn't list it any more; 0 while it is open. */
  missed: number;
  /** Rejected on this screen. */
  rejected: boolean;
  /** The source was paired before it asked, so being in the list says nothing. */
  known: boolean;
}

export const isOver = (shown: Shown): boolean => shown.missed > 0;

/**
 * The requests on screen after another answer. One that ended keeps its place,
 * so that no other moves under the pointer; new ones go to the end.
 */
export function follow(
  shown: readonly Shown[],
  listed: readonly JoinRequest[],
  known: (source: string) => boolean,
): Shown[] {
  const kept = shown.map((each): Shown => {
    const request = listed.find((r) => r.id === each.request.id);
    // An ended request never opens again: its id is made for one link
    return request && !each.missed ? { ...each, request } : { ...each, missed: each.missed + 1 };
  });
  const added = listed.filter((r) => !shown.some((each) => each.request.id === r.id));
  return [...kept, ...added.map((request) => ({ request, missed: 0, rejected: false, known: known(request.node.id) }))];
}

/**
 * Whether it was approved and has just gone. The node takes a request off its
 * list right before it pairs the source, so one more answer tells which it was.
 */
export const settling = (shown: Shown): boolean => shown.missed === 1 && shown.request.approved && !shown.rejected;

/** What became of a request that ended. */
export function outcome(shown: Shown, paired: boolean): string {
  const { approved } = shown.request;
  if (shown.rejected) return "Rejected. Nothing was paired.";
  if (approved && paired) return "Paired.";
  if (settling(shown)) return "Finishing…";
  return "The request ended before both sides had confirmed it. Nothing was paired.";
}

// ---------------------------------------------------------------- the source

export const isOpen = (asked: Asked | null): boolean =>
  !!asked && ["connecting", "pending", "confirmed"].includes(asked.state);

/**
 * The source's request after another answer (`null`: the node has none). A code
 * on screen is never swapped for another: people may be reading it out.
 */
export function followAsked(shown: Asked | null, read: Asked | null): Asked | null {
  if (!shown || !isOpen(shown)) return read;
  const ended = (message: string): Asked => ({ controller: shown.controller, state: "failed", message });
  if (!read) return ended("it was cancelled on this computer");
  const { verification_code: before } = shown;
  if (before && read.verification_code && read.verification_code !== before) {
    return ended("another one was made on this computer");
  }
  return read;
}

const KEY = /^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/;

/** Whether it is a controller's key: 32 bytes, base64url. */
export const isKey = (text: string): boolean => KEY.test(text);

// ---------------------------------------------------------------- both

const LIFETIME_S = 600;

/** The time left. The other computer's clock may be off, so it only informs: the node ends a request. */
export function timeLeft(expires: number, nowMs: number): string {
  const left = Math.min(LIFETIME_S, Math.max(0, Math.round(expires - nowMs / 1000)));
  if (left < 60) return "less than a minute left";
  const minutes = Math.ceil(left / 60);
  return `${minutes} minutes left`.replace(/^1 minutes/, "1 minute");
}

/** Runs `task` now, and again `wait()` ms after it is done, while the page is visible. */
export function repeat(task: () => Promise<void>, wait: () => number): { now: () => void; stop: () => void } {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let running = false;
  let again = false;
  let stopped = false;
  async function run(): Promise<void> {
    clearTimeout(timer);
    if (running) {
      again = true;
      return;
    }
    running = true;
    if (typeof document === "undefined" || !document.hidden) await task();
    running = false;
    if (stopped) return;
    if (again) {
      again = false;
      void run();
    } else timer = setTimeout(() => void run(), wait());
  }
  void run();
  return {
    now: () => void run(),
    stop: () => {
      stopped = true;
      clearTimeout(timer);
    },
  };
}
