// How the built-in effects' parameters are named in the inspector. What a
// parameter is, and its limits, come from the effect's schema; an effect that
// isn't here shows every parameter under its schema's own names.
import type { Hints, Option } from "./fields";
import type { Segment } from "./segment";

const TRIGGERS: readonly Option[] = [
  ["level", "Level", "Lights when the band is louder than the threshold"],
  ["hits", "Hits", "Lights on sudden peaks above the band’s recent average"],
  ["beat", "Beat", "Flashes on the beat of the music"],
];
const TRIGGER_HELP: Record<Segment["trigger"], string> = {
  level: "Lights when the band is louder than the threshold. Best for meters and steady glows.",
  hits: "Lights on sudden peaks above the band’s average over the last second, so it adapts to every song and volume. Best for fast flicker.",
  beat: "Flashes on the beats found in the music, as bright as the band is loud: below the threshold a beat stays dark. Best for strobes, wipes and pulses in time.",
};
const EVERY: readonly Option[] = [
  [0.5, "½ beat", "Twice a beat"],
  [1, "1 beat", "Every beat"],
  [2, "2 beats", "Every other beat: the first and third of the bar"],
  [4, "1 bar", "Once a bar, on its first beat"],
];
const MODES: readonly (readonly [Segment["mode"], string, string])[] = [
  ["fill", "Fill", "Lights up along the segment like a level meter."],
  ["pulse", "Pulse", "The whole segment brightens with the level."],
  ["spectrum", "Spectrum", "Each LED follows its own slice of the frequency range."],
  ["shift", "Color shift", "The level picks the color from the palette."],
  ["scroll", "Scroll", "The color of the moment streams away from the start and fades out along the trail."],
  [
    "drops",
    "Drops",
    "Every hit drops a ripple at a random spot. Speed 0 keeps it a still spot; release sets how long it lasts.",
  ],
  [
    "scan",
    "Scan",
    "An eye bounces between the ends, moving faster the louder it gets. Idle glow keeps it visible when quiet.",
  ],
  [
    "wipe",
    "Wipe",
    "Every hit sweeps the next palette color across, turning around each time. Under 100% size a bar travels instead.",
  ],
  ["flow", "Flow", "Palette blobs drift along on their own, pushed faster and brighter by the music."],
  [
    "fire",
    "Fire",
    "Flames rise from the start, reaching higher the louder it gets. Colors go from cool (first) to hot (last).",
  ],
];
const DIRECTIONS: readonly Option[] = [
  ["forward", "→ Forward", "From the first LED to the last"],
  ["reverse", "← Reverse", "From the last LED to the first"],
  ["center", "↔ Center", "From the middle outwards"],
  ["edges", "→← Edges", "From both ends to the middle"],
];
const SIZE_LABEL: Partial<Record<string, string>> = {
  scroll: "Trail",
  drops: "Drop size",
  scan: "Eye size",
  wipe: "Bar size",
  flow: "Blob size",
};
const MOVING = new Set<unknown>(["scroll", "drops", "scan", "wipe", "flow", "fire"]);

const REACTS = "Reacts to";
const RESPONSE = "Response";
const LEDS = "LEDs";
/** The visualizer's sections, in order. */
export const SECTIONS = { reacts: REACTS, response: RESPONSE, leds: LEDS, colors: "Colors" } as const;

const VISUALIZER: Hints = {
  freq_lo: () => ({ label: "Low", section: REACTS, unit: "Hz", log: true, step: 1, digits: 1 }),
  freq_hi: () => ({ label: "High", section: REACTS, unit: "Hz", log: true, step: 1, digits: 1 }),
  trigger: () => ({ section: REACTS, options: TRIGGERS, explain: TRIGGER_HELP }),
  beats: ({ trigger }) => (trigger === "beat" ? { label: "Flash every", section: REACTS, options: EVERY } : null),
  threshold: ({ trigger }) => ({
    label: trigger === "hits" ? "Above avg" : "Threshold",
    section: REACTS,
    unit: "dB",
    step: 0.5,
  }),
  ceiling: () => ({ label: "Full at", section: REACTS, unit: "dB", step: 0.5 }),
  gain: () => ({ section: RESPONSE, unit: "×", step: 0.05 }),
  curve: () => ({ section: RESPONSE, step: 0.05 }),
  attack: () => ({ section: RESPONSE, unit: "ms" }),
  release: () => ({ section: RESPONSE, unit: "ms", step: 10, digits: 0 }),
  floor: () => ({ label: "Idle glow", section: RESPONSE, unit: "%", scale: 100, step: 0.01 }),
  mode: () => ({
    section: LEDS,
    options: MODES,
    explain: Object.fromEntries(MODES.map(([mode, , help]) => [mode, help])),
  }),
  direction: () => ({ section: LEDS, options: DIRECTIONS }),
  peak: ({ mode }) => (mode === "fill" ? { label: "Peak hold marker", section: LEDS } : null),
  speed: ({ mode }) => (MOVING.has(mode) ? { section: LEDS, unit: "LED/s", power: 2.5, step: 1 } : null),
  width: ({ mode }) => {
    const label = SIZE_LABEL[String(mode)];
    return label ? { label, section: LEDS, unit: "%", step: 1 } : null;
  },
  palette: () => ({ section: SECTIONS.colors }),
};

const PERCENT = { unit: "%", scale: 100, step: 0.01 } as const;

export const HINTS: Readonly<Record<string, Hints>> = {
  "audio-visualizer": VISUALIZER,
  brightness: {
    brightness: () => PERCENT,
    saturation: () => PERCENT,
  },
  mirror: {
    keep: () => ({
      label: "Keep",
      options: [
        ["first", "First half"],
        ["second", "Second half"],
      ],
    }),
  },
  blur: { radius: () => ({ unit: "LEDs" }) },
  trail: { fade: () => ({ label: "Fades over", unit: "ms", step: 10 }) },
};
