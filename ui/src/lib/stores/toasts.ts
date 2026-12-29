// Short messages at the foot of the page, one at a time; some offer an action.
// A pending action is never lost to a later message (parity checklist §14).
import { writable, type Readable } from "svelte/store";

export const TOAST_MS = 3200;
export const TOAST_ACTION_MS = 9000;
const UNDO = "Undo";

export interface Toast {
  message: string;
  action?: { label: string; run: () => void };
  /** The action's own message, without what joined it. */
  own?: string;
}

const current = writable<Toast | null>(null);
let shown: Toast | null = null;
/** Actions a newer action covers; each comes back once the newer one was used. */
let covered: Toast[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;
/** Someone is on the message, so it stays. */
let held = false;

export const toasts: Readable<Toast | null> = { subscribe: current.subscribe };

function show(next: Toast | null): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  shown = next;
  current.set(next);
  if (!next) held = false;
  if (next && !held) timer = setTimeout(dismiss, next.action ? TOAST_ACTION_MS : TOAST_MS);
}

/** Keeps the message while it is hovered or focused; `letGo` gives it its full time again. */
export function hold(): void {
  if (!shown) return;
  held = true;
  if (timer !== null) clearTimeout(timer);
  timer = null;
}

export function letGo(): void {
  if (!held) return;
  held = false;
  show(shown);
}

export function dismiss(): void {
  // An older action must not undo past one that was left in place
  covered = [];
  show(null);
}

/** Takes the shown action, and offers the one it covered. */
export function act(): void {
  const action = shown?.action;
  const next = covered.pop() ?? null;
  show(next);
  action?.run();
}

/** Takes the shown action if it is an Undo; false when there is none. */
export function undo(): boolean {
  if (shown?.action?.label !== UNDO) return false;
  act();
  return true;
}

export function toast(message: string, action?: Toast["action"]): void {
  const pending = shown?.action ? shown : null;
  if (!pending) return show(action ? { message, action } : { message });
  if (action) {
    covered.push(pending);
    return show({ message, action });
  }
  // A plain message joins the pending one, which keeps its button
  const own = pending.own ?? pending.message;
  show({ ...pending, own, message: `${own} · ${message}` });
}

export const undoToast = (message: string, undo: () => void): void => toast(message, { label: UNDO, run: undo });
