// The page's shortcuts: which keys are the page's, and the setting that turns
// the single-character ones off (WCAG 2.1.4; docs/architecture/ui.md#accessibility).
import { get, writable, type Readable } from "svelte/store";

type Key = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "repeat" | "defaultPrevented" | "isComposing" | "target"
> & { getModifierState?: (key: string) => boolean };

/** Inputs that take no text: a key pressed on one is still the page's. */
const NO_TEXT = ["checkbox", "radio", "range", "button", "submit", "color", "file"];
const FIELDS = `input${NO_TEXT.map((type) => `:not([type="${type}"])`).join("")}, textarea, select, [contenteditable]`;

/** Whether the key belongs to a field, or something nearer already took it. */
export function taken(event: Key): boolean {
  const target = event.target as { closest?: (selector: string) => unknown } | null;
  return event.defaultPrevented || event.isComposing || !!target?.closest?.(FIELDS);
}

/**
 * The segment a Delete is meant for: that of the row in focus, or the selected
 * one from a canvas (`data-segments`). `null` anywhere else, such as on a
 * slider, a switch or a menu, where Delete says nothing about the segment.
 */
export function segmentAt(target: EventTarget | null, selected: string | null): string | null {
  const element = target as { closest?: (selector: string) => HTMLElement | null } | null;
  const row = element?.closest?.("[data-segment]");
  if (row) return row.dataset.segment ?? null;
  return element?.closest?.("[data-segments]") ? selected : null;
}

/** Ctrl+D or ⌘+D, but on no form control, a slider or a switch included. */
export const duplicateKey = (event: Key): boolean =>
  event.key.toLowerCase() === "d" &&
  (event.ctrlKey || event.metaKey) &&
  !(event.target as { closest?: (selector: string) => unknown } | null)?.closest?.("input, textarea, select");

const KEY = "folo.characterKeys";

function saved(): boolean {
  try {
    return localStorage.getItem(KEY) !== "0";
  } catch {
    return true; // storage blocked: the default
  }
}

const enabled = writable(saved());
export const characterKeys: Readable<boolean> = { subscribe: enabled.subscribe };

export function setCharacterKeys(on: boolean): void {
  enabled.set(on);
  try {
    localStorage.setItem(KEY, on ? "1" : "0");
  } catch {
    // storage blocked: the setting holds until the page is closed
  }
}

/** The way a brightness key goes: `[` down, `]` up, 0 for any other. */
export function brightnessKey(event: Key): -1 | 0 | 1 {
  if (event.key !== "[" && event.key !== "]") return 0;
  // Many layouts type brackets with AltGr, which Windows reports as Ctrl+Alt
  if ((event.ctrlKey || event.metaKey) && !event.getModifierState?.("AltGraph")) return 0;
  if (taken(event) || !get(enabled)) return 0;
  return event.key === "]" ? 1 : -1;
}

/** Ctrl+Z or ⌘+Z outside a field; held down, it takes one Undo, not all that are waiting. */
export const undoKey = (event: Key): boolean =>
  event.key.toLowerCase() === "z" &&
  (event.ctrlKey || event.metaKey) &&
  !event.shiftKey &&
  !event.altKey &&
  !event.repeat &&
  !taken(event);
