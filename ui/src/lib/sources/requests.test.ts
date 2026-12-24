import { afterEach, describe, expect, it, vi } from "vitest";

import {
  follow,
  followAsked,
  isKey,
  isOpen,
  isOver,
  outcome,
  repeat,
  settling,
  timeLeft,
  type Asked,
  type JoinRequest,
  type Shown,
} from "./requests";

const request = (id: string, change: Partial<JoinRequest> = {}): JoinRequest => ({
  id,
  node: { id: `node-${id}`, name: id, version: "1", platform: "test" },
  verification_code: "012345",
  expires: 600,
  confirmed: false,
  approved: false,
  ...change,
});

const none = (): boolean => false;

describe("the controller's list", () => {
  it("keeps the place of a request that ended, and adds new ones at the end", () => {
    const first = follow([], [request("a"), request("b")], none);
    const next = follow(first, [request("c"), request("b", { confirmed: true })], none);
    expect(next.map((s) => [s.request.id, isOver(s), s.request.confirmed])).toEqual([
      ["a", true, false],
      ["b", false, true],
      ["c", false, false],
    ]);
  });

  it("never opens an ended request again", () => {
    const ended = follow(follow([], [request("a")], none), [], none);
    expect(follow(ended, [request("a")], none).map(isOver)).toEqual([true]);
  });

  it("says what became of a request", () => {
    const end = (change: Partial<JoinRequest>, answers = 1) => {
      let shown = follow([], [request("a", change)], none);
      for (let i = 0; i < answers; i++) shown = follow(shown, [], none);
      return shown[0] as Shown;
    };
    expect(outcome(end({ approved: true }), true)).toBe("Paired.");
    // It leaves the list just before the source is paired
    expect(settling(end({ approved: true }))).toBe(true);
    expect(outcome(end({ approved: true }), false)).toBe("Finishing…");
    expect(outcome(end({ approved: true }, 2), false)).toContain("Nothing was paired");
    // In the list for another reason: nobody approved this one
    expect(outcome(end({}), true)).toContain("Nothing was paired");
    expect(outcome({ ...end({ approved: true }), rejected: true }, true)).toContain("Rejected");
  });

  it("remembers whether the source was paired before it asked", () => {
    const [a, b] = follow([], [request("a"), request("b")], (id) => id === "node-b");
    expect([a?.known, b?.known]).toEqual([false, true]);
  });
});

describe("the source's request", () => {
  const asked = (state: Asked["state"], code?: string): Asked => ({
    controller: { id: "c", name: "TV" },
    state,
    ...(code ? { verification_code: code, expires: 600 } : {}),
  });

  it("follows the node", () => {
    expect(followAsked(null, null)).toBeNull();
    expect(followAsked(asked("connecting"), asked("pending", "012345"))?.verification_code).toBe("012345");
    expect(followAsked(asked("pending", "012345"), asked("confirmed", "012345"))?.state).toBe("confirmed");
    expect(followAsked(asked("confirmed", "012345"), asked("connected"))?.state).toBe("connected");
    expect(followAsked(asked("failed"), null)).toBeNull();
  });

  it("never swaps the code on screen for another", () => {
    const next = followAsked(asked("pending", "012345"), asked("pending", "999999"));
    expect(next).toMatchObject({ state: "failed", controller: { name: "TV" } });
    expect(next?.verification_code).toBeUndefined();
    expect(isOpen(next)).toBe(false);
  });

  it("says so when the request is gone", () => {
    expect(followAsked(asked("pending", "012345"), null)?.message).toContain("cancelled");
  });
});

it("takes only keys of 32 bytes", () => {
  const key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
  expect(isKey(key)).toBe(true);
  expect([key.slice(1), `${key}A`, `${key.slice(0, -1)}9`, `${key}=`, ""].some(isKey)).toBe(false);
});

it("tells the time left, whatever the other clock says", () => {
  expect(timeLeft(600, 0)).toBe("10 minutes left");
  expect(timeLeft(5000, 0)).toBe("10 minutes left");
  expect(timeLeft(60, 0)).toBe("1 minute left");
  expect(timeLeft(59, 0)).toBe("less than a minute left");
  expect(timeLeft(0, 5000)).toBe("less than a minute left");
});

describe("repeat", () => {
  afterEach(() => vi.useRealTimers());

  it("waits after each run, runs once more when asked meanwhile, and stops", async () => {
    vi.useFakeTimers();
    let runs = 0;
    let done = (): void => undefined;
    const reader = repeat(
      () => new Promise<void>((resolve) => ((done = resolve), runs++)),
      () => 100,
    );
    expect(runs).toBe(1);
    reader.now();
    reader.now();
    expect(runs).toBe(1);
    done();
    await vi.advanceTimersByTimeAsync(0);
    expect(runs).toBe(2);
    done();
    await vi.advanceTimersByTimeAsync(99);
    expect(runs).toBe(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(runs).toBe(3);
    reader.stop();
    done();
    await vi.advanceTimersByTimeAsync(1000);
    expect(runs).toBe(3);
  });
});
