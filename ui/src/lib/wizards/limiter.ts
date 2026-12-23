// "Turn on the flash limiter for all zones" (ADR-0033 D4). On a first run there
// may be no zone yet, so the choice is kept and applied to each zone as it
// appears. A zone is done once: turning its limiter off later stays.

import type { Session } from "../stores/session";

/** The zones the choice hasn't reached. */
export const owed = (zones: readonly { id: string }[], limited: readonly string[]): string[] =>
  zones.map((z) => z.id).filter((id) => !limited.includes(id));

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
