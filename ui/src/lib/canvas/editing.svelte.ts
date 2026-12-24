// Whether a canvas's keys edit (docs/architecture/ui.md#accessibility). They do
// once the keyboard reached it, or Enter was pressed on it; after a click or
// Escape the arrow and Page keys scroll the page.

/** `idle`: without the focus. `clicked` and `ended` have it, but don't edit. */
type Mode = "idle" | "clicked" | "ended" | "on";

export interface Editing {
  readonly on: boolean;
  /** Enter would start it: the canvas has the focus, and its keys scroll. */
  readonly waiting: boolean;
  /** Reached or used by keyboard, so the ring and the keys are shown. */
  readonly shown: boolean;
  start: () => void;
  /** Escape: the keys are the page's again, and that is shown. */
  end: () => void;
}

export function createEditing(): Editing & {
  /** A press of the pointer: the keys are the page's again. */
  stop: () => void;
  focus: (canvas: Element) => void;
  blur: (canvas: Element) => void;
} {
  let mode = $state<Mode>("idle");
  // The window lost focus, not the canvas: coming back changes nothing
  let away = false;
  return {
    get on() {
      return mode === "on";
    },
    get waiting() {
      return mode === "clicked" || mode === "ended";
    },
    get shown() {
      return mode === "on" || mode === "ended";
    },
    start: () => void (mode = "on"),
    end: () => void (mode = "ended"),
    stop: () => void (mode = "clicked"),
    focus(canvas) {
      if (!away) mode = canvas.matches(":focus-visible") ? "on" : "clicked";
      away = false;
    },
    blur(canvas) {
      away = document.activeElement === canvas;
      if (!away) mode = "idle";
    },
  };
}
