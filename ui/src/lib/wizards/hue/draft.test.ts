import { beforeEach, describe, expect, it, vi } from "vitest";

import * as wizard from "../wizard";
import { keepPairing, pairingDraft, startPairing } from "./draft";

const bridge = { id: "001788fffe000001", name: "Living room bridge", address: "bridge.test" };
const started = () => !!wizard.load("pair-hue", wizard.START).at;

beforeEach(() => {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => kept.set(key, value),
  });
});

describe("the pairing task's place", () => {
  it("is nothing before a bridge is chosen", () => {
    expect(pairingDraft()).toEqual({ instance: "" });
    expect(started()).toBe(false);
  });

  it("holds the bridge it was opened for, and forgets an earlier one", () => {
    keepPairing("h1");
    startPairing({ instance: "", bridge });
    expect(pairingDraft()).toEqual({ instance: "", bridge });
    expect(started()).toBe(false);
  });

  it("goes on with the instance once there is one, and starts over without", () => {
    startPairing({ instance: "", bridge });
    keepPairing("h1");
    expect(pairingDraft()).toEqual({ instance: "h1" });
    expect(started()).toBe(true);
    keepPairing("");
    expect(pairingDraft()).toEqual({ instance: "" });
    expect(started()).toBe(false);
  });
});
