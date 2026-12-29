// The effects menu's entries: the scenes of the installed packs, saved presets
// among them (parity checklist §2, docs/architecture/content.md).
import type { components } from "../api/schema";
import { ledRange, segmentsOf, type Layer } from "./layers";
import { RESPONSE_KEYS, sameValue } from "./preset-match";
import type { Reaction } from "./reactions";
import type { Segment } from "./segment";
import { bandName } from "./segments";

export type Scene = components["schemas"]["show"]["$defs"]["Scene"];

export const SAVED_PACK = "local/my-presets";
export const ROLE = "strip.main";
export const GENRES = [
  "EDM",
  "House",
  "Techno",
  "Drum & Bass",
  "Dubstep",
  "Trap",
  "Hip-hop",
  "Pop",
  "R&B",
  "Rock",
  "Metal",
  "Jazz",
  "Classical",
  "Lo-fi",
  "Ambient",
] as const;
/** A preset tagged with this shows up under every genre. */
export const ALL_GENRES = "All genres";
const HIDDEN = new Set(["default", ALL_GENRES.toLowerCase()]);

export type Tempo = "Very fast" | "Fast" | "Medium" | "Slow";

export interface Entry {
  ref: string;
  id: string;
  name: string;
  description: string;
  tags: readonly string[];
  source: "Saved" | "Genre" | "Effect" | "Pack";
  tempo: Tempo;
  scene: Scene;
  /** The strip length its cells were made for; 0 when it has none. */
  ledCount: number;
  /** The item as the library holds it, to be written back whole. */
  item: Record<string, unknown>;
}

export function tempoOf(segments: readonly Pick<Segment, "attack" | "release">[]): Tempo {
  const releases = segments.filter((s) => s.attack < 250).map((s) => s.release);
  if (!releases.length) return "Slow";
  const fastest = Math.min(...releases);
  if (fastest <= 35) return "Very fast";
  return fastest <= 90 ? "Fast" : "Medium";
}

/** The layers a scene lays on a strip: its main strip role, else its first. */
export const stripLayers = (scene: Scene): readonly Layer[] =>
  scene.layers_by_role[ROLE] ?? Object.values(scene.layers_by_role)[0] ?? [];

/** The entry's segments on a strip of `count` LEDs. */
export function entrySegments(entry: Pick<Entry, "scene" | "ledCount">, count: number): Segment[] {
  const layers = stripLayers(entry.scene);
  const made = entry.ledCount;
  if (!made || made === count) return segmentsOf(layers, count);
  return segmentsOf(layers, made).map((segment) => {
    const { start, end } = ledRange(
      { kind: "relative", start: segment.start / made, end: (segment.end + 1) / made, snap: "nearest" },
      count,
    );
    return { ...segment, start, end };
  });
}

interface Item {
  ref: string;
  pack: string;
  item: unknown;
}

export function toEntry({ ref, pack, item }: Item): Entry {
  const {
    id = "",
    description = "",
    scene,
    led_count: ledCount = 0,
  } = item as {
    id?: string;
    description?: string;
    scene: Scene;
    led_count?: number;
  };
  const source = pack.startsWith("local/")
    ? "Saved"
    : pack === "folo/genres"
      ? "Genre"
      : pack === "folo/effects"
        ? "Effect"
        : "Pack";
  const entry = {
    ref,
    id,
    description,
    source,
    scene,
    ledCount,
    item: item as Record<string, unknown>,
    name: scene.name,
    tags: scene.tags,
  } as const;
  return { ...entry, tempo: tempoOf(entrySegments(entry, ledCount || 60)) };
}

/** The reference `default_scene` names (ADR-0038 D2): ids of old keep working. */
export function fullRef(name: string): string {
  if (!name || name.includes("/")) return name;
  if (name.startsWith("fx:")) return `folo/effects:${name.slice(3)}`;
  if (name.startsWith("genre:")) return `folo/genres:${name.slice(6)}`;
  return `${SAVED_PACK}:${name}`;
}

export const visibleTags = (tags: readonly string[]): string[] => tags.filter((t) => !HIDDEN.has(t.toLowerCase()));

