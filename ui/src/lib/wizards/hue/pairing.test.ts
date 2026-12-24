import { describe, expect, it } from "vitest";

import type { ProviderInstance } from "../../api/types";
import { mockNode, type Answer } from "../../devices/mock-node";
import {
  bridgesFound,
  createPairing,
  grouped,
  KEPT_MS,
  POLL_MS,
  probe,
  proves,
  useBridge,
  type PairingState,
} from "./pairing";
import { askTakeOver, readAreas, readAreasSoon, takeOver } from "./usage";

const PRINT = "ab".repeat(32);
const PAIR = "POST /providers/h1/hue/pair";
const waiting = (left: number) => ({
  state: "waiting",
  message: "Press the link button on the bridge",
  seconds_left: left,
});
const unsigned = {
  state: "failed",
  message: "the bridge's certificate isn't signed by Signify",
  certificate_sha256: PRINT,
};

const bridge = {
  id: "h1",
  kind: "hue",
  name: "Hue",
  enabled: true,
  rate_hz: 40,
  settings: { kind: "hue", bridge_id: "001788FFFE000001", address: "bridge.test", streaming_mode: "managed" },
  output: "element",
} satisfies ProviderInstance;

/** A pairing against scripted answers, on a clock that only sleeping moves. */
function setup(answers: Answer[]) {
  const left = [...answers];
  const node = mockNode({ [PAIR]: (sent) => (left.length > 1 ? left.shift() : left[0])?.(sent) });
  const states: PairingState[] = [];
  const slept: number[] = [];
  let time = 0;
  const clock = {
    now: () => time,
    sleep: async (ms: number) => {
      slept.push(ms);
      time += ms;
    },
  };
  const pairing = createPairing(node.client, (state) => states.push(state), clock);
  return { pairing, states, slept, bodies: () => node.sent.map((s) => s.body), last: () => states.at(-1) };
}

describe("which bridge", () => {
  it("asks a typed address, and nothing more", async () => {
    const claim = { bridge_id: "001788fffe000001", name: "Hue", model: "BSB002", address: "b.test", signed: true };
    const node = mockNode({ "POST /providers/hue/probe": () => claim });
    expect(await probe(node.client, " b.test ")).toEqual(claim);
    await probe(node.client, "https://b.test/");
    expect(node.sent.map((s) => s.body)).toEqual([{ address: "b.test" }, { address: "b.test" }]);
  });

  it("offers only the bridges of a discovery", () => {
    const found = [
      { kind: "wled", id: "w", name: "Strip", address: "w.test" },
      { kind: "hue", id: "b", name: "Bridge", address: "b.test" },
    ] as const;
    expect(bridgesFound(found)).toEqual([{ id: "b", name: "Bridge", address: "b.test" }]);
  });

  it("adds an instance once, and leaves a known one where it is", async () => {
    const node = mockNode({
      "POST /providers": () => Response.json({ ...bridge, id: "new" }, { status: 201 }),
      "PUT /providers/h1": () => bridge,
    });
    const found = { id: "001788fffe000001", name: "Hue", address: "bridge.test" };
    expect(await useBridge(node.client, [], found)).toEqual({ id: "new", address: "" });
    expect(node.sent[0]?.body).toMatchObject({
      kind: "hue",
      settings: { bridge_id: found.id, address: "bridge.test" },
    });
    expect(await useBridge(node.client, [bridge], found)).toEqual({ id: "h1", address: "" });
    expect(node.sent).toHaveLength(1);
    // At another address: nothing is stored, pairing is asked for there
    const moved = await useBridge(node.client, [bridge], { ...found, address: "moved.test" });
    expect(moved).toEqual({ id: "h1", address: "moved.test" });
    expect(node.sent).toHaveLength(1);
    // One added without an id gets it, and no second instance
    const bare = { ...bridge, settings: { ...bridge.settings, bridge_id: "" } };
    expect(await useBridge(node.client, [bare], found)).toEqual({ id: "h1", address: "" });
    expect(node.sent[1]?.body).toEqual({ ...bridge, settings: { ...bridge.settings, bridge_id: found.id } });
  });
});

