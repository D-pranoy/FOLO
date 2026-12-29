// The keys of the canvases (docs/architecture/ui.md#accessibility). Pure.
import type { Editing } from "./editing.svelte";

/** The holder of a drag made with the keys, beside the pointers' own ids. */
export const KEYS = -1;

/** An arrow key: right and up are positive, as on the axes. */
export interface Arrow {
  x: -1 | 0 | 1;
  y: -1 | 0 | 1;
  /** With Shift: bigger steps. */
  coarse: boolean;
}

type Key = Pick<KeyboardEvent, "key" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey">;

const ARROWS: Readonly<Record<string, Pick<Arrow, "x" | "y">>> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: 1 },
  ArrowDown: { x: 0, y: -1 },
};

export const isArrow = (key: string): boolean => key in ARROWS;

export function arrowOf(event: Key): Arrow | null {
  const arrow = ARROWS[event.key];
  return arrow ? { ...arrow, coarse: event.shiftKey } : null;
}

/** Each says whether it did something; a key that did nothing stays the page's. */
export interface CanvasActions {
  /** Editing starts: says what the keys will move. */
  begin: () => boolean;
  arrow: (arrow: Arrow) => boolean;
  /** The next part of the item. */
  part: () => boolean;
  /** The next item, or the one before. */
  item: (by: 1 | -1) => boolean;
  /** Takes a drag back, or lets go of a part. */
  cancel: () => boolean;
  /** Editing ended: says so. */
  ended: () => void;
}

export const ENDED = "Editing ended. Enter starts it again, Escape clears the selection";

export function canvasKey(event: KeyboardEvent, editing: Editing, on: CanvasActions): void {
  if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey) return;
  const arrow = arrowOf(event);
  let done = false;
  if (!editing.on) {
    // After a click every key that scrolls still scrolls
    if (event.key === "Escape") done = on.cancel();
    else if (event.key === "Enter" && !event.repeat) {
      editing.start();
      done = on.begin();
    }
  } else if (arrow) done = on.arrow(arrow);
  else if (event.key === "Enter" || event.key === " ") done = event.repeat || on.part();
  else if (event.key === "PageDown") done = on.item(1);
  else if (event.key === "PageUp") done = on.item(-1);
  else if (event.key === "Escape") {
    done = true;
    // One thing at a time: a drag, then the part, then editing; the selection is next
    if (!on.cancel()) {
      editing.end();
      on.ended();
    }
  }
  if (done) event.preventDefault();
}

/** The entry `by` after `current`, around the ends; the first when there is none. */
export function around<T>(list: readonly T[], current: T | null, by: number): T | undefined {
  const at = list.indexOf(current as T);
  if (at < 0) return by < 0 ? list[list.length - 1] : list[0];
  return list[(at + by + list.length) % list.length];
}

/** A number as screen readers say it: a real minus sign. */
export const spoken = (value: number): string => String(value).replace("-", "−");
