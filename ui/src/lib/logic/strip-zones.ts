import type { Zone } from "../api/types";
import { uniqueName } from "./segments";

/** The zones with a strip, the music zone first, each with a name of its own: two may share one. */
export function stripZones(zones: readonly Zone[]): { zone: Zone; id: string; name: string }[] {
  return zones
    .filter((z) => z.surfaces.some((s) => s.kind === "strip"))
    .sort((a, b) => Number(b.type === "music") - Number(a.type === "music"))
    .reduce<{ zone: Zone; id: string; name: string }[]>(
      (made, zone) => [...made, { zone, id: zone.id, name: uniqueName(made, zone.name) }],
      [],
    );
}