describe("pairing", () => {
  it("counts down until the button is pressed", async () => {
    const { pairing, states, slept, bodies } = setup([
      () => waiting(30),
      () => waiting(29),
      () => ({ state: "paired", message: "Paired" }),
    ]);
    await pairing.start("h1");
    expect(states.map((s) => [s.phase, s.seconds])).toEqual([
      ["asking", null],
      ["button", 30],
      ["button", 29],
      ["paired", null],
    ]);
    expect(slept).toEqual([POLL_MS, POLL_MS]);
    expect(bodies()).toEqual([{}, {}, {}]);
  });

  it("asks about an unsigned certificate, and sends the confirmed one once", async () => {
    const { pairing, last, slept, bodies } = setup([
      () => unsigned,
      () => waiting(30),
      () => waiting(29),
      () => ({ state: "paired", message: "Paired" }),
    ]);
    await pairing.start("h1");
    expect(last()).toMatchObject({ phase: "certificate", fingerprint: PRINT });
    await pairing.confirm("h1", PRINT);
    expect(last()?.phase).toBe("paired");
    // With it, a request after the result would start another pairing
    expect(bodies()).toEqual([{}, { certificate_sha256: PRINT }, {}, {}]);
    // A confirmation doesn't wait for the last result to go
    expect(slept).toEqual([POLL_MS, POLL_MS]);
  });

  it("tells a certificate that changed from a first one", async () => {
    const first = setup([() => ({ ...unsigned, certificate_changed: false })]);
    await first.pairing.start("h1");
    expect(first.last()).toMatchObject({ phase: "certificate", changed: false });
    const later = setup([() => ({ ...unsigned, certificate_changed: true })]);
    await later.pairing.start("h1");
    expect(later.last()).toMatchObject({ phase: "certificate", changed: true });
  });

  it("takes only the end of this fingerprint as a comparison", () => {
    const print = `${"ab".repeat(30)}12cd`;
    expect(proves(" 12CD ", print)).toBe(true);
    for (const typed of ["", "cd", "abab", print]) expect(proves(typed, print)).toBe(false);
    expect(proves("", "")).toBe(false);
  });

  it("doesn't start another pairing when the answer to the confirmation is lost", async () => {
    const lost = (): never => {
      throw new TypeError("offline");
    };
    const paired = { state: "paired", message: "Paired" };
    const arrived = setup([lost, () => paired]);
    await arrived.pairing.confirm("h1", PRINT);
    expect(arrived.bodies()).toEqual([{ certificate_sha256: PRINT }, {}]);
    const missed = setup([lost, () => unsigned, () => paired]);
    await missed.pairing.confirm("h1", PRINT);
    expect(missed.bodies()).toEqual([{ certificate_sha256: PRINT }, {}, { certificate_sha256: PRINT }]);
    expect(missed.last()?.phase).toBe("paired");
  });

  it("knows the kept result of a wizard that was closed", async () => {
    const node = mockNode({ [PAIR]: () => ({ state: "timeout", message: "" }) });
    const slept: number[] = [];
    const clock = { now: () => 0, sleep: async (ms: number) => void slept.push(ms) };
    await createPairing(node.client, () => undefined, clock).start("h1");
    await createPairing(node.client, () => undefined, clock).start("h1");
    expect(slept).toEqual([KEPT_MS]);
  });

  it("reads the node's fields and not its words", async () => {
    const words = setup([() => ({ state: "failed", message: `certificate_sha256 ${PRINT} (9 s left)` })]);
    await words.pairing.start("h1");
    expect(words.last()?.phase).toBe("failed");
    expect(grouped("abcdef")).toBe("abcd ef");
  });

  it("pairs at another address in every request, and confirms its certificate there", async () => {
    const { pairing, bodies } = setup([() => unsigned, () => waiting(30), () => ({ state: "paired", message: "" })]);
    await pairing.start("h1", "moved.test");
    await pairing.confirm("h1", PRINT, "moved.test");
    const address = "moved.test";
    expect(bodies()).toEqual([{ address }, { address, certificate_sha256: PRINT }, { address }]);
  });

  it("doesn't ask twice about the same certificate, but does about another", async () => {
    const same = setup([() => unsigned]);
    await same.pairing.confirm("h1", PRINT);
    expect(same.last()?.phase).toBe("failed");
    const other = setup([() => unsigned]);
    await other.pairing.confirm("h1", "cd".repeat(32));
    expect(other.last()).toMatchObject({ phase: "certificate", fingerprint: PRINT });
  });

  it("tries again only once the node has let go of the last result", async () => {
    const { pairing, states, slept, last } = setup([
      () => ({ state: "timeout", message: "The link button wasn't pressed in time" }),
      () => ({ state: "paired", message: "Paired" }),
    ]);
    await pairing.start("h1");
    expect(last()?.phase).toBe("timeout");
    await pairing.start("h1");
    expect(slept).toEqual([KEPT_MS]);
    expect(states[2]).toMatchObject({ phase: "asking", message: expect.stringContaining("few seconds") });
    expect(last()?.phase).toBe("paired");
  });

  it("goes on after a request that got no answer, but not for ever", async () => {
    const lost = (): never => {
      throw new TypeError("offline");
    };
    const once = setup([() => waiting(30), lost, () => ({ state: "paired", message: "Paired" })]);
    await once.pairing.start("h1");
    expect(once.last()?.phase).toBe("paired");
    const always = setup([lost]);
    await always.pairing.start("h1");
    expect(always.last()).toMatchObject({ phase: "failed", message: "offline" });
    expect(always.bodies()).toHaveLength(5);
  });

  it("shows the node's refusal", async () => {
    const refusal = { error: { code: "provider_disabled", message: "the controller is dormant in the source role" } };
    const { pairing, last } = setup([() => Response.json(refusal, { status: 409 })]);
    await pairing.start("h1");
    expect(last()).toMatchObject({ phase: "failed", message: refusal.error.message });
  });

  it("says nothing more once it is left", async () => {
    const { pairing, states } = setup([() => (pairing.stop(), waiting(30))]);
    await pairing.start("h1");
    expect(states.map((s) => s.phase)).toEqual(["asking"]);
  });
});

