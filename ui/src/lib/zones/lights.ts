// The lights a zone can take, from what each provider answers. A zone's target keeps the
// provider's own target id: the node sends frames by it.

import type { Client } from "../api/client";
import { list, number, readAdmin, record, text, type Values } from "../devices/admin";
import type { components } from "../api/schema";
import type { Zone } from "../api/types";

export type Target = Zone["targets"][number];
type Vec3 = components["schemas"]["Vec3"];
type Bounds = components["schemas"]["Bounds"];

export interface Candidate {
  target: Target;
  badges: readonly string[];
  /** The provider told no positions, so the light is laid out for the user to drag. */
  unplaced: boolean;
}

const ORIGIN: Vec3 = { x: 0, y: 0, z: 1 };

const CAPABILITIES: Target["capabilities"] = {} as Target["capabilities"];
const CALIBRATION: Target["calibration"] = {} as Target["calibration"];

/** A target without what the node fills in itself. */
export function target(
  id: string,
  name: string,
  instance: string,
  address: { start: number; count: number },
  geometry: Target["geometry"],
): Target {
  return {
    id,
    name: name.slice(0, 64),
    kind: geometry.kind,
    provider: { instance, address: { ...address, channels: [] } },
    geometry,
    capabilities: CAPABILITIES,
    calibration: CALIBRATION,
  };
}

const lineOf = (count: number): Target["geometry"] => ({ kind: "line", count, path: [], positions: [] });

/** WLED's light capability bits: 1 RGB, 2 white, 4 CCT. */
function colours(lc: number): string {
  const parts = [lc & 1 ? "RGB" : "", lc & 2 ? "white" : "", lc & 4 ? "CCT" : ""].filter(Boolean);
  return parts.join(" + ") || "On/off";
}

const leds = (count: number): string => `${count} LED${count === 1 ? "" : "s"}`;

/** From the `info` administration read. */
export function wledLights(instance: string, info: Values): Candidate[] {
  const name = text(info.name) || "WLED";
  const all = record(info.leds);
  const total = number(all.count);
  const badge = colours(number(all.lc, 1));
  const offered = Array.isArray(info.targets) ? info.targets.map(text) : [];
  const made: Candidate[] = [];
  const add = (id: string, label: string, start: number, count: number, geometry: Target["geometry"]): void => {
    if (count < 1 || !offered.includes(id)) return;
    made.push({
      target: target(id, label, instance, { start, count }, geometry),
      badges: [badge, leds(count), "up to 66 Hz"],
      unplaced: true,
    });
  };
  const matrix = record(all.matrix);
  const [width, height] = [number(matrix.w), number(matrix.h)];
  if (width && height) {
    add("matrix", `${name} matrix`, 0, width * height, {
      kind: "grid",
      width,
      height,
      plane: { origin: ORIGIN, u: { x: 1, y: 0, z: 0 }, v: { x: 0, y: 0, z: -1 } },
      wiring: { order: "row", serpentine: false, start: "top_left" },
    });
  }
  add("strip", name, 0, total, lineOf(total));
  for (const segment of list(info.segments)) {
    const id = number(segment.id);
    const start = number(segment.start);
    const count = number(segment.stop) - start;
    add(`seg:${id}`, text(segment.name) || `${name} segment ${id}`, start, count, lineOf(count));
  }
  return made;
}

/** The LEDs a WLED line has now; `null` when the device no longer offers it. */
export async function countOf(client: Client, target: Target): Promise<number | null> {
  const { instance } = target.provider;
  const now = wledLights(instance, await readAdmin(client, instance, "info")).find((l) => l.target.id === target.id);
  return now?.target.geometry.kind === "line" ? now.target.geometry.count : null;
}

/** One Hyperion instance; its LED count is typed, no read gives it. */
export function hyperionLight(instance: string, running: number, name: string, count: number): Candidate {
  return {
    target: target(String(running), name || "Hyperion", instance, { start: 0, count }, lineOf(count)),
    badges: ["RGB", leds(count)],
    unplaced: true,
  };
}

/** Targets of a Hue area, as a `zone_sync` import's dry run answers them: positions included. */
export function hueLights(answer: Values): Candidate[] {
  return list(record(answer.zone).targets).map((item) => {
    const found = item as unknown as Target;
    const count = found.geometry.kind === "line" ? found.geometry.count : 1;
    return {
      target: found,
      badges: ["RGB", `${count} element${count === 1 ? "" : "s"}`, "up to 50 Hz"],
      unplaced: false,
    };
  });
}

/** Why a light can't join those already chosen, or `null`. */
export function clash(chosen: readonly Target[], next: Target): string | null {
  for (const other of chosen) {
    // Ids are the provider's, so two devices can have the same one
    if (other.id === next.id) return `Another light here already has the id “${next.id}” (${other.name}).`;
    if (other.provider.instance !== next.provider.instance) continue;
    const a = other.provider.address;
    const b = next.provider.address;
    if (a.channels.length || b.channels.length) {
      if (a.channels.some((c) => b.channels.includes(c))) return `It drives the same channels as ${other.name}.`;
    } else if (a.start < b.start + b.count && b.start < a.start + a.count) {
      return `It drives the same LEDs as ${other.name}.`;
    }
  }
  return null;
}

/** Lines across the room one behind another, points in a row in front: all inside the bounds. */
export function layOut(targets: readonly Candidate[], bounds: Bounds, placed = { lines: 0, points: 0 }): Target[] {
  const z = Math.min(1, bounds.z);
  let { lines, points } = placed;
  return targets.map(({ target: t, unplaced }) => {
    if (!unplaced) return t;
    const g = t.geometry;
    if (g.kind === "point") {
      const x = (((points % 5) - 2) * bounds.x) / 6;
      const y = bounds.y / 4 - Math.floor(points++ / 5) * 0.4;
      return { ...t, geometry: { ...g, position: { x, y, z } } };
    }
    const y = bounds.y / 4 - (lines++ % 8) * (bounds.y / 10);
    const half = bounds.x / 4;
    if (g.kind === "line") {
      return {
        ...t,
        geometry: {
          ...g,
          path: [
            { x: -half, y, z },
            { x: half, y, z },
          ],
        },
      };
    }
    if (g.kind === "grid") {
      const w = Math.min(half * 2, 1);
      const h = Math.min((w * g.height) / g.width, bounds.z);
      const plane = { origin: { x: -w / 2, y, z: h }, u: { x: w, y: 0, z: 0 }, v: { x: 0, y: 0, z: -h } };
      return { ...t, geometry: { ...g, plane } };
    }
    return t;
  });
}
