// Asking for a capture anew. An agent in `error`, after a declined dialog say,
// stays so until capture is no longer wanted and then is again
// (docs/integrations/display-capture.md, "Losing the link"). A client can bring
// that about with the source's screen: off, and on once the node has let go.

import type { Session } from "../../stores/session";
import { writeSource, type Source } from "../../stores/source";
import { inTurnAsking } from "./turns";

/** How long to wait for the node to say `off`; without a stream it never does. */
const LET_GO_MS = 3000;

function letGo(session: Session, source: string, stop: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const end = (): void => {
      clearTimeout(timer);
      stop.removeEventListener("abort", end);
      resolve();
      // The first call can come before `subscribe` has returned
      queueMicrotask(() => unsubscribe());
    };
    const timer = setTimeout(end, LET_GO_MS);
    stop.addEventListener("abort", end);
    const unsubscribe = session.live.subscribe(({ status }) => {
      if (status?.sources[source]?.screen?.state === "off") end();
    });
  });
}

/**
 * Switches what is on off and on again. `off` names the screen an earlier try
 * left off when it failed. An Undo meanwhile ends it with the screens off.
 */
export function captureAgain(session: Session, source: Source, off?: string): Promise<void> {
  const { sources } = session;
  const save = async (): Promise<void> => {
    if (!(await sources.flush())) throw new Error("It couldn't be saved. Try again.");
  };
  const on = (): string[] =>
    (sources.value?.sources.find((s) => s.id === source.id)?.inputs.screens ?? [])
      .filter((s) => s.enabled)
      .map((s) => s.id);
  return inTurnAsking(session, async (stop) => {
    const were = on().length || off === undefined ? on() : [off];
    if (!were.length) return;
    // All of them, or the node would turn to the next one that is on
    writeSource(session, source, (s) => {
      for (const each of s.inputs.screens) each.enabled = false;
    });
    await save();
    if (!stop.aborted) await letGo(session, source.id, stop);
    // Undo has the last word, and another page may have chosen one meanwhile
    if (stop.aborted || on().length) return;
    writeSource(session, source, (s) => {
      for (const each of s.inputs.screens) each.enabled = were.includes(each.id);
    });
    await save();
  });
}
