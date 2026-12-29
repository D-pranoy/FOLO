import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { LiveStatus, State, Zone } from "../api/types";
import { staticFeed } from "../canvas/feed";
import { segmentsOf, type Layer } from "../logic/layers";
import { toReaction } from "../logic/reactions";
import type { Segment } from "../logic/segment";
import type { Source } from "../stores/source";
import AmbientLight from "./AmbientLight.svelte";
import AudioInput from "./AudioInput.svelte";
import ColourRanges from "./ColourRanges.svelte";
import Music from "./Music.svelte";
import Reactive from "./Reactive.svelte";
import { html, sessionWith, words } from "./render-test";
import SegmentList from "./SegmentList.svelte";

const state = JSON.parse(readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8")) as State;
const zone = state.zones.zones[0] as Zone;
const layers = state.show.scenes[0]?.layers_by_role["strip.main"] as Layer[];
const segments = segmentsOf(layers, 60);
const nothing = (): void => undefined;
const startDrag = () => nothing;

const source = {
  id: "local",
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
} as unknown as Source;

type Live = LiveStatus["sources"][string];
const live = (part: object) => sessionWith({ sources: { local: { state: "connected", ...part } as Live } });

describe("the music card", () => {
  const media = { state: "playing", app: "Player", title: "A song", artist: "A band", album: "", art: 0, colors: [] };
  const card = (part: object, change: Partial<Zone> = {}): string =>
    html(Music, { session: live(part), zone: { ...zone, ...change }, source, startDrag, onzone: nothing });

  it("shows the art, title, artist and player, with its controls", () => {
    const shown = card({ media: { ...media, art: 5 } });
    expect(shown).toMatch(/<img src="\/api\/v1\/sources\/local\/media\/art\?art=5"[^>]*width="56" height="56"/);
    expect(words(shown)).toContain("A song A band · Player Playing");
    for (const name of ["Previous track", "Play or pause", "Next track"])
      expect(shown).toContain(`aria-label="${name}"`);
    expect(card({ media })).not.toContain("<img");
    expect(words(card({ media: { ...media, title: "" } }))).toContain("Unknown title");
  });

  it("says every state it can be in", () => {
    const says = (value: string): string => words(card({ media: { ...media, state: value } }));
    expect(says("paused")).toContain("Paused");
    expect(says("stopped")).toContain("Stopped");
    for (const [value, text] of [
      ["off", "Media reading is off."],
      ["unavailable", "for example as a Windows service"],
      ["error", "Couldn't read the media sessions."],
      ["none", "Nothing is playing."],
    ] as const) {
      expect(says(value), value).toContain(text);
      // Nothing to control
      expect(card({ media: { ...media, state: value } }), value).not.toContain("Next track");
    }
    expect(words(card({}))).toContain("No live status for the player");
  });

  it("shows the art's colours only while they are used", () => {
    const colors = ["#FF0000", "#00FF00"];
    expect(card({ media: { ...media, colors } }, { album_colors: true })).toMatch(/style="background: ?#00FF00/);
    expect(card({ media: { ...media, colors } }, { album_colors: false })).not.toContain("#00FF00");
  });

  it("lights one of four dots for the beat of the bar, once the tempo is sure", () => {
    const beat = { bpm: 119.7, confidence: 1, locked: true, phase: 0, bar_beat: 2 };
    const dots = (part: object): string[] =>
      [...(/aria-label="Beat of the bar"[^>]*>(.*?)<\/span>/s.exec(card(part))?.[1] ?? "").matchAll(/<i[^>]*>/g)].map(
        ([dot]) => dot,
      );
    expect(dots({ beat }).map((dot) => /class="[^"]*\bon\b/.test(dot))).toEqual([false, false, true, false]);
    expect(dots({ beat: { ...beat, locked: false } }).some((dot) => /\bon\b/.test(dot))).toBe(false);
    expect(words(card({ beat }))).toContain("120 BPM");
    expect(words(card({}))).toContain("No tempo yet");
  });
});

describe("the audio input", () => {
  const input = {
    ...{ state: "ok", label: "Speakers", rate: 48000, channels: 2, packets_per_s: 99.8, delay_ms: 2.4, glitches: 0 },
    ...{ peaks_db: [-6, -9], clip: false, gain_db: 0, auto_gain_db: 4.25 },
  };
  const panel = (part: object, audio: object = {}): string =>
    html(AudioInput, {
      session: live(part),
      source: { ...source, inputs: { ...source.inputs, audio: { ...source.inputs.audio, ...audio } } },
      startDrag,
    });

  it("says the format, packets, delay and glitches", () => {
    expect(words(panel({ input }))).toContain("48 kHz · 2 ch · 100 packets/s · 2 ms delay");
    expect(words(panel({ input }))).not.toContain("glitch");
    expect(words(panel({ input: { ...input, glitches: 1 } }))).toContain("1 glitch");
    expect(words(panel({ input: { ...input, glitches: 3 } }))).toContain("3 glitches");
  });

  it("says why there is no sound", () => {
    expect(words(panel({ input: { ...input, state: "waiting", message: "Waiting for Player to start" } }))).toContain(
      "Waiting for Player to start",
    );
    expect(words(panel({ input: { ...input, state: "error" } }))).toContain("The input failed");
    expect(words(panel({}))).toContain("No live status for the input");
  });

  it("lights CLIP, offers a gain reset, and tells what auto level adds", () => {
    expect(panel({ input: { ...input, clip: true } })).toMatch(/class="clip on/);
    expect(panel({ input })).not.toMatch(/class="clip on/);
    const reset = (gain: number) => /<button[^>]*>\s*Reset gain/.exec(panel({ input }, { gain }))?.[0];
    expect(reset(0)).toContain("disabled");
    expect(reset(3)).not.toContain("disabled");
    expect(panel({ input })).toMatch(/aria-label="Gain"[^>]*min="-24"[^>]*max="24"/);
    expect(words(panel({ input }, { auto_level: true }))).toMatch(/Auto level adds \+4\.[23] dB now/);
    expect(words(panel({ input }))).not.toContain("Auto level adds");
  });

  it("says that the default output follows the system", () => {
    const says = "whichever the system plays on";
    expect(words(panel({ input }))).toContain(says);
    expect(words(panel({ input }, { device: "in:Microphone" }))).not.toContain(says);
    expect(words(panel({ input }, { app: "player.exe" }))).not.toContain(says);
  });
});

describe("the ambient light", () => {
  const card = (change: Partial<Zone> = {}, ambient = 0, quiet_s = 0): string =>
    html(AmbientLight, {
      session: sessionWith({ zones: { [zone.id]: { active: true, ambient, quiet_s } } }),
      zone: { ...zone, ...change },
      sourceId: "local",
      startDrag,
      onreactive: nothing,
      onchange: nothing,
    });

  it("offers the eight colours and one of your own, solid or breathing", () => {
    const shown = card();
    expect(shown.match(/class="swatch/g)?.length).toBeGreaterThanOrEqual(8);
    expect(shown).toMatch(/aria-label="UV" aria-pressed="true"/);
    expect(shown).toContain('aria-label="Custom ambient color"');
    expect(words(shown)).toContain("Solid Breathe");
  });

  it("asks for the delay in Auto only, and says what shows", () => {
    expect(card({ reactive: "auto" })).toContain("Switch to ambient light after");
    expect(card({ reactive: "on" })).not.toContain("Switch to ambient light after");
    expect(words(card({ reactive: "auto" }, 1, 12))).toContain("Showing the ambient light, quiet for 12 s");
  });
});

describe("the segment list", () => {
  const list = (of: Segment[], selected: string | null = null): string =>
    html(SegmentList, {
      segments: of,
      selected,
      feed: staticFeed(),
      onselect: nothing,
      onmenu: nothing,
      onchange: nothing,
    });

  it("says where a segment is, what it hears and how it moves", () => {
    const [bass] = segments as [Segment];
    expect(words(list([bass]))).toContain("LED 0–19 · 25 Hz–160 Hz · Fill");
    expect(words(list([{ ...bass, trigger: "hits" }]))).toContain("Fill · Hits");
    for (const [beats, text] of [
      [0.5, "½ beat"],
      [1, "Beat"],
      [2, "2 beats"],
      [4, "Bar"],
    ] as const) {
      expect(words(list([{ ...bass, trigger: "beat", beats }]))).toContain(`Fill · ${text}`);
    }
  });

  it("marks the selected, the soloed and the ones that are off", () => {
    const [a, b] = segments as [Segment, Segment];
    const shown = list(
      [
        { ...a, solo: true },
        { ...b, enabled: false },
      ],
      a.id,
    );
    expect(shown).toMatch(/<li class="selected/);
    expect(shown).toMatch(/<li class="muted/);
    expect(shown).toMatch(/aria-pressed="true" aria-label="Solo Bass"/);
    expect(words(list([]))).toContain("No segments yet.");
  });
});

describe("the reactive presets", () => {
  const item = (id: string): object =>
    JSON.parse(
      readFileSync(new URL(`../../../../packs/folo/core/reactions/${id}.json`, import.meta.url), "utf8"),
    ) as object;
  const reactions = ["kick-punch", "vu-meter"].map((id) => toReaction(item(id)));

  it("show their range, what they are and how fast, and which one a segment has", () => {
    const [segment] = segments as [Segment];
    const [kick] = reactions;
    if (!kick) throw new Error("no preset");
    const shown = html(Reactive, {
      segment: { ...segment, ...kick.range, ...kick.response },
      reactions,
      onapply: nothing,
    });
    expect(words(shown)).toContain(`${kick.name}`);
    expect(words(shown)).toContain(`Hz · ${kick.description}`);
    expect(words(shown)).toContain(kick.tempo);
    expect(shown.match(/class="tile[^"]*" aria-pressed="true"/g)).toHaveLength(1);
    expect(words(shown)).toContain(`Applies to ${segment.name}.`);
    expect(words(html(Reactive, { segment: undefined, reactions, onapply: nothing }))).toContain(
      "a preset adds a new segment",
    );
  });
});

describe("colours by range", () => {
  const panel = (of: Segment[]): string => html(ColourRanges, { segments: of, palettes: new Map(), onchange: nothing });

  it("starts from the first segment of a range, and says when they differ", () => {
    const [a] = segments as [Segment];
    const b = { ...a, id: "b", palette: ["#00FF00", "#0000FF"] };
    const mixed = "These segments have different colors";
    expect(words(panel([a, b]))).toContain(mixed);
    expect(words(panel([a, { ...a, id: "b" }]))).not.toContain(mixed);
    expect(panel([b, a])).toMatch(/color 1 of 2"[^>]*value="#00ff00"/);
  });
});
