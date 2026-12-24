import { describe, expect, it } from "vitest";

import type { LiveStatus, ShowDocument, Zone } from "../../api/types";
import type { ScreenInput } from "../../sources/sources";
import * as wizard from "../wizard";
import {
  barsText,
  captureView,
  onlyScreen,
  opensSettings,
  outcome,
  picture,
  putScreen,
  screenZones,
  showsScreen,
  stepsFor,
  strayLights,
  surfaceFor,
  wizardHref,
  wizardSource,
  zoneNotice,
  type ScreenStatus,
} from "./screen";

const surface = (id: string, role: string, sources = ["local"]) => ({
  id,
  kind: role.startsWith("canvas") ? "canvas" : "strip",
  resolution: { width: 64, height: 36 },
  role,
  sources,
  blend_sources: false,
});

const zone = (over: object = {}): Zone =>
  ({
    id: "tv",
    name: "TV",
    type: "screen",
    active: true,
    surfaces: [surface("floor", "canvas.room"), surface("panel", "canvas.screen"), surface("s", "strip.a")],
    targets: [{ id: "lamp", name: "Lamp" }],
    mappings: [{ id: "m", surface: "panel", target: "lamp" }],
    ...over,
  }) as unknown as Zone;

const layer = (id: string, effect: string, enabled = true) => ({ id, name: id, effect: { id: effect }, enabled });

const show = (): ShowDocument =>
  ({
    active: { tv: "music", other: "music" },
    scenes: [
      {
        id: "music",
        name: "Music",
        tags: [],
        layers_by_role: {
          "strip.a": [layer("bass", "audio-visualizer")],
          "canvas.screen": [layer("wash", "audio-visualizer"), layer("old", "screen", false)],
        },
        macros: [{ id: "k", name: "Knob", value: 0.5, targets: [{ layer: "bass" }, { layer: "wash" }] }],
      },
    ],
  }) as unknown as ShowDocument;

const ids = () => {
  let n = 0;
  return () => `new${++n}`;
};

const status = (over: Partial<ScreenStatus> = {}): ScreenStatus => ({
  state: "capturing",
  backend: "dda",
  screen: "one",
  fps: 60,
  hdr: false,
  protected: false,
  bars: { top: 0, bottom: 0, left: 0, right: 0 },
  ...over,
});

const live = (screen?: ScreenStatus, state = "connected"): LiveStatus =>
  ({ sources: { local: { state, ...(screen ? { screen } : {}) } }, zones: {}, providers: {} }) as LiveStatus;

const LOCAL = { id: "local", name: "This computer", local: true };

describe("the steps", () => {
  it("ask for the source only when there are several", () => {
    expect(stepsFor(1).map((s) => s.id)).toEqual(["screen", "zone", "consent", "bars", "done"]);
    expect(stepsFor(2)[0]?.id).toBe("source");
  });

  it("come back where they were left", () => {
    const steps = stepsFor(1);
    let at = wizard.complete(steps, wizard.START);
    expect(at.at).toBe("zone");
    at = wizard.skipAll(steps, at);
    expect(at.closed).toBe(true);
    expect(wizard.resume(steps, at).at).toBe("zone");
  });
});

describe("the address", () => {
  it("carries the source", () => {
    for (const id of ["local", "a/b c", ""]) expect(wizardSource(wizardHref(id))).toBe(id);
    expect(wizardSource("#/sources/screen")).toBe("");
    expect(wizardSource("#/sources/screen/%")).toBe("");
  });

  it.each(["", "#/sources", "#/sources/screens", "#/zones/screen"])("is not %j", (hash) => {
    expect(wizardSource(hash)).toBeNull();
  });
});

describe("onlyScreen", () => {
  const input = (id: string, enabled: boolean): ScreenInput => ({
    id,
    enabled,
    profile: "game",
    black_bars: { preset: "off", mode: "osd", threshold: 0.1 },
  });

  it("turns one on, the others off, and keeps their settings and order", () => {
    const next = onlyScreen([input("a", true), input("b", false)], input("b", false));
    expect(next).toEqual([input("a", false), input("b", true)]);
    expect(onlyScreen([input("a", true)], input("c", false))).toEqual([input("a", false), input("c", true)]);
  });
});

