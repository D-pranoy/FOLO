// The photosensitivity warning, word for word as ADR-0033 D5 has it
// (warning.test.ts keeps the two alike), and what the node's answer to it does
// to a first run (ADR-0049 D20).

import type { Progress } from "./wizard";

export const WARNING_TITLE = "Photosensitivity warning.";

export const WARNING_TEXT =
  "Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can " +
  "trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or " +
  "anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or " +
  "loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before " +
  "use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.";

const STEP = "warning";

/**
 * A controller's first run, as this browser has it, with the answer the node
 * has: until there is one it is open at the warning, whatever the browser
 * remembers, and from then on the warning is done in every browser.
 */
export function withAnswer(p: Progress, answered: boolean): Progress {
  const done = p.done.includes(STEP);
  if (answered) return done ? p : { ...p, done: [...p.done, STEP] };
  if (!done && !p.closed) return p;
  return {
    ...p,
    at: STEP,
    done: p.done.filter((id) => id !== STEP),
    leaving: p.leaving || p.closed,
    closed: false,
  };
}
