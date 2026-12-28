import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { LiveStatus, Zone } from "../api/types";
import { html, sessionWith, words } from "./render-test";
import ZoneBar from "./ZoneBar.svelte";

const state = JSON.parse(readFileSync(new URL("../../../e2e/fixtures/state.json", import.meta.url), "utf8")) as {
  zones: { zones: Zone[] };
};
const zone = state.zones.zones[0] as Zone;

type Live = LiveStatus["sources"][string];
const input = { state: "ok", label: "Speakers", packets_per_s: 100 };
const media = { state: "playing", app: "Player", title: "A song", artist: "A band", album: "", art: 7, colors: [] };
const beat = { bpm: 123.6, confidence: 1, locked: true, phase: 0, bar_beat: 0 };

function bar(live: object | null, change: Partial<Zone> = {}, ambient = 0): string {
  const status = live && {
    sources: { local: live as Live },
    zones: { [zone.id]: { active: true, ambient, quiet_s: 0 } },
  };
  const nothing = (): void => undefined;
  return html(ZoneBar, {
    session: sessionWith(status),
    zone: { ...zone, ...change },
    master: 1,
    sourceId: "local",
    startDrag: () => nothing,
    onbrightness: nothing,
    onreactive: nothing,
    onoutput: nothing,
    onambient: nothing,
    onmusic: nothing,
  });
}

describe("the zone bar", () => {
  it("shows the device, the frame rate, the song with its cover and the tempo", () => {
    const shown = bar({ state: "connected", input, media, beat });
    expect(words(shown)).toContain("Speakers");
    expect(words(shown)).toContain("100 fps");
    expect(words(shown)).toContain("A song · A band");
    expect(shown).toContain("/api/v1/sources/local/media/art?art=7");
    expect(words(shown)).toContain("124 BPM");
    // The bar's first beat has its own colour
    expect(shown).toMatch(/class="dot first/);
    expect(bar({ state: "connected", beat: { ...beat, bar_beat: 2 } })).not.toMatch(/class="dot first/);
  });

  it("dims a paused song, and has no chip or tempo without them", () => {
    expect(bar({ state: "connected", media: { ...media, state: "paused", art: 0 } })).toMatch(
      /class="btn playing paused/,
    );
    const bare = bar({ state: "connected" });
    expect(words(bare)).not.toContain("BPM");
    expect(bare).not.toContain("playing");
    expect(words(bar(null))).toMatch(/Offline.*– fps/);
  });

  it("lights the ambient indicator while the ambient light shows", () => {
    const lit = bar({ state: "connected" }, { ambient: { ...zone.ambient, color: "#FF3399" } }, 0.5);
    expect(lit).toMatch(/class="lit/);
    // The dot takes its colour from the button's own
    expect(lit).toMatch(/class="btn ambient[^>]*style="--amb: ?#FF3399/);
    expect(bar({ state: "connected" })).not.toMatch(/class="lit/);
  });

  it("says whether the output is on, and which mode is", () => {
    expect(bar({ state: "connected" }, { active: false })).toMatch(
      /role="switch"[^>]*aria-checked="false"[^>]*>.*?Lights</s,
    );
    expect(bar({ state: "connected" }, { reactive: "off" })).toMatch(/aria-pressed="true"[^>]*>Off</);
  });
});
