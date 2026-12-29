import { describe, expect, it } from "vitest";

import { sourceGroups, sourceValue, withSource, type AudioSettings, type InputList } from "./audio-source";

const audio: AudioSettings = { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false };
const list: InputList = {
  default_output: "Speakers",
  outputs: [{ name: "Speakers" }],
  inputs: [{ name: "Mic" }],
  apps: [{ exe: "player.exe", name: "Player", active: true, peak: 0 }],
  screens: [],
  media: true,
};

describe("the Listen to list", () => {
  it("writes an output, an input or an app", () => {
    for (const value of ["out:Speakers", "in:Mic", "only:player.exe", "except:player.exe"]) {
      expect(sourceValue(withSource(audio, value))).toBe(value);
    }
    expect(withSource(withSource(audio, "only:player.exe"), "out:default")).toEqual(audio);
  });

  it("keeps what is saved while it is away", () => {
    const [first] = sourceGroups(list, { ...audio, app: "game.exe", app_mode: "except" });
    expect(first?.options).toEqual([["except:game.exe", "Everything except game · not running"]]);
    expect(sourceGroups(null, { ...audio, device: "in:Line" })[0]?.options[0]?.[1]).toBe("Line · not connected");
    expect(sourceGroups(list, audio)).toHaveLength(4);
  });

  it("offers one choice for two devices of one name", () => {
    const twice = { ...list, outputs: [{ name: "Monitor" }, { name: "Monitor" }] };
    expect(sourceGroups(twice, audio)[0]?.options.map(([value]) => value)).toEqual(["out:default", "out:Monitor"]);
  });
});