describe("the zone", () => {
  it("is one with a canvas, a TV's first", () => {
    const room = zone({ id: "room", type: "room" });
    const strip = zone({ id: "strip", surfaces: [surface("s", "strip.a")] });
    expect(screenZones([strip, room, zone()]).map((z) => z.id)).toEqual(["tv", "room"]);
  });

  it("shows it on the TV's surface, or else a canvas", () => {
    expect(surfaceFor(zone(), show())?.id).toBe("panel");
    expect(surfaceFor(zone({ surfaces: [surface("s", "strip.a"), surface("floor", "canvas.room")] }), show())?.id).toBe(
      "floor",
    );
    expect(surfaceFor(zone({ surfaces: [surface("s", "strip.a")] }), show())).toBeUndefined();
  });

  it("goes on with the surface that shows it already", () => {
    const doc = show();
    putScreen(doc, zone(), "canvas.room", ids());
    expect(surfaceFor(zone(), doc)?.id).toBe("floor");
  });

  it("says which lights don't follow the surface", () => {
    const stray = (over: object, at = 1): string => {
      const tv = zone(over);
      return strayLights(tv, tv.surfaces[at] as Zone["surfaces"][number]);
    };
    expect(stray({})).toBe("");
    expect(stray({}, 0)).toMatch(/^None of the lights in TV/);
    const strip = { id: "strip", name: "Shelf strip" };
    expect(stray({ targets: [{ id: "lamp", name: "Lamp" }, strip] })).toMatch(
      /won't follow the picture: Shelf strip\.$/,
    );
  });

  it("has all that capture waits for, or not", () => {
    const doc = show();
    const source = { id: "local", surfaces: ["panel"] };
    expect(showsScreen(zone(), doc, source, null)).toBe(false);
    putScreen(doc, zone(), "canvas.screen", ids());
    expect(showsScreen(zone(), doc, source, null)).toBe(true);
    expect(showsScreen(zone({ active: false }), doc, source, null)).toBe(false);
    expect(showsScreen(zone(), doc, { id: "local", surfaces: [] }, null)).toBe(false);
    // On in the file, but an earlier zone has its lights
    const held = live(status({ protected: true }));
    held.zones.tv = { active: false, ambient: 0, quiet_s: 0 };
    expect(showsScreen(zone(), doc, source, held)).toBe(false);
    expect(zoneNotice(zone(), doc, held)).toBeUndefined();
    expect(showsScreen(zone(), doc, { id: "desk", surfaces: ["panel"] }, null)).toBe(false);
  });
});

describe("putScreen", () => {
  it("copies the zone's scene, and leaves the one it had to the other zones", () => {
    const doc = show();
    putScreen(doc, zone(), "canvas.screen", ids());
    expect(doc.scenes[0]).toEqual(show().scenes[0]);
    expect(doc.active).toEqual({ tv: "new2", other: "music" });
    const made = doc.scenes[1];
    expect(made?.layers_by_role["strip.a"]?.map((l) => l.id)).toEqual(["bass"]);
    expect(made?.layers_by_role["canvas.screen"]?.map((l) => l.effect.id)).toEqual(["screen"]);
    // A knob no longer reaches for the layers that went
    expect(made?.macros[0]?.targets.map((t) => t.layer)).toEqual(["bass"]);
  });

  it("changes nothing that shows a screen already, and takes its earlier copy again", () => {
    const doc = show();
    putScreen(doc, zone(), "canvas.screen", ids());
    putScreen(doc, zone(), "canvas.screen", ids());
    expect(doc.scenes).toHaveLength(2);
    doc.active.tv = "music";
    putScreen(doc, zone(), "canvas.screen", ids());
    expect(doc.scenes).toHaveLength(2);
    expect(doc.active.tv).toBe("new2");
  });

  it("works for a zone without a scene", () => {
    const doc = { active: {}, scenes: [] } as unknown as ShowDocument;
    putScreen(doc, zone(), "canvas.screen", ids());
    expect(doc.active).toEqual({ tv: "new2" });
  });
});

