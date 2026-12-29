// A source's saved settings. The node's own engine is listed in the sources
// document only once something of it was saved, so until then its defaults are
// read by id.
import type { components } from "../api/schema";
import type { Session } from "./session";

export type Source = components["schemas"]["sources"]["$defs"]["Source"];

export function writeSource(session: Session, defaults: Source, change: (source: Source) => void): void {
  session.sources.edit(defaults.id, (doc) => {
    let source = doc.sources.find((s) => s.id === defaults.id);
    if (!source) doc.sources.push((source = structuredClone(defaults)));
    change(source);
  });
}
