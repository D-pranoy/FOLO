import { afterEach, describe, expect, it, vi } from "vitest";

import {
  answered,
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
  type Sources,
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

const sources = (ids: string[] = [], linked: string[] = []): Sources => ({
  ids: new Set(ids),
  linked: (id) => linked.includes(id),
});
const none = sources();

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

  it("ends a request whose code changed, and never shows the new one in its place", () => {
    const first = follow([], [request("a")], none);
    const next = follow(first, [request("a", { verification_code: "999999" })], none);
    expect(next.map((s) => [s.request.verification_code, isOver(s)])).toEqual([["012345", true]]);
  });

  it("never opens an ended request again", () => {
    const ended = follow(follow([], [request("a")], none), [], none);
    expect(follow(ended, [request("a")], none).map(isOver)).toEqual([true]);
  });
});

describe("how a request ended", () => {
  /** What the screen says after each answer of the node: its requests, its sources, those linked. */
  const says = (...answers: [requests: JoinRequest[], sources?: string[], linked?: string[]][]): string[] => {
    let shown: Shown[] = [];
    return answers.map(([requests, ids, linked]) => {
      shown = follow(shown, requests, sources(ids, linked));
      const [first] = shown;
      return first && isOver(first) ? outcome(first) : "open";
    });
  };
  const LOOKING = "The request ended. Looking for the result…";
  const NOT_PAIRED = "The request ended, and this computer is not among the paired sources.";

  it.each([
    ["the admin first", [request("a", { approved: true })]],
    ["the source first", [request("a", { confirmed: true })]],
    ["both between two answers", [request("a")]],
  ])("is paired when the node lists the source: %s", (_, last) => {
    expect(says([[request("a")]], [last], [[], ["node-a"]])).toEqual(["open", "open", "Paired."]);
    // Its document is late, by however much
    expect(says([last], [[]], [[]], [[]], [[], ["node-a"]])).toEqual(["open", LOOKING, LOOKING, NOT_PAIRED, "Paired."]);
  });

  it("is paired for a page opened halfway", () => {
    expect(says([[request("a", { approved: true })]], [[], ["node-a"]])).toEqual(["open", "Paired."]);
    expect(says([[request("a", { confirmed: true })]], [[], ["node-a"]])).toEqual(["open", "Paired."]);
  });

  it("isn't paired by an approval alone", () => {
    expect(says([[request("a", { approved: true })]], [[]], [[]], [[]]).at(-1)).toBe(NOT_PAIRED);
  });

  it("asks more of a source that was in the list before: a new link", () => {
    const a = ["node-a"];
    const before = "The request ended. This source was paired before, and has not linked again since.";
    expect(says([[request("a")], a], [[], a], [[], a], [[], a], [[], a, a])).toEqual([
      "open",
      LOOKING,
      LOOKING,
      before,
      "Paired.",
    ]);
    // Its old link, not ended yet, is no new one
    expect(says([[request("a")], a, a], [[], a, a], [[], a, a], [[], a, a]).at(-1)).toBe(before);
  });

  it("takes a pairing back that the node couldn't save", () => {
    expect(says([[request("a")]], [[], ["node-a"]], [[]], [[]])).toEqual(["open", "Paired.", LOOKING, NOT_PAIRED]);
    // But a source that only lost its link stays paired
    const a = ["node-a"];
    expect(says([[request("a")], a], [[], a, a], [[], a]).slice(1)).toEqual(["Paired.", "Paired."]);
  });

  it("takes no link for new because the live channel was down", () => {
    const down: Sources = { ids: new Set(["node-a"]), linked: () => undefined };
    const shown = follow(follow([], [request("a")], down), [], sources(["node-a"], ["node-a"]));
    expect(shown.map((each) => each.paired)).toEqual([false]);
  });

  it("notes this screen's answer, also once the request is off the list", () => {
    const gone = follow(follow([], [request("a", { confirmed: true })], none), [], none);
    expect(answered(gone, "a", "approved")[0]?.approved).toBe(true);
    const rejected = follow(answered(gone, "a", "rejected"), [], sources(["node-a"]));
    expect(rejected.map(outcome)).toEqual(["Rejected. Nothing was paired."]);
    expect(rejected.some(settling)).toBe(false);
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
  });

  it("never swaps the code on screen for another", () => {
    const next = followAsked(asked("pending", "012345"), asked("pending", "999999"));
    expect(next).toMatchObject({ state: "failed", controller: { name: "TV" } });
    expect(next?.verification_code).toBeUndefined();
    expect(isOpen(next)).toBe(false);
  });

  it("ends on any answer about another request, and stays ended", () => {
    const other = { ...asked("connecting"), controller: { id: "d", name: "TV" } };
    // Cancelled and asked again in another window: first there is no code yet
    for (const [shown, read] of [
      [asked("pending", "111111"), asked("connecting")],
      [asked("confirmed", "111111"), asked("connecting")],
      [asked("confirmed", "111111"), asked("pending", "111111")],
      [asked("pending", "111111"), { ...asked("connected"), controller: other.controller }],
      [asked("connecting"), other],
    ] as const) {
      const ended = followAsked(shown, read);
      expect(ended).toMatchObject({ state: "failed", controller: shown.controller });
      expect(ended?.verification_code).toBeUndefined();
      // The other one doesn't slip in with the next answers
      for (const next of [read, asked("pending", "222222"), asked("connected"), null]) {
        expect(followAsked(ended, next)).toBe(ended);
      }
    }
    // Cleared away by a person
    expect(followAsked(null, asked("pending", "222222"))?.verification_code).toBe("222222");
  });

  it("claims to know how a request ended only when the node said it", () => {
    expect(followAsked(asked("pending", "111111"), asked("connecting"))?.unknown).toBe(true);
    expect(followAsked(asked("pending", "111111"), null)?.unknown).toBe(true);
    expect(followAsked(asked("pending", "111111"), asked("failed"))?.unknown).toBeUndefined();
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

  it("rests without a timer until it is asked", async () => {
    vi.useFakeTimers();
    let runs = 0;
    let wait: number | null = null;
    const reader = repeat(
      () => Promise.resolve(void runs++),
      () => wait,
    );
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(0);
    wait = 100;
    reader.now();
    await vi.advanceTimersByTimeAsync(100);
    expect(runs).toBe(3);
    reader.stop();
  });

  it("does what it left out while hidden, although it rests", async () => {
    vi.useFakeTimers();
    const page = { hidden: true };
    vi.stubGlobal("document", page);
    let runs = 0;
    const reader = repeat(
      () => Promise.resolve(void runs++),
      () => null,
    );
    await vi.advanceTimersByTimeAsync(6000);
    expect(runs).toBe(0);
    page.hidden = false;
    await vi.advanceTimersByTimeAsync(5000);
    expect(runs).toBe(1);
    expect(vi.getTimerCount()).toBe(0);
    reader.stop();
    vi.unstubAllGlobals();
  });
});
