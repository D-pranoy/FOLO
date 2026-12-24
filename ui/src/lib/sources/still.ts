// A button that must not be pressed by accident counts a press only after it,
// and what it is about, have stayed in one place for a while. So nothing that
// moves on the page, whatever moves it, can bring it under a pointer or finger
// that was about to press something else.

export const STILL_MS = 1000;

/** What an element is about and where it is in the window. */
export function placeOf(element: Element, about: string): string {
  const { left, top, width, height } = element.getBoundingClientRect();
  return [about, ...[left, top, width, height].map(Math.round)].join();
}

export function createStill(wait = STILL_MS) {
  let place = "";
  let since = 0;
  /** Notes where it is now; whether it has been there for long enough. */
  return (at: string, now: number): boolean => {
    if (at !== place) {
      place = at;
      since = now;
    }
    return now - since >= wait;
  };
}
