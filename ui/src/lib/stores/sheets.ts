// The one menu or info sheet of the page. It opens from inside panels but is
// shown outside them, so that no backdrop filter is nested (SheetHost.svelte).
import { writable, type Readable } from "svelte/store";

export interface Action {
  label: string;
  run: () => void;
  danger?: boolean;
}

export interface SheetContent {
  title: string;
  text?: string;
  actions?: readonly Action[];
}

const shown = writable<SheetContent | null>(null);
export const sheet: Readable<SheetContent | null> = { subscribe: shown.subscribe };

/** Actions that also have a visible control: a menu is only the quicker way. */
export const showMenu = (title: string, actions: readonly Action[]): void => shown.set({ title, actions });
/** What a tooltip says, for fingers. */
export const showInfo = (title: string, text: string): void => shown.set({ title, text });
export const closeSheet = (): void => shown.set(null);

/** How many sheets are open; the last one shows the messages. */
export const openSheets = writable(0);
