// The reactive presets as the installed packs hold them: a "reaction" sets how a
// segment responds, never its colours (docs/architecture/content.md).
import { RANGE_KEYS, RESPONSE_KEYS, type ReactivePreset } from "./preset-match";

export interface Reaction extends ReactivePreset {
  name: string;
  description: string;
  group: string;
  tempo: string;
  /** Which preview moves, and how many seconds one round takes. */
  anim: string;
  seconds: number;
}

interface Item {
  name?: string;
  description?: string;
  hints?: { group?: string; tempo?: string; anim?: string; dur?: number };
  params?: Record<string, unknown>;
}

const pick = (params: Record<string, unknown>, keys: readonly string[]): Record<string, unknown> =>
  Object.fromEntries(keys.map((key) => [key, params[key]]));

export function toReaction(item: unknown): Reaction {
  const { name = "Preset", description = "", hints = {}, params = {} } = item as Item;
  return {
    name,
    description,
    group: hints.group ?? "Other",
    tempo: hints.tempo ?? "",
    anim: hints.anim ?? "breathe",
    seconds: hints.dur ?? 1,
    range: pick(params, RANGE_KEYS) as ReactivePreset["range"],
    response: pick(params, RESPONSE_KEYS) as ReactivePreset["response"],
  };
}

/** The presets by group, groups in the order they first appear. */
export function grouped(reactions: readonly Reaction[]): [string, Reaction[]][] {
  const groups: [string, Reaction[]][] = [];
  for (const reaction of reactions) {
    const group = groups.find(([name]) => name === reaction.group);
    if (group) group[1].push(reaction);
    else groups.push([reaction.group, [reaction]]);
  }
  return groups;
}
