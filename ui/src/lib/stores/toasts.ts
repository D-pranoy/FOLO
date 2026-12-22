// Short messages at the foot of the page, one at a time; some offer an action.
import { writable, type Readable } from "svelte/store";

export const TOAST_MS = 3200;
export const TOAST_ACTION_MS = 9000;

export interface Toast {
  message: string;
  action?: { label: string; run: () => void };
}

const current = writable<Toast | null>(null);
let timer: ReturnType<typeof setTimeout> | null = null;

export const toasts: Readable<Toast | null> = { subscribe: current.subscribe };

export function dismiss(): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  current.set(null);
}

export function toast(message: string, action?: Toast["action"]): void {
  dismiss();
  current.set(action ? { message, action } : { message });
  timer = setTimeout(dismiss, action ? TOAST_ACTION_MS : TOAST_MS);
}

export const undoToast = (message: string, undo: () => void): void => toast(message, { label: "Undo", run: undo });
