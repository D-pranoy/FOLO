// A long press opens a menu or an info sheet
// (docs/architecture/ui.md#responsive-and-touch-rules).

export const LONG_PRESS_MS = 500;
/** How far a finger may drift, in pixels, and still press. */
export const PRESS_SLOP = 10;

/** One finger's press: `fire` runs once it has stayed put for long enough. */
export function createPress(ms: number = LONG_PRESS_MS) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let from: { id: number; x: number; y: number } | null = null;
  let fired = false;

  function cancel(): void {
    clearTimeout(timer);
    from = null;
  }

  return {
    down(id: number, x: number, y: number, fire: () => void): void {
      // A second finger makes it a gesture, not a press
      const alone = !from;
      cancel();
      fired = false;
      if (!alone) return;
      from = { id, x, y };
      timer = setTimeout(() => {
        from = null;
        fired = true;
        fire();
      }, ms);
    },
    move(id: number, x: number, y: number): void {
      if (from?.id === id && Math.hypot(x - from.x, y - from.y) > PRESS_SLOP) cancel();
    },
    cancel,
    /** This finger is down, has stayed put and hasn't fired yet: lifted now, it is a tap. */
    waiting: (id: number): boolean => from?.id === id,
    /** Forgets the last press: another kind of pointer is in use. */
    reset(): void {
      cancel();
      fired = false;
    },
    /** Something else opened it, such as the browser's own long press. */
    done(): void {
      cancel();
      fired = true;
    },
    /** The press already did its work, so the click that ends it does nothing. */
    get fired(): boolean {
      return fired;
    },
  };
}

const finger = (event: PointerEvent): boolean => event.pointerType !== "mouse";

/**
 * An attachment that opens a menu on a long press, a right click and the
 * keyboard's menu key. The press's own click is dropped.
 */
export function longPress(open: () => void) {
  return (node: HTMLElement): (() => void) => {
    const press = createPress();
    const down = (event: PointerEvent): void => {
      if (finger(event)) press.down(event.pointerId, event.clientX, event.clientY, open);
      else press.reset();
    };
    const move = (event: PointerEvent): void => press.move(event.pointerId, event.clientX, event.clientY);
    const menu = (event: Event): void => {
      event.preventDefault();
      // Android sends this for the same long press
      if (press.fired && (event as PointerEvent).pointerType !== "mouse") return;
      press.done();
      open();
    };
    const click = (event: MouseEvent): void => {
      // A click from the keyboard has no press before it
      if (!press.fired || event.detail === 0) return;
      event.preventDefault();
      event.stopPropagation();
    };
    const stops = ["pointerup", "pointercancel", "pointerleave"] as const;
    node.addEventListener("pointerdown", down);
    node.addEventListener("pointermove", move);
    for (const type of stops) node.addEventListener(type, press.cancel);
    node.addEventListener("contextmenu", menu);
    node.addEventListener("click", click, true);
    return () => {
      press.cancel();
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("pointermove", move);
      for (const type of stops) node.removeEventListener(type, press.cancel);
      node.removeEventListener("contextmenu", menu);
      node.removeEventListener("click", click, true);
    };
  };
}
