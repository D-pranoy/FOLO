// "Turn on the flash limiter for all zones" (ADR-0033 D4). The button covers
// every zone there is. There may be none yet on a first run, so the choice is
// also kept and applied to each new zone as it appears, once: turning its
// limiter off later stays.

import type { Session } from "../stores/session";

export interface Choice {
  on: boolean;
  /** The zones the automatic step has nothing left to do for. */
  zones: string[];
}

export const NO_CHOICE: Choice = { on: false, zones: [] };

type Zones = readonly { id: string }[];

/** The zones the automatic step has still to limit. */
export const owed = (zones: Zones, choice: Choice): string[] =>
  choice.on ? zones.map((z) => z.id).filter((id) => !choice.zones.includes(id)) : [];

/** Notes zones as limited; a choice taken back meanwhile stays taken back. */
export const noted = (choice: Choice, ids: readonly string[]): Choice => ({
  on: choice.on,
  zones: [...new Set([...choice.zones, ...ids])],
});

/**
 * Forgets zones that are gone, so that a new one with an old id is limited.
 * The same choice when none is.
 */
export function present(choice: Choice, zones: Zones): Choice {
  const kept = choice.zones.filter((id) => zones.some((z) => z.id === id));
  return kept.length === choice.zones.length ? choice : { on: choice.on, zones: kept };
}

/**
 * The button: every zone whose limiter is off now, whatever was done before.
 * The ids of all zones, or `null` when it couldn't be saved.
 */
export async function limitAll(zones: Session["zones"]): Promise<string[] | null> {
  const ids = (zones.value?.zones ?? []).map((z) => z.id);
  return (await limitZones(zones, ids)) ? ids : null;
}

/** Switches the limiter on in these zones; `false` when it couldn't be saved. */
export async function limitZones(zones: Session["zones"], ids: readonly string[]): Promise<boolean> {
  for (const id of ids) {
    if (zones.value?.zones.find((z) => z.id === id)?.flash_limiter.enabled !== false) continue;
    zones.edit(id, (doc) => {
      const zone = doc.zones.find((z) => z.id === id);
      if (zone) zone.flash_limiter.enabled = true;
    });
  }
  return zones.flush();
}
