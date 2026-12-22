// New segments: names, free space, kinds (Lows, Mids, Highs) and auto split.
import { enforce } from "./limits";
import { clamp, MOTION_DEFAULTS, roundDb, roundHz, type EffectParams, type Segment } from "./segment";

export const BANDS: readonly (readonly [string, number, number])[] = [
  ["Sub", 20, 60],
  ["Bass", 60, 250],
  ["Low mid", 250, 500],
  ["Mid", 500, 2000],
  ["High mid", 2000, 4000],
  ["Presence", 4000, 6000],
  ["Air", 6000, 20000],
];

export function bandName(lo: number, hi: number): string {
  const center = Math.sqrt(lo * hi);
  return BANDS.find(([, a, b]) => center >= a && center < b)?.[0] ?? "Segment";
}

export function uniqueName(segments: readonly Pick<Segment, "name">[], base: string): string {
  const names = new Set(segments.map((s) => s.name));
  if (!names.has(base)) return base;
  for (let i = 2; ; i++) if (!names.has(`${base} ${i}`)) return `${base} ${i}`;
}

/** Longest run of LEDs not used by any segment, or the whole strip. */
export function freeLedRange(segments: readonly Pick<Segment, "start" | "end">[], ledCount: number): [number, number] {
  const used = new Uint8Array(ledCount);
  for (const s of segments) used.fill(1, s.start, s.end + 1);
  let best: [number, number] | null = null;
  let start = -1;
  for (let i = 0; i <= ledCount; i++) {
    if (i < ledCount && !used[i]) {
      if (start < 0) start = i;
    } else if (start >= 0) {
      if (!best || i - start > best[1] - best[0] + 1) best = [start, i - 1];
      start = -1;
    }
  }
  return best && best[1] - best[0] >= 1 ? best : [0, ledCount - 1];
}

/**
 * The segment "Add segment" creates: the next band and palette in turn on the
 * free LEDs, with `partial` on top. It isn't added to `segments`.
 */
export function newSegment(
  segments: readonly Segment[],
  ledCount: number,
  partial: Partial<Segment> & { id: string },
  palettes: readonly (readonly string[])[],
): Segment {
  const [, lo, hi] = BANDS[segments.length % BANDS.length] as (typeof BANDS)[number];
  const [start, end] = freeLedRange(segments, ledCount);
  const seg: Segment = {
    enabled: true,
    solo: false,
    lane: -1,
    start,
    end,
    freq_lo: lo,
    freq_hi: hi,
    trigger: "level",
    threshold: -60,
    ceiling: -25,
    gain: 1,
    curve: 1,
    attack: 15,
    release: 200,
    floor: 0,
    mode: "fill",
    direction: "forward",
    peak: false,
    ...MOTION_DEFAULTS,
    palette: [...(palettes[segments.length % palettes.length] ?? [])],
    name: "",
    ...partial,
  };
  seg.name = partial.name || uniqueName(segments, bandName(seg.freq_lo, seg.freq_hi));
  enforce(seg, null, ledCount);
  return seg;
}

export const KINDS = ["Lows", "Mids", "Highs"] as const;
export type Kind = (typeof KINDS)[number];

/** By name ("Lows 2"), else by the middle of the band. */
export function kindOf(seg: Pick<Segment, "name" | "freq_lo" | "freq_hi">): Kind {
  const named = KINDS.find((k) => seg.name === k || seg.name.startsWith(`${k} `));
  if (named) return named;
  const center = Math.sqrt(seg.freq_lo * seg.freq_hi);
  return center < 250 ? "Lows" : center < 4000 ? "Mids" : "Highs";
}

/** Settings for a new segment of a kind when the strip has none to copy. */
export function kindDefaults(kind: Kind): Omit<EffectParams, "direction"> & { direction: "center" | "forward" } {
  const common = {
    trigger: "hits",
    gain: 1,
    floor: 0,
    mode: "pulse",
    peak: false,
    ...MOTION_DEFAULTS,
  } as const;
  const shape = (
    freq_lo: number,
    freq_hi: number,
    threshold: number,
    ceiling: number,
    curve: number,
    attack: number,
    release: number,
  ) => ({ freq_lo, freq_hi, threshold, ceiling, curve, attack, release });
  if (kind === "Lows") {
    const palette = ["#0033CC", "#000080", "#4B00FF"];
    return { ...common, ...shape(35, 150, 2, 10, 1.6, 0, 45), direction: "center", palette };
  }
  if (kind === "Mids") {
    const palette = ["#FF3399", "#FF00FF", "#800080"];
    return { ...common, ...shape(250, 2000, 1, 9, 1.2, 25, 300), direction: "center", palette };
  }
  const palette = ["#800080", "#8F00FF", "#4B0082"];
  return { ...common, ...shape(5000, 16000, 4, 13, 1.3, 0, 40), direction: "forward", palette };
}

