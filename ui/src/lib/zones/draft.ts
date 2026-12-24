// A new zone, and turning it on.

import type { components } from "../api/schema";
import type { Client } from "../api/client";
import type { Zone } from "../api/types";
import type { Target } from "./lights";

export type ZoneType = Zone["type"];
type Reference = components["schemas"]["Reference"];

export const TYPES: readonly (readonly [ZoneType, string, string])[] = [
  ["music", "Music", "Lights that follow what plays"],
  ["screen", "TV or screen", "Lights around a TV"],
  ["desk", "Desk", "Lights at a desk"],
  ["room", "Room", "Lights around a room"],
  ["custom", "Custom", "Anything else"],
];

export const BOUNDS = { x: 4, y: 4, z: 2.5 };

/** The thing the room map is drawn around. */
export const referenceFor = (type: ZoneType): Reference =>
  referenceOf(type === "screen" ? "tv" : type === "desk" ? "desk" : type === "music" ? "listening" : "none");

/** That thing where it usually is: a TV or a desk at the front, the listener in the middle. */
export function referenceOf(kind: Reference["kind"]): Reference {
  const position =
    kind === "tv" || kind === "desk" ? { x: 0, y: 1.5, z: kind === "tv" ? 1 : 0.75 } : { x: 0, y: 0, z: 0 };
  return { kind, position, orientation: { yaw: 0, pitch: 0, roll: 0 }, size: { width: 1.2, height: 0.68 } };
}

/**
 * `now` as another kind of thing: where it was, as big and turned as it was. Only
 * what isn't at a height of its own (a TV's, a desk's) takes the usual one.
 */
export function referenceAs(now: Reference, kind: Reference["kind"]): Reference {
  if (now.kind === "none") return { ...referenceOf(kind), size: now.size, orientation: now.orientation };
  const { x, y } = now.position;
  return { ...now, kind, position: { x, y, z: referenceOf(kind).position.z } };
}

/**
 * The body of `POST /zones`. `surfaces` and `mappings` are left out so the node makes the
 * type's defaults, which it does only now; and the zone starts off, so it takes no lights
 * from a zone that is on.
 */
export function newZone(name: string, type: ZoneType, targets: Target[]): Partial<Zone> {
  const sent = targets.map((t) => {
    const made: Partial<Target> = { ...t };
    // Left out, the node fills them in and the device's describe completes them
    if (!Object.keys(t.capabilities).length) delete made.capabilities;
    if (!Object.keys(t.calibration).length) delete made.calibration;
    return made as Target;
  });
  return {
    name: name.trim().slice(0, 64) || "Zone",
    type,
    active: false,
    bounds: BOUNDS,
    reference: referenceFor(type),
    targets: sent,
  };
}

/** Turns the zone on; answers the zones that drive its lights when taking over wasn't asked. */
export async function activate(client: Client, id: string, takeOver: boolean): Promise<string[]> {
  const answer = await client.post("/zones/{id}/activate", { path: { id }, body: { take_over: takeOver } });
  return answer?.active ? [] : (answer?.conflicts ?? []);
}
