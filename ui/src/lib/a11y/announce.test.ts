import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { connectionSaid, createAnnouncer, saveSaid, SETTLE_MS } from "./announce";

describe("a live region", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("says a text once it has settled, not each one of a stream", () => {
    const said: string[] = [];
    const region = createAnnouncer((text) => said.push(text));
    for (let i = 0; i < 100; i++) {
      region.hear(`${i} dB`);
      vi.advanceTimersByTime(33);
    }
    expect(said).toEqual([]);
    vi.advanceTimersByTime(SETTLE_MS);
    expect(said).toEqual(["99 dB"]);
  });

  it("says neither what it started with nor a change that came straight back", () => {
    const said: string[] = [];
    const region = createAnnouncer((text) => said.push(text), "Output on");
    region.hear("Output on");
    region.hear("Output off");
    vi.advanceTimersByTime(SETTLE_MS - 1);
    region.hear("Output on");
    vi.advanceTimersByTime(SETTLE_MS * 2);
    expect(said).toEqual([]);
    region.hear("Output off");
    vi.advanceTimersByTime(SETTLE_MS);
    expect(said).toEqual(["Output off"]);
  });

  it("says nothing once stopped", () => {
    const said: string[] = [];
    const region = createAnnouncer((text) => said.push(text));
    region.hear("gone");
    region.stop();
    vi.advanceTimersByTime(SETTLE_MS * 2);
    expect(said).toEqual([]);
  });
});

describe("what is said of the page's state", () => {
  const run = (say: (last: string, state: string) => string, first: string, states: string[]): string[] => {
    let last = first;
    return states.map((state) => (last = say(last, state)));
  };

  it("is the connection lost and back, not a hidden page's pause", () => {
    expect(run(connectionSaid, "Online", ["connecting", "online", "paused", "connecting", "online"])).toEqual(
      Array(5).fill("Online"),
    );
    expect(run(connectionSaid, "Online", ["offline", "connecting", "online"])).toEqual([
      "Offline",
      "Offline",
      "Online",
    ]);
  });

  it("is a failed save and its recovery, not each edit", () => {
    expect(run(saveSaid, "Changes saved", ["unsaved", "saved"])).toEqual(["Changes saved", "Changes saved"]);
    expect(run(saveSaid, "Changes saved", ["failed", "unsaved", "saved"])).toEqual([
      "Save failed",
      "Save failed",
      "Changes saved",
    ]);
  });
});
