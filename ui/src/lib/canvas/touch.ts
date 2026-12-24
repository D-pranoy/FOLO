// A finger on an empty part of a canvas scrolls the page
// (docs/architecture/ui.md#responsive-and-touch-rules).

/**
 * An attachment for a canvas with `touch-action: pan-y`: the browser scrolls, but
 * not while the canvas is `busy` with the finger. A pen draws at once, as a mouse
 * does, so it never scrolls.
 */
export function scrollsPage(busy: () => boolean) {
  return (canvas: HTMLElement): (() => void) => {
    const move = (event: TouchEvent): void => {
      if (busy() && event.cancelable) event.preventDefault();
    };
    // It is read as the pointer goes down, and a pen hovers before that
    const over = (event: PointerEvent): void => {
      canvas.style.touchAction = event.pointerType === "pen" ? "none" : "";
    };
    // Not passive, or it couldn't stop the scrolling
    canvas.addEventListener("touchmove", move, { passive: false });
    canvas.addEventListener("pointerover", over);
    return () => {
      canvas.removeEventListener("touchmove", move);
      canvas.removeEventListener("pointerover", over);
    };
  };
}
