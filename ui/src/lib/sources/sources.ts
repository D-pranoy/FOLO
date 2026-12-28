// What the Sources page works out from the documents and the live status.

import type { components } from "../api/schema";
import type { Zone } from "../api/types";
import type { Source } from "../stores/source";

export type LinkState = components["schemas"]["SourceLive"]["state"];
export type Screen = components["schemas"]["Screen"];
export type ScreenInput = components["schemas"]["sources"]["$defs"]["ScreenInput"];

/** The node's own engine, listed in the sources document only once something of it was saved. */
export const LOCAL = "local";

/** The document's sources, with the node's own engine first. */
export function listed(saved: readonly Source[], local: Source | undefined): Source[] {
  const own = saved.find((s) => s.id === LOCAL) ?? local;
  return [...(own ? [own] : []), ...saved.filter((s) => s.id !== LOCAL)];
}

/** A source's name; `programs` are those that ingest frames, which are sources too. */
export function sourceName(
  sources: readonly Source[],
  id: string,
  programs: readonly { id: string; name: string }[] = [],
): string {
  if (id === LOCAL) return "This computer";
  const program = programs.find((p) => p.id === id);
  if (program) return `${program.name} (program)`;
  return sources.find((s) => s.id === id)?.name ?? `Unknown source (${id})`;
}

/** One surface and the sources that drive it, the first one first. */
export interface Ranked {
  key: string;
  zoneId: string;
  surfaceId: string;
  title: string;
  sources: readonly string[];
  blend: boolean;
}

export function rankedSurfaces(zones: readonly Zone[]): Ranked[] {
  return zones.flatMap((zone) =>
    zone.surfaces.map((surface) => ({
      key: `${zone.id}/${surface.id}`,
      zoneId: zone.id,
      surfaceId: surface.id,
      title: zone.surfaces.length > 1 ? `${zone.name} · ${surface.role}` : zone.name,
      sources: surface.sources,
      blend: surface.blend_sources,
    })),
  );
}

/** `list` with the item at `index` one place up (-1) or down (+1); unchanged at the ends. */
export function move<T>(list: readonly T[], index: number, by: -1 | 1): T[] {
  const next = [...list];
  const to = index + by;
  if (to < 0 || to >= next.length || index < 0 || index >= next.length) return next;
  const [item] = next.splice(index, 1);
  next.splice(to, 0, item as T);
  return next;
}

export function link(state: LinkState | undefined): { label: string; status: "ok" | "warn" | "off" } {
  if (state === "connected") return { label: "Connected", status: "ok" };
  if (state === "connecting") return { label: "Connecting", status: "warn" };
  if (state === "pending") return { label: "Waiting for approval", status: "warn" };
  return { label: state === "offline" ? "Offline" : "No status", status: "off" };
}

/** A screen the source has or had: its saved choice, and its name while it is there. */
export interface ScreenRow {
  input: ScreenInput;
  name: string;
  present: boolean;
}

export function screenRows(saved: readonly ScreenInput[], found: readonly Screen[] | null): ScreenRow[] {
  const rows = (found ?? []).map((screen) => ({
    input: saved.find((s) => s.id === screen.id) ?? {
      id: screen.id,
      enabled: false,
      black_bars: { preset: "auto" as const, mode: "default" as const, threshold: 0.05 },
      profile: "video" as const,
    },
    name: screen.width ? `${screen.name} (${screen.width}×${screen.height})` : screen.name,
    present: true,
  }));
  const away = saved
    .filter((s) => !rows.some((r) => r.input.id === s.id))
    .map((input) => ({ input, name: input.id, present: false }));
  return [...rows, ...away];
}

/** The saved screens with `input` put in its place. */
export function withScreen(saved: readonly ScreenInput[], input: ScreenInput): ScreenInput[] {
  return saved.some((s) => s.id === input.id) ? saved.map((s) => (s.id === input.id ? input : s)) : [...saved, input];
}
