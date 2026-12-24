// Asking for a capture anew. An agent in `error`, after a declined dialog say,
// stays so until capture is no longer wanted and then is again
// (docs/integrations/display-capture.md, "Losing the link"). A client can bring
// that about with the source's screen: off, and on once the node has let go.

import type { Session } from "../../stores/session";
import { writeSource, type Source } from "../../stores/source";
import { onlyScreen } from "./screen";

/** How long to wait for the node to say `off`; without a stream it never does. */
const LET_GO_MS = 3000;

function letGo(session: Session, source: string): Promise<void> {
  return new Promise((resolve) => {
    const end = (): void => {
      clearTimeout(timer);
      resolve();
      // The first call can come before `subscribe` has returned
      queueMicrotask(() => stop());
    };
    const timer = setTimeout(end, LET_GO_MS);
    const stop = session.live.subscribe(({ status }) => {
      if (status?.sources[source]?.screen?.state === "off") end();
    });
  });
}

export async function captureAgain(session: Session, source: Source, screen: string): Promise<void> {
  const { sources } = session;
  const save = async (): Promise<void> => {
    if (!(await sources.flush())) throw new Error("It couldn't be saved. Try again.");
  };
  const now = (): Source | undefined => sources.value?.sources.find((s) => s.id === source.id);
  // All of them, or the node would turn to the next one that is on
  writeSource(session, source, (s) => {
    for (const each of s.inputs.screens) each.enabled = false;
  });
  await save();
  await letGo(session, source.id);
  const chosen = now()?.inputs.screens.find((s) => s.id === screen);
  // Another page may have chosen one meanwhile
  if (!chosen || now()?.inputs.screens.some((s) => s.enabled)) return;
  writeSource(session, source, (s) => (s.inputs.screens = onlyScreen(s.inputs.screens, chosen)));
  await save();
}
