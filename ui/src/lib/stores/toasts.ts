// Short messages at the foot of the page, one at a time; some offer an action.
// A pending action is never lost to a later message (parity checklist §14).
import { writable, type Readable } from "svelte/store";

export const TOAST_MS = 3200;
export const TOAST_ACTION_MS = 9000;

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

export const toasts: Readable<Toast | null> = { subscribe: current.subscribe };

function show(next: Toast | null): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  shown = next;
  current.set(next);
  if (next) timer = setTimeout(dismiss, next.action ? TOAST_ACTION_MS : TOAST_MS);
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

export const undoToast = (message: string, undo: () => void): void => toast(message, { label: "Undo", run: undo });