describe("another app's stream", () => {
  const areas = {
    areas: [
      { id: "a1", name: "TV", lights: ["Lamp", "Strip"], in_use_by_another_app: true },
      { id: "a2", name: "Desk", lights: [], in_use_by_another_app: false },
    ],
  };

  it("is read from the areas, and stopped only by taking over", async () => {
    const node = mockNode({
      "GET /providers/h1/admin/entertainment": () => areas,
      "GET /providers/h1/admin/entertainment_take_over": () => ({ would: "Stops the stream of another app" }),
      "POST /providers/h1/admin/entertainment_take_over": () => ({ stopped: [{ id: "a1", name: "TV" }] }),
    });
    expect((await readAreas(node.client, "h1")).map((a) => [a.name, a.taken])).toEqual([
      ["TV", true],
      ["Desk", false],
    ]);
    expect(await askTakeOver(node.client, "h1")).toBe("Stops the stream of another app");
    expect(node.sent.every((s) => s.method === "GET")).toBe(true);
    await takeOver(node.client, "h1");
    expect(node.sent.at(-1)?.method).toBe("POST");
  });

  it("waits for a bridge just paired, and tells any other refusal at once", async () => {
    const refuse = (code: string) => Response.json({ error: { code, message: code } }, { status: 502 });
    const clock = { now: () => 0, sleep: async () => undefined };
    let tries = 0;
    const slow = mockNode({
      "GET /providers/h1/admin/entertainment": () => (++tries < 3 ? refuse("provider_error") : areas),
    });
    expect(await readAreasSoon(slow.client, "h1", 6, clock)).toHaveLength(2);
    expect(tries).toBe(3);
    const off = mockNode({ "GET /providers/h1/admin/entertainment": () => refuse("provider_disabled") });
    await expect(readAreasSoon(off.client, "h1", 6, clock)).rejects.toThrow("provider_disabled");
    expect(off.sent).toHaveLength(1);
  });
});
