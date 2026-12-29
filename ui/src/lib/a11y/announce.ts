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

/** The connection as it is said: connecting and a hidden page's pause say nothing new. */
export const connectionSaid = (last: string, state: string): string =>
  state === "online" ? "Online" : state === "offline" ? "Offline" : last;

/** Sources that wait to be let in, as shown and as said. */
export const askingSaid = (count: number): string =>
  count === 1 ? "A source asks to join" : `${count} sources ask to join`;

/** The save state as it is said: every edit is unsaved for a moment, which isn't news. */
export const saveSaid = (last: string, state: string): string =>
  state === "failed" ? "Save failed" : state === "saved" ? "Changes saved" : last;
