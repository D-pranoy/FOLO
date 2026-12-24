import { describe, expect, it } from "vitest";

import type { LiveStatus, Zone } from "../api/types";
import { audioPill, fpsLabel, outputPill } from "./pills";

type Input = NonNullable<LiveStatus["sources"][string]["input"]>;
const input = (change: Partial<Input> = {}) =>
  ({ state: "ok", label: "Speakers", packets_per_s: 99.6, ...change }) as Input;

const zone = (instances: string[], active = true) =>
  ({ active, targets: instances.map((instance) => ({ provider: { instance } })) }) as unknown as Zone;
const status = (providers: LiveStatus["providers"]): LiveStatus => ({ sources: {}, zones: {}, providers });

describe("the status pills", () => {
  it("name the audio device, or say why there is none", () => {
    expect(audioPill(false, undefined)).toEqual({ label: "Offline", status: "err" });
    expect(audioPill(true, undefined)).toEqual({ label: "No audio", status: "warn" });
    expect(audioPill(true, input())).toEqual({ label: "Speakers", status: "ok" });
    expect(audioPill(true, input({ state: "waiting", message: "Waiting for Player" })).label).toBe(
      "Waiting for Player",
    );
    expect(audioPill(true, input({ state: "error" })).label).toBe("No audio");
  });

  it("say what is wrong with the output, whatever the provider", () => {
    const good = { state: "connected" } as const;
    expect(outputPill(zone(["a"], false), status({ a: good })).label).toBe("Output off");
    expect(outputPill(zone([]), status({})).status).toBe("warn");
    expect(outputPill(zone(["a", "b"]), status({ a: good, b: good }))).toEqual({ label: "Output on", status: "ok" });
    expect(outputPill(zone(["a", "b"]), status({ a: good, b: { state: "error", message: "Refused" } }))).toEqual({
      label: "Refused",
      status: "err",
    });
    expect(outputPill(zone(["a"]), status({ a: { state: "disconnected" } })).label).toBe("A provider is disconnected");
    // Another zone's provider is not this one's trouble
    expect(outputPill(zone(["a"]), status({ a: good, c: { state: "error" } })).status).toBe("ok");
  });

  it("show the frame rate, and a dash without one", () => {
    expect(fpsLabel(true, input())).toBe("100 fps");
    expect(fpsLabel(true, input({ packets_per_s: 0 }))).toBe("0 fps");
    expect(fpsLabel(true, undefined)).toBe("– fps");
    expect(fpsLabel(false, input())).toBe("– fps");
    // A screen drives the engine while it is silent
    const screen = (state: string) => ({ state, fps: 29.7 }) as never;
    expect(fpsLabel(true, input({ packets_per_s: 0 }), screen("capturing"))).toBe("30 fps");
    expect(fpsLabel(true, input(), screen("capturing"))).toBe("100 fps");
    expect(fpsLabel(true, input({ packets_per_s: 0 }), screen("paused"))).toBe("0 fps");
  });
});
