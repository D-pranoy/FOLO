// What a live region says, and when (docs/architecture/ui.md#accessibility).

/** How long a text must stay before it is spoken. */
export const SETTLE_MS = 500;

/**
 * Passes a text on once it has stayed the same for `delay` ms, so that live
 * data and held keys never speak at frame rate. What it starts with is on the
 * page already and isn't said.
 */
export function createAnnouncer(say: (text: string) => void, first = "", delay = SETTLE_MS) {
  let said = first;
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    hear(text: string): void {
      clearTimeout(timer);
      timer = undefined;
      if (text === said) return;
      timer = setTimeout(() => {
        said = text;
        say(text);
      }, delay);
    },
    stop(): void {
      clearTimeout(timer);
    },
  };
}