/** The reaction a segment behaves like, or what it does. */
export function reactionName(segment: Segment, reactions: readonly Reaction[]): string {
  const match = reactions.find(
    (r) => r.range.trigger === segment.trigger && RESPONSE_KEYS.every((k) => sameValue(segment[k], r.response[k])),
  );
  if (match) return match.name;
  if (segment.trigger === "beat") return "On the beat";
  return segment.mode === "fill" ? "Meter" : segment.mode.charAt(0).toUpperCase() + segment.mode.slice(1);
}

export interface Range {
  role: string;
  lo: number;
  hi: number;
  reaction: string;
  palette: readonly string[];
}

/** One line per band and reaction, not per segment. */
export function rangesOf(segments: readonly Segment[], reactions: readonly Reaction[]): Range[] {
  const ranges = new Map<string, Range>();
  for (const s of segments) {
    const reaction = reactionName(s, reactions);
    const key = `${s.freq_lo}|${s.freq_hi}|${reaction}`;
    if (ranges.has(key)) continue;
    const role = s.name.replace(/\s+(\d+|left|right)$/i, "") || bandName(s.freq_lo, s.freq_hi);
    ranges.set(key, { role, lo: s.freq_lo, hi: s.freq_hi, reaction, palette: s.palette });
  }
  return [...ranges.values()];
}

/** Whether it flashes quickly (docs/architecture/ui.md#photosensitivity). */
export const flashes = (segments: readonly Segment[]): boolean =>
  segments.some((s) => (s.trigger === "beat" ? s.beats <= 1 : s.attack === 0 && s.release <= 60));

/** Whether every whitespace-separated term is somewhere in the entry. */
export function matches(entry: Entry, group: string, ranges: readonly Range[], query: string): boolean {
  const text = [entry.name, entry.description, group, ...entry.tags, ...ranges.flatMap((r) => [r.role, r.reaction])]
    .join(" ")
    .toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((term) => text.includes(term));
}

export interface Category {
  id: string;
  name: string;
  description?: string;
  items?: readonly string[];
}

export interface Group {
  id: string;
  name: string;
  description: string;
  entries: Entry[];
}

/**
 * The menu's groups: the pack's categories, "mine" filled with the saved
 * presets and what none lists under "More". The default comes first.
 */
export function groupsOf(entries: readonly Entry[], categories: readonly Category[], defaultRef: string): Group[] {
  const first = (list: Entry[]): Entry[] =>
    list.sort((a, b) => Number(b.ref === defaultRef) - Number(a.ref === defaultRef));
  const byRef = new Map(entries.map((e) => [e.ref, e]));
  const groups = categories.map((c) => ({
    id: c.id,
    name: c.name,
    description: c.description ?? "",
    entries: first(
      c.id === "mine"
        ? entries.filter((e) => e.source === "Saved")
        : (c.items ?? []).flatMap((ref) => byRef.get(ref) ?? []),
    ),
  }));
  const listed = new Set(groups.flatMap((g) => g.entries.map((e) => e.ref)));
  const rest = entries.filter((e) => !listed.has(e.ref));
  if (rest.length) groups.push({ id: "more", name: "More", description: "", entries: first(rest) });
  return groups;
}

/** Tags as typed, without repeats in another case. */
export function mergeTags(chosen: readonly string[], typed: string): string[] {
  const seen = new Set<string>();
  return [...chosen, ...typed.split(",")]
    .map((t) => t.trim())
    .filter((t) => t && !seen.has(t.toLowerCase()) && seen.add(t.toLowerCase()));
}

/** A saved preset: the layers as they play, cells counted on this strip, and the knobs that set them. */
export function savedItem(
  id: string,
  name: string,
  tags: string[],
  layers: readonly Layer[],
  count: number,
  macros: Scene["macros"] = [],
) {
  const saved = new Set(layers.map((layer) => layer.id));
  const knobs = macros
    .map((m) => ({ ...m, targets: m.targets.filter((t) => saved.has(t.layer)) }))
    .filter((m) => m.targets.length);
  return {
    id,
    schema_version: 2,
    description: "",
    hints: {},
    led_count: count,
    scene: { id, name, tags, layers_by_role: { [ROLE]: [...layers] }, macros: knobs },
  };
}
