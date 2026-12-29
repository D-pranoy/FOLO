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
  /** The node took this screen's rejection. */
  rejected: boolean;
  /** The node said that it is approved, here or anywhere. */
  approved: boolean;
  /** The source was in the list before, so being there says nothing by itself. */
  known: boolean;
  /** It was seen without a link since it asked, so a link is a new one. */
  away: boolean;
  /** The node has paired it since it asked. */
  paired: boolean;
}

/** What the node says of its sources at the time of an answer. */
export interface Sources {
  /** The paired ones, from `GET /sources`. */
  ids: ReadonlySet<string>;
  /** `undefined` while the live channel is down. */
  linked: (id: string) => boolean | undefined;
}

export const isOver = (shown: Shown): boolean => shown.missed > 0;

/** Whether the node paired it: it is new in the list, or was there and has linked again. */
const isPaired = ({ known, away }: Shown, id: string, sources: Sources): boolean =>
  sources.ids.has(id) && (!known || (away && !!sources.linked(id)));

/**
 * The requests on screen after another answer. One that ended keeps its place;
 * new ones go to the end. The two people answer in either order, and an admin
 * may answer on another screen, so only the node's list of sources tells how a
 * request ended, never which answer this screen saw last.
 */
export function follow(shown: readonly Shown[], listed: readonly JoinRequest[], sources: Sources): Shown[] {
  const kept = shown.map((each): Shown => {
    const { id } = each.request.node;
    const away = each.away || sources.linked(id) === false;
    const request = listed.find((r) => r.id === each.request.id);
    // An ended request never opens again: its id is made for one link
    // Nor does a code on screen ever change
    const same = request?.verification_code === each.request.verification_code;
    if (request && same && !each.missed) return { ...each, request, away, approved: each.approved || request.approved };
    // Taken back when the list loses it: the node lists a source before it is on disk
    const still = each.paired && sources.ids.has(id);
    const paired = still || (!each.rejected && isPaired({ ...each, away }, id, sources));
    return { ...each, away, paired, missed: each.missed + 1 };
  });
  const added = listed.filter((r) => !shown.some((each) => each.request.id === r.id));
  return [
    ...kept,
    ...added.map((request) => ({
      request,
      missed: 0,
      rejected: false,
      approved: request.approved,
      known: sources.ids.has(request.node.id),
      away: sources.linked(request.node.id) === false,
      paired: false,
    })),
  ];
}

/** Notes what the node took from this screen, also when the request is off its list already. */
export const answered = (shown: readonly Shown[], id: string, answer: "approved" | "rejected"): Shown[] =>
  shown.map((each) => (each.request.id === id ? { ...each, [answer]: true } : each));

/** How many answers it takes until a request that ended counts as ended without a pairing. */
const SETTLED = 3;

/**
 * Whether it has only just gone. The node takes a request off its list right
 * before it pairs the source, so its list of sources may not have it yet.
 */
export const settling = (shown: Shown): boolean =>
  isOver(shown) && shown.missed < SETTLED && !shown.rejected && !shown.paired;

/** What became of a request that ended: what the node said, and no guess. */
export function outcome(shown: Shown): string {
  if (shown.rejected) return "Rejected. Nothing was paired.";
  if (shown.paired) return "Paired.";
  if (settling(shown)) return "The request ended. Looking for the result…";
  return shown.known
    ? "The request ended. This source was paired before, and has not linked again since."
    : "The request ended, and this computer is not among the paired sources.";
}

// ---------------------------------------------------------------- the source

/** `unknown`: this page ended it, so it can't say whether the node was paired after all. */
export type AskedHere = Asked & { unknown?: true };

export const isOpen = (asked: Asked | null): boolean =>
  !!asked && ["connecting", "pending", "confirmed"].includes(asked.state);

/**
 * The source's request after another answer (`null`: the node has none). People
 * may be reading its code out, so it only goes on, or ends: any answer that is
 * about another request ends it here, and it stays ended on the screen until a
 * person clears it away (`shown` is then `null`).
 */
export function followAsked(shown: AskedHere | null, read: Asked | null): AskedHere | null {
  if (!shown) return read;
  if (!isOpen(shown)) return shown;
  const ended = (message: string): AskedHere => ({
    controller: shown.controller,
    state: "failed",
    message,
    unknown: true,
  });
  if (!read) return ended("it was cancelled on this computer");
  const code = shown.verification_code;
  const another =
    read.controller.id !== shown.controller.id ||
    // Once there is a code, the same request has it for as long as it is open
    (!!code && isOpen(read) && read.verification_code !== code) ||
    (shown.state === "confirmed" && read.state === "pending");
  return another ? ended("another one was made on this computer") : read;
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

/** How long until a hidden page looks whether it is shown again. */
const HIDDEN_MS = 5000;

/**
 * Runs `task` now, and again `wait()` ms after it is done, while the page is
 * visible. While `wait()` is null it rests without a timer until `now()`.
 */
export function repeat(task: () => Promise<void>, wait: () => number | null): { now: () => void; stop: () => void } {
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
    const hidden = typeof document !== "undefined" && document.hidden;
    if (!hidden) await task();
    running = false;
    if (stopped) return;
    if (again) {
      again = false;
      void run();
      return;
    }
    // What a hidden page left out is still to do
    const ms = wait() ?? (hidden ? HIDDEN_MS : null);
    if (ms !== null) timer = setTimeout(() => void run(), ms);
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