export interface AddedKind {
  /** The new list; the given one isn't changed. */
  segments: Segment[];
  added: Segment;
  /** The segment that gave up its right half, as it was before. */
  host: Segment | null;
}

/**
 * Adds a lows, mids or highs segment that reacts like the others of its kind.
 * It goes into free space, or takes the right half of the selected segment (the
 * widest one when none is selected). Null when there is no room.
 */
export function addKind(
  segments: readonly Segment[],
  kind: Kind,
  ledCount: number,
  selectedId: string | null,
  id: string,
): AddedKind | null {
  const siblings = segments.filter((s) => kindOf(s) === kind);
  const template = siblings.at(-1);
  // The lowest free number, so deleting Mids 2 and adding mids gives Mids 2 again
  const numbers = new Set(siblings.map((s) => Number(/ (\d+)$/.exec(s.name)?.[1]) || 1));
  let number = 1;
  while (numbers.has(number)) number++;
  const name = uniqueName(segments, `${kind} ${number}`);

  let [start, end] = freeLedRange(segments, ledCount);
  const free = end - start + 1 >= 4 && !segments.some((s) => s.start <= end && s.end >= start);
  let host: Segment | null = null;
  const list = [...segments];
  if (!free) {
    const widest = (a: Segment, b: Segment): Segment => (b.end - b.start > a.end - a.start ? b : a);
    host = segments.find((s) => s.id === selectedId) ?? (segments.length ? segments.reduce(widest) : null);
    if (!host || host.end - host.start < 1) return null;
    start = host.start + Math.ceil((host.end - host.start + 1) / 2);
    end = host.end;
    list[list.indexOf(host)] = { ...host, end: start - 1 };
  }

  const settings: Partial<Segment> = template ? structuredClone(template) : kindDefaults(kind);
  const partial = {
    ...settings,
    id,
    name,
    enabled: true,
    solo: false,
    start: Math.min(start, ledCount - 1),
    end,
    lane: host ? host.lane : -1,
  };
  // The palettes don't matter: the settings always bring one
  const added = newSegment(list, ledCount, partial, []);
  // Listed in strip order rather than last
  const index = list.findIndex((s) => s.start > added.start);
  list.splice(index < 0 ? list.length : index, 0, added);
  return { segments: list, added, host };
}

/** `count` equal pulse segments over the whole strip, bass first. */
export function autoSplit(count: number, ledCount: number, colors: readonly string[], newId: () => string): Segment[] {
  const n = clamp(Math.round(count) || 6, 1, Math.min(16, ledCount));
  const lo = 30;
  const hi = 16000;
  return Array.from({ length: n }, (_, i): Segment => {
    const f1 = lo * Math.pow(hi / lo, i / n);
    const f2 = lo * Math.pow(hi / lo, (i + 1) / n);
    const c = Math.floor((i * colors.length) / n);
    const threshold = -50 - 22 * (n > 1 ? i / (n - 1) : 0);
    return {
      id: newId(),
      name: `${i + 1} · ${bandName(f1, f2)}`,
      enabled: true,
      solo: false,
      lane: -1,
      start: Math.round((i * ledCount) / n),
      end: Math.round(((i + 1) * ledCount) / n) - 1,
      freq_lo: roundHz(f1),
      freq_hi: roundHz(f2),
      trigger: "level",
      threshold: roundDb(threshold),
      ceiling: roundDb(threshold + 32),
      gain: 1,
      curve: 1,
      attack: 10,
      release: 220,
      floor: 0,
      mode: "pulse",
      direction: "center",
      peak: false,
      ...MOTION_DEFAULTS,
      palette: [colors[c % colors.length] as string, colors[(c + 1) % colors.length] as string],
    };
  });
}
