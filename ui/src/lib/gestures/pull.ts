// Pulling a bottom sheet down closes it.

/** How far down, as a share of the sheet's height, lets go of it. */
const SHARE = 0.3;
/** A flick, in pixels a millisecond, closes it from any distance past the slop. */
const FLICK = 0.5;
const SLOP = 10;

/** Whether a pull of `dy` pixels that took `ms` closes a sheet `height` pixels tall. */
export function pulledShut(dy: number, ms: number, height: number): boolean {
  if (dy <= SLOP) return false;
  return dy >= height * SHARE || dy / Math.max(1, ms) >= FLICK;
}
