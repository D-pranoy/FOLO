// Pointer positions on a canvas, and the drag marker the session needs.

export function localPos(event: PointerEvent | MouseEvent): { x: number; y: number } {
  const rect = (event.currentTarget as Element).getBoundingClientRect();
  return { x: event.clientX - rect.left, y: event.clientY - rect.top };
}

/** Marks a drag in progress (`session.drag`); returns how to end it. */
export type StartDrag = () => () => void;

export const noDrag: StartDrag = () => () => undefined;

/**
 * A canvas's one drag: the pointer that started it and the session's marker.
 * Other fingers are ignored until it ends.
 */
export function createHold() {
  let held: { pointer: number; release: () => void } | null = null;
  return {
    /** False while another pointer drags. */
    take(pointer: number, startDrag: StartDrag): boolean {
      if (held) return false;
      held = { pointer, release: startDrag() };
      return true;
    },
    owns: (pointer: number): boolean => held?.pointer === pointer,
    get busy(): boolean {
      return held !== null;
    },
    /** Ends the drag; safe to call when there is none. */
    drop(): void {
      const release = held?.release;
      held = null;
      release?.();
    },
  };
}

export function capture(event: PointerEvent): void {
  (event.currentTarget as Element).setPointerCapture(event.pointerId);
}
