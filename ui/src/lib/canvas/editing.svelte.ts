// Whether a canvas's keys edit (docs/architecture/ui.md#accessibility). They do
// once the keyboard reached it, or Enter was pressed on it; after a click the
// arrow and Page keys go on scrolling the page.

export interface Editing {
  readonly on: boolean;
  start: () => void;
}

export function createEditing(): Editing & {
  /** A press of the pointer: the keys are the page's again. */
  stop: () => void;
  focus: (canvas: Element) => void;
  blur: (canvas: Element) => void;
} {
  let on = $state(false);
  // The window lost focus, not the canvas: coming back changes nothing
  let away = false;
  return {
    get on() {
      return on;
    },
    start: () => void (on = true),
    stop: () => void (on = false),
    focus(canvas) {
      if (!away) on = canvas.matches(":focus-visible");
      away = false;
    },
    blur(canvas) {
      away = document.activeElement === canvas;
      if (!away) on = false;
    },
  };
}
