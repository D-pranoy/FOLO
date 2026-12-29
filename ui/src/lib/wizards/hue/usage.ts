// Whether another app streams to a bridge, and taking over once a person agrees
// (docs/integrations/hue.md#screens, ADR-0013 D5).

import { ApiError, type Client } from "../../api/client";
import { changeAdmin, list, readAdmin, text } from "../../devices/admin";
import { CLOCK, type Clock } from "./pairing";

export interface Area {
  id: string;
  name: string;
  lights: readonly string[];
  /** Another app streams to it now. */
  taken: boolean;
}

export async function readAreas(client: Client, id: string): Promise<Area[]> {
  return list((await readAdmin(client, id, "entertainment")).areas).map((area) => ({
    id: text(area.id),
    name: text(area.name),
    lights: Array.isArray(area.lights) ? area.lights.map(text) : [],
    taken: area.in_use_by_another_app === true,
  }));
}

/** `readAreas` for a bridge just paired: the node takes a moment to connect to it. */
export async function readAreasSoon(client: Client, id: string, tries = 6, clock: Clock = CLOCK): Promise<Area[]> {
  for (;;) {
    try {
      return await readAreas(client, id);
    } catch (cause) {
      if (--tries < 1 || !(cause instanceof ApiError) || cause.code !== "provider_error") throw cause;
      await clock.sleep(1000);
    }
  }
}

/** What taking over would stop, in the node's words. Nothing changes. */
export const askTakeOver = async (client: Client, id: string): Promise<string> =>
  text((await readAdmin(client, id, "entertainment_take_over")).would);

/** Stops the other app's stream. Only after a confirmation. */
export async function takeOver(client: Client, id: string): Promise<void> {
  await changeAdmin(client, id, "entertainment_take_over", {});
}
