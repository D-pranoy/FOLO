// Pointer positions on a canvas, and the drag marker the session needs.

export function localPos(event: PointerEvent | MouseEvent): { x: number; y: number } {
  const rect = (event.currentTarget as Element).getBoundingClientRect();
  return { x: event.clientX - rect.left, y: event.clientY - rect.top };
}

/** Marks a drag in progress (`session.drag`); returns how to end it. */
export type StartDrag = () => () => void;

export const noDrag: StartDrag = () => () => undefined;

export function capture(event: PointerEvent): void {
  (event.currentTarget as Element).setPointerCapture(event.pointerId);
}
