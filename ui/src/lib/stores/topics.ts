// The live topics a panel reads. `status` alone carries only each source's
// link, the zones and the providers; a source's input, beat and now playing
// each come only to who asks for them (client API, topics and delivery).

import type { Session } from "./session";

export type SourcePart = "input" | "beat" | "media";

/** Subscribes to `parts` of the source; returns the call that ends it. */
export function watchSource(
  session: Pick<Session, "subscribe">,
  source: string,
  parts: readonly SourcePart[],
): () => void {
  const stops = parts.map((part) => session.subscribe(`${part}:${source}`));
  return () => stops.forEach((stop) => stop());
}
