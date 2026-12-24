// What the "Programs" section works out: tokens for programs that send frames (ADR-0050).

import type { components } from "../api/schema";
import type { Ranked } from "./sources";

export type IngestToken = components["schemas"]["IngestTokenInfo"];

/** The most surfaces a token may have. */
export const MOST_SURFACES = 16;

/** Where a program connects, seen from the page's own address. */
export function endpoint(location: { protocol: string; host: string }, local: boolean): string {
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  return `${scheme}://${location.host}/api/v1/ingest/${local ? "local" : "surfaces"}`;
}

/** Whether a token can be asked for: on a controller it needs surfaces, on a source it has none. */
export function askable(name: string, chosen: readonly string[], local: boolean): boolean {
  const named = name.trim().length > 0 && [...name.trim()].length <= 64;
  return named && (local || (chosen.length > 0 && chosen.length <= MOST_SURFACES));
}

/** Each surface once: a token names it by its id, whichever zone it is in. */
export function choices(surfaces: readonly Ranked[]): { id: string; title: string }[] {
  const titles = new Map<string, string[]>();
  for (const { surfaceId, title } of surfaces) titles.set(surfaceId, [...(titles.get(surfaceId) ?? []), title]);
  return [...titles].map(([id, all]) => ({ id, title: all.join(", ") }));
}

/** A token's surfaces by name; one that is gone says so. */
export function drawsOn(token: IngestToken, surfaces: readonly Ranked[]): string {
  if (token.kind === "local") return "The surfaces assigned to this computer";
  const known = choices(surfaces);
  return token.surfaces.map((id) => known.find((s) => s.id === id)?.title ?? `a deleted surface (${id})`).join(", ");
}

export function lastUsed(token: IngestToken): string {
  if (token.connected) return "Connected";
  return token.last_used ? `Last used ${new Date(token.last_used * 1000).toLocaleString()}` : "Never used";
}

/** The programs that may be put in a surface's priority list: those allowed to draw on it. */
export function programsFor(tokens: readonly IngestToken[], surfaceId: string): IngestToken[] {
  return tokens.filter((t) => t.kind === "surfaces" && t.surfaces.includes(surfaceId));
}