describe("captureView", () => {
  const view = (screen: ScreenStatus) => captureView(live(screen), LOCAL, "one");

  it("goes on only once the chosen screen is captured", () => {
    expect(view(status())).toMatchObject({ label: "Capturing", ready: true });
    expect(view(status({ screen: "two" }))).toMatchObject({ label: "Starting", ready: false });
    for (const state of ["off", "starting", "waiting_consent", "paused", "error", "unavailable"] as const) {
      expect(view(status({ state })).ready, state).toBe(false);
    }
  });

  it("says where to answer the operating system", () => {
    expect(view(status({ state: "waiting_consent" })).text).toMatch(
      /^The desktop of the computer FOLO runs on is asking/,
    );
    const desk = { id: "local", name: "Desk PC", local: false };
    expect(captureView(live(status({ state: "waiting_consent" })), desk, "one").text).toMatch(
      /^The desktop of Desk PC/,
    );
  });

  it("claims at the end only what is known", () => {
    const at = { source: "Desk PC", zone: "TV", screen: "one" };
    expect(outcome(view(status()), at)).toBe("TV follows the screen of Desk PC.");
    expect(outcome(view(status({ state: "error", message: "declined" })), at)).toMatch(
      /is set up to follow.* declined$/,
    );
    expect(outcome(view(status()), { ...at, screen: "" })).toMatch(/^No screen is switched on/);
    expect(outcome(view(status()), { ...at, zone: undefined })).toMatch(/^No zone shows/);
    expect(captureView(live(status({ state: "off" })), LOCAL, "").text).toMatch(/^No screen is switched on/);
  });

  it("passes the reason on", () => {
    expect(view(status({ state: "unavailable", message: "no user session" })).text).toBe("no user session");
    expect(view(status({ state: "error", message: "GPU lost" })).text).toBe("GPU lost");
    // Only an error stays until it is asked for anew; the others go on by themselves
    expect(view(status({ state: "error" })).ended).toBe(true);
    for (const state of ["paused", "unavailable", "starting"] as const) {
      expect(view(status({ state })).ended, state).toBeUndefined();
    }
  });

  it("links only to Windows' settings", () => {
    const refused = { state: "paused", message: "denied" } as const;
    const uri = "ms-settings:privacy-graphicscaptureprogrammatic";
    expect(view(status({ ...refused, settings_uri: uri })).settings).toBe(uri);
    const other = view(status({ ...refused, settings_uri: "https://example.org" }));
    expect([other.settings, other.text]).toEqual([undefined, "denied"]);
  });

  it("doesn't hold up a source that reports nothing here", () => {
    expect(captureView(null, LOCAL, "one").ready).toBe(false);
    expect(captureView(live(), LOCAL, "one").ready).toBe(false);
    expect(captureView(live(), { id: "local", name: "Desk PC", local: false }, "one").ready).toBe(true);
  });
});

describe("the bars", () => {
  it("are told in words", () => {
    expect(barsText({ top: 0, bottom: 0, left: 0, right: 0 })).toBe("No black bars");
    expect(barsText({ top: 0.12, bottom: 0.12, left: 0, right: 0 })).toBe("Black bars: 12% at the top and bottom");
    expect(barsText({ top: 0.1, bottom: 0, left: 0.05, right: 0.05 })).toBe(
      "Black bars: 10% at the top, 5% at the left and right",
    );
  });

  it("leave the picture between them", () => {
    expect(picture({ top: 0.25, bottom: 0.25, left: 0, right: 0 })).toEqual({
      left: 0,
      top: 0.25,
      width: 1,
      height: 0.5,
    });
    // Never less than nothing
    expect(picture({ top: 1, bottom: 1, left: 0, right: 0 }).height).toBe(0);
  });
});

describe("zoneNotice", () => {
  const shown = () => {
    const doc = show();
    putScreen(doc, zone(), "canvas.screen", ids());
    return doc;
  };

  it("tells of protected content, and of the setting that refuses capture", () => {
    expect(zoneNotice(zone(), shown(), live(status()))).toBeUndefined();
    expect(zoneNotice(zone(), shown(), live(status({ protected: true })))).toEqual({
      kind: "protected",
      source: "local",
    });
    const refused = status({ state: "paused", settings_uri: "ms-settings:privacy" });
    expect(zoneNotice(zone(), shown(), live(refused))).toEqual({
      kind: "refused",
      source: "local",
      settings: "ms-settings:privacy",
    });
  });

  it("is only for a zone that is on and shows the screen", () => {
    const covered = live(status({ protected: true }));
    expect(zoneNotice(zone(), show(), covered)).toBeUndefined();
    expect(zoneNotice(zone({ active: false }), shown(), covered)).toBeUndefined();
    expect(zoneNotice(zone(), shown(), null)).toBeUndefined();
  });

  it("is about the source that drives the surface", () => {
    const both = live(status({ protected: true }));
    both.sources.desk = { state: "connected" };
    const behind = zone({ surfaces: [surface("panel", "canvas.screen", ["desk", "local"])] });
    expect(zoneNotice(behind, shown(), both)).toBeUndefined();
    both.sources.desk = { state: "offline" };
    expect(zoneNotice(behind, shown(), both)?.source).toBe("local");
  });
});

it("links to Windows' settings only on the computer they are of", () => {
  const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
  expect(opensSettings(windows, "127.0.0.1")).toBe(true);
  expect(opensSettings(windows, "folo.local")).toBe(false);
  expect(opensSettings("Mozilla/5.0 (Linux; Android 14; Pixel 7)", "localhost")).toBe(false);
});
