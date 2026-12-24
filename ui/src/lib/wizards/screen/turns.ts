// The wizard's saves, "Try again" and Undo each change several documents, so
// they run one at a time: none ever sees another one half done. Undo doesn't
// wait for a running "Try again", which would switch the screen on after it.

import type { Session } from "../../stores/session";

interface Turns {
  last: Promise<unknown>;
  asking?: AbortController;
}
const turns = new WeakMap<Session, Turns>();

function of(session: Session): Turns {
  const known = turns.get(session) ?? { last: Promise.resolve() };
  turns.set(session, known);
  return known;
}

/** Runs the action once all before it have ended, however they did. */
export function inTurn<T>(session: Session, action: () => Promise<T>): Promise<T> {
  const mine = of(session);
  const result = mine.last.then(action);
  mine.last = result.catch(() => undefined);
  return result;
}

/** Runs a retry, which `stopAsking` can end early. */
export function inTurnAsking(session: Session, action: (stop: AbortSignal) => Promise<void>): Promise<void> {
  return inTurn(session, async () => {
    const mine = of(session);
    const control = (mine.asking = new AbortController());
    try {
      await action(control.signal);
    } finally {
      delete mine.asking;
    }
  });
}

/** Ends a running retry where it is: with the screen off. */
export const stopAsking = (session: Session): void => of(session).asking?.abort();
