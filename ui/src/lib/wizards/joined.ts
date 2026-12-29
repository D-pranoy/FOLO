// Which source joined by the invite or the request of the "add a source"
// wizard. The node doesn't say who used an invite, so the wizard names a source
// by itself only when there is no other it could be; else a person picks.

import { LOCAL } from "../sources/sources";

export interface Since {
  /** The sources there were when the wizard began to look. */
  before: readonly string[];
  /** Those of them that were seen without a link since. */
  away: readonly string[];
}

export interface Now {
  ids: readonly string[];
  linked: (id: string) => boolean;
}

/** The sources that joined since: new ones, and known ones that linked again. Never the node's own engine. */
export const newcomers = ({ before, away }: Since, { ids, linked }: Now): string[] =>
  ids.filter((id) => id !== LOCAL && (!before.includes(id) || (away.includes(id) && linked(id))));

/**
 * The one that used the invite, once the node says it was used: the only
 * newcomer, unless it was in the list before, for that one may only have come
 * back.
 */
export function usedBy(used: boolean, since: Since, now: Now): string | undefined {
  const [only, ...others] = newcomers(since, now);
  return used && only && !others.length && !since.before.includes(only) ? only : undefined;
}
