import { describe, expect, it } from "vitest";

import type { ProviderInstance, Zone } from "../../api/types";
import { mockNode, type Answer as Reply } from "../../devices/mock-node";
import {
  bridgesFor,
  changesOf,
  conflictTitle,
  createSync,
  heldBy,
  readAnswer,
  sideText,
  usedBy,
  type HueSync,
  type SyncState,
} from "./sync";

type Target = Zone["targets"][number];

const point = (id: string, name: string, x = 0, instance = "h1"): Target =>
  ({
    id,
    name,
    kind: "point",
    provider: { instance, address: { start: 0, count: 1, channels: [1] } },
    geometry: { kind: "point", position: { x, y: 0, z: 1 } },
  }) as unknown as Target;

const zone = (change: Partial<Zone> = {}): Zone =>
  ({
    id: "z1",
    name: "Lounge",
    type: "music",
    bounds: { x: 4, y: 4, z: 2.5 },
    targets: [point("lamp", "Lamp")],
    hue_sync: { mode: "off", configuration_id: "" },
    ...change,
  }) as unknown as Zone;

const bridge = (id: string, enabled = true): ProviderInstance =>
  ({ id, kind: "hue", name: id, enabled, settings: { kind: "hue" } }) as unknown as ProviderInstance;

const refusal = (status: number, code: string, message: string): Response =>
  Response.json({ error: { code, message } }, { status });
const link = (area: string): HueSync => ({ mode: "two_way", configuration_id: area });
const answer = (change: object = {}) => ({
  applied: false,
  changes_bridge: false,
  configuration_id: "a1",
  zone: zone(),
  lights: ["lamp", "new", "a", "b", "x"],
  base: null,
  conflicts: [],
  ...change,
});

const areas = {
  areas: [
    { id: "a1", name: "TV", lights: ["Lamp"] },
    { id: "a2", name: "Desk", lights: [] },
  ],
};

type Body = Record<string, unknown> & { resolutions?: Record<string, string> };
/** What the bridge answers; a test changes it as the Hue app would. */
interface Fake {
  /** The area as an import into no zone reads it. */
  hue: Zone;
  sync: (body: Body) => unknown;
  /** The write is made and its answer lost, or the node can't be asked. */
  unreachable?: boolean;
  /** A write gets no answer, and the node hasn't got to it yet. */
  late?: boolean;
}

/** The steps of one zone against a node that answers `sync` for everything but reading the area. */
function setup(first: Zone, sync: Fake["sync"], others: Zone[] = [], bridges = ["h1"]) {
  let now = first;
  const fake: Fake = { hue: zone({ name: "TV", type: "screen" }), sync };
  const stored: HueSync[] = [];
  const routes: Record<string, Reply> = {};
  for (const id of bridges) {
    routes[`GET /providers/${id}/admin/entertainment`] = () => areas;
    routes[`POST /providers/${id}/admin/zone_sync`] = (sent) => {
      const body = sent.body as Body;
      if (body.mode === "import" && !body.zone) return answer({ zone: fake.hue });
      if (fake.late && !body.dry_run) throw new TypeError("offline");
      // As the node: what decides the write is seen, and a write names what it was shown
      const { link, if_seen } = body;
      const would = fake.sync({ ...(body.resolutions ? { resolutions: body.resolutions } : {}), dry_run: true });
      const seen = JSON.stringify([now.name, now.targets, fake.hue, would]);
      if (if_seen !== undefined && if_seen !== seen) return refusal(409, "changed", "not as previewed");
      const settled = !(would as { conflicts?: unknown[] }).conflicts?.length;
      if (link && settled) {
        now = { ...now, hue_sync: { configuration_id: "", ...(link as Partial<HueSync>) } as HueSync };
        saved = now.hue_sync;
        stored.push(saved);
      }
      const answered = fake.sync(body);
      return answered instanceof Response ? answered : { ...(answered as object), seen };
    };
  }
  const node = mockNode(routes);
  let state!: SyncState;
  let refuse = false;
  /** What the node has. */
  let saved = first.hue_sync;
  const steps = createSync(
    {
      client: node.client,
      zone: () => now,
      zones: () => [...others, now],
      providers: () => bridges.map((id) => bridge(id)),
      store: async (sync) => {
        now = { ...now, hue_sync: sync };
        if (refuse) throw new Error("the change couldn't be saved");
        saved = sync;
        stored.push(sync);
      },
      stored: async () => {
        if (fake.unreachable) throw new Error("offline");
        return saved;
      },
      run: (action) => action(node.client),
    },
    (next) => (state = next),
  );
  const syncs = () => node.sent.filter((s) => s.method === "POST").map((s) => s.body as Body);
  return {
    steps,
    stored,
    fake,
    syncs,
    writes: () => syncs().filter((b) => b.dry_run !== true),
    state: () => state,
    zone: () => now,
    edit: (z: Zone) => (now = z),
    refuse: (on: boolean) => (refuse = on),
    arrived: (sync: HueSync) => (saved = sync),
  };
}

/** Conflicts on these keys until each has a side, as the node tells them. */
const unsettled =
  (...keys: string[]) =>
  (body: Body) => {
    const conflicts = keys
      .filter((key) => !body.resolutions?.[key])
      .map((key) => ({ key, folo: key === "type" ? "music" : "Lounge", hue: key === "type" ? "screen" : "TV" }));
    const name = body.resolutions?.name === "hue" ? "TV" : "Lounge";
    return answer({ conflicts, zone: zone({ name }), applied: !conflicts.length && body.dry_run !== true });
  };

/** Up to the preview of a two-way sync with the area TV. */
async function previewed(sync: Fake["sync"], others: Zone[] = []) {
  const all = setup(zone(), sync, others);
  await all.steps.begin("two_way");
  all.steps.area("a1");
  await all.steps.preview();
  return all;
}

describe("which bridge and area", () => {
  it("uses the bridge the zone's lights are on", () => {
    expect(bridgesFor(zone(), [bridge("h1"), bridge("h2")]).map((b) => b.id)).toEqual(["h1"]);
    expect(bridgesFor(zone({ targets: [] }), [bridge("h1", false), bridge("h2")]).map((b) => b.id)).toEqual(["h2"]);
  });

  it("knows an area that another linked zone syncs", () => {
    const [first, second] = [zone({ id: "z0", hue_sync: link("a1") }), zone({ hue_sync: link("a1") })];
    expect(usedBy([first, second], second, "a1")?.id).toBe("z0");
    expect(usedBy([first, second], second, "a2")).toBeUndefined();
    // Neither has more right to it, whichever comes first
    expect(heldBy([first, second], second)?.id).toBe("z0");
    expect(heldBy([first, second], first)?.id).toBe("z1");
    const off = zone({ id: "z0", hue_sync: { mode: "off", configuration_id: "a1" } });
    expect(heldBy([off, second], second)).toBeUndefined();
  });
});

describe("what changes", () => {
  it("lists the zone's changes", () => {
    const shelf = point("w", "Shelf", 0, "w1");
    const after = zone({
      name: "TV",
      type: "screen",
      targets: [point("lamp", "Lamp", 1), point("new", "Strip"), shelf],
    });
    const before = zone({ targets: [point("lamp", "Lamp"), point("old", "Old lamp"), shelf] });
    expect(changesOf(before, readAnswer(answer({ zone: after })), "h1", null)).toEqual({
      zone: [
        "Its name becomes “TV”.",
        "Its type becomes TV or screen.",
        "Moves Lamp.",
        "Adds Strip.",
        "Removes Old lamp, with its settings here.",
      ],
      bridge: [],
      area: "",
    });
  });

  it("lists all that an existing Hue area loses and gets", () => {
    const ours = zone({ targets: [point("lamp", "Lamp", 1), point("new", "Strip"), point("w", "Shelf", 0, "w1")] });
    const bounds = { x: 8, y: 8, z: 5 };
    const theirs = zone({
      name: "TV",
      type: "screen",
      targets: [point("lamp", "Lamp"), point("a", "Left"), point("b", "Right")],
    });
    const written = readAnswer(answer({ zone: ours, changes_bridge: true }));
    expect(changesOf(ours, written, "h1", theirs)).toEqual({
      zone: [],
      bridge: [
        "Its name changes from “TV” to “Lounge”.",
        "Its type changes from TV or screen to Music.",
        "Removes Left.",
        "Removes Right.",
        "Moves Lamp.",
        "Adds Strip.",
      ],
      area: "TV",
    });
    // The same place in a room of another size isn't a move
    const far = { ...point("lamp", "Lamp", 2), geometry: { kind: "point", position: { x: 2, y: 0, z: 2 } } } as Target;
    const larger = zone({ name: "Lounge", bounds, targets: [far] });
    const same = readAnswer(answer({ zone: zone({ targets: [point("lamp", "Lamp", 1)] }), changes_bridge: true }));
    expect(changesOf(ours, same, "h1", larger).bridge).toEqual(["Its lights are written again."]);
    // Nor is a light the bridge has forgotten added
    const known = readAnswer(answer({ zone: ours, changes_bridge: true, lights: ["lamp"] }));
    expect(changesOf(ours, known, "h1", theirs).bridge).not.toContain("Adds Strip.");
  });

  it("names a new area and its lights", () => {
    const made = readAnswer(answer({ changes_bridge: true, configuration_id: null }));
    expect(changesOf(zone(), made, "h1", null).bridge).toEqual(["Makes a new Hue area “Lounge” with Lamp."]);
  });

  it("says both sides of a conflict in words", () => {
    const light = { key: "light:lamp", folo: [{ x: 0.5, y: -0.5, z: 0 }], hue: null };
    expect(conflictTitle(light, zone(), {})).toBe("Lamp");
    expect(conflictTitle({ ...light, key: "light:far" }, zone(), { far: "Far lamp" })).toBe("Far lamp");
    expect(sideText(light, "folo", zone())).toBe("1.0 m right, 1.0 m to the back, 1.3 m up");
    expect(sideText(light, "hue", zone())).toBe("Not in the Hue area");
    expect(sideText({ key: "type", folo: "other", hue: "3dspace" }, "hue", zone())).toBe("Room");
  });
});

describe("turning sync on", () => {
  it("only previews until it is applied", async () => {
    const { steps, stored, syncs, writes, state } = await previewed(() => answer());
    expect(state().stage).toBe("preview");
    expect(syncs()).toEqual([{ mode: "two_way", zone: zone(), configuration_id: "a1", dry_run: true }]);
    expect(stored).toEqual([]);
    await steps.apply();
    expect(stored).toEqual([link("a1")]);
    // One request turns it on and syncs, and names the preview it is of
    expect(writes()).toEqual([
      { zone_id: "z1", link: link("a1"), if_seen: expect.stringContaining("Lounge"), dry_run: false },
    ]);
    expect(state()).toMatchObject({ stage: "idle", note: "In step with “TV”.", error: "", busy: false });
  });

  it("settles conflicts before the preview, and sends the sides chosen", async () => {
    const { steps, syncs, writes, state } = await previewed(unsettled("name"));
    expect(state()).toMatchObject({ stage: "conflicts", sides: {} });
    steps.side("name", "hue");
    await steps.preview();
    expect(state()).toMatchObject({ stage: "preview", changes: { zone: ["Its name becomes “TV”."] } });
    expect(syncs()[1]).toMatchObject({ resolutions: { name: "hue" }, dry_run: true });
    steps.back();
    expect(state()).toMatchObject({ stage: "conflicts", sides: { name: "hue" }, changes: null });
    expect(state().answer?.conflicts).toHaveLength(1);
    await steps.apply();
    expect(writes()).toEqual([]);
  });

  it("offers the area it had before, unless another zone has it now", async () => {
    const before = zone({ hue_sync: { mode: "off", configuration_id: "a2" } });
    const free = setup(before, () => answer());
    await free.steps.begin("export");
    expect(free.state().area).toBe("a2");
    const taken = setup(before, () => answer(), [zone({ id: "z0", hue_sync: link("a2") })]);
    await taken.steps.begin("export");
    expect(taken.state().area).toBe("");
    taken.steps.area("a2");
    expect(taken.state().area).toBe("");
  });

  it("doesn't write to an area that another zone took meanwhile", async () => {
    const others: Zone[] = [];
    const { steps, stored, writes, state } = await previewed(() => answer(), others);
    others.push(zone({ id: "z0", name: "Den", hue_sync: link("a1") }));
    await steps.apply();
    expect([stored, writes()]).toEqual([[], []]);
    expect(state()).toMatchObject({ stage: "area", area: "", error: "The zone Den syncs this Hue area now." });
  });

  it("throws away a preview that was loading when a side changed", async () => {
    const { steps, state, writes, stored } = await previewed(unsettled("name"));
    steps.side("name", "folo");
    const loading = steps.preview();
    steps.side("name", "hue");
    await loading;
    expect(state()).toMatchObject({ stage: "conflicts", sides: { name: "hue" }, changes: null, busy: false });
    await steps.apply();
    expect(writes()).toEqual([]);
    await steps.preview();
    await steps.apply();
    expect(writes()).toMatchObject([{ zone_id: "z1", resolutions: { name: "hue" }, link: link("a1") }]);
    expect(stored).toEqual([link("a1")]);
  });

  it("throws away a preview that was loading when the area changed", async () => {
    const { steps, state } = setup(zone(), () => answer());
    await steps.begin("export");
    const loading = steps.preview();
    steps.area("a2");
    await loading;
    expect(state()).toMatchObject({ stage: "area", area: "a2", changes: null, busy: false });
  });

  it("keeps the sides already chosen when another conflict turns up", async () => {
    const { steps, state, fake } = await previewed(unsettled("name"));
    steps.side("name", "hue");
    fake.sync = unsettled("name", "type");
    await steps.preview();
    expect(state().answer?.conflicts.map((c) => c.key)).toEqual(["name", "type"]);
    expect(state().sides).toEqual({ name: "hue" });
    steps.side("type", "folo");
    await steps.preview();
    expect(state().stage).toBe("preview");
  });

  it("shows a new preview instead of writing when the zone or the bridge changed", async () => {
    const mine = await previewed(() => answer());
    mine.edit(zone({ name: "Den" }));
    await mine.steps.apply();
    expect(mine.stored).toEqual([]);
    expect(mine.state()).toMatchObject({ stage: "preview", error: expect.stringContaining("changed meanwhile") });

    const theirs = await previewed(() => answer());
    theirs.fake.sync = () => answer({ zone: zone({ targets: [] }) });
    await theirs.steps.apply();
    expect(theirs.stored).toEqual([]);
    expect(theirs.state().changes?.zone).toEqual(["Removes Lamp, with its settings here."]);
    await theirs.steps.apply();
    expect(theirs.stored).toEqual([link("a1")]);
  });

  it("shows a new preview when only the Hue area that is replaced changed", async () => {
    const { steps, fake, stored, state } = await previewed(() => answer({ changes_bridge: true }));
    fake.hue = zone({ name: "TV", type: "screen", targets: [point("lamp", "Lamp"), point("x", "Added since")] });
    await steps.apply();
    expect(stored).toEqual([]);
    expect(state().changes?.bridge).toContain("Removes Added since.");
  });

  it("shows no preview when the area it would replace can't be read", async () => {
    const all = setup(zone(), () => answer({ changes_bridge: true }));
    const sync = all.fake.sync;
    Object.defineProperty(all.fake, "hue", {
      get: () => {
        throw new Error("no answer");
      },
    });
    all.fake.sync = sync;
    await all.steps.begin("export");
    all.steps.area("a1");
    await all.steps.preview();
    expect(all.state()).toMatchObject({ stage: "area", changes: null });
    expect(all.state().error).not.toBe("");
  });

  it("can't be left or changed while it is written", async () => {
    const { steps, state, writes } = await previewed(() => answer());
    const applying = steps.apply();
    expect(state().applying).toBe(true);
    steps.cancel();
    steps.back();
    steps.area("a2");
    steps.side("name", "hue");
    await steps.off();
    await applying;
    expect(writes()).toHaveLength(1);
    expect(state()).toMatchObject({ stage: "idle", applying: false, note: "In step with “TV”." });
  });

  it("says that it is on when the first sync fails, and tries again through a preview", async () => {
    const refused = () => refusal(502, "provider_error", "no answer");
    const { steps, state, fake, writes } = setup(zone(), (body) =>
      body.dry_run ? answer({ changes_bridge: true, configuration_id: null }) : refused(),
    );
    await steps.begin("export");
    await steps.preview();
    await steps.apply();
    expect(state()).toMatchObject({
      stage: "idle",
      failed: true,
      error: "Sync is on, but it didn't work: no answer",
    });
    fake.sync = () => answer({ changes_bridge: true, configuration_id: null });
    await steps.again();
    expect(state()).toMatchObject({ stage: "preview", failed: false });
    expect(writes()).toHaveLength(1);
    await steps.apply();
    expect(writes()).toHaveLength(2);
    expect(state().failed).toBe(false);
  });

  it("says where it stands when the node refuses, or its answer is lost", async () => {
    const taken = setup(zone(), (body) => (body.dry_run ? answer() : refusal(409, "area_taken", "Den has it")));
    await taken.steps.begin("two_way");
    taken.steps.area("a1");
    await taken.steps.preview();
    await taken.steps.apply();
    expect(taken.state()).toMatchObject({ stage: "area", area: "", failed: false, error: "Den has it" });

    const lost = setup(zone(), (body) => {
      if (!body.dry_run) throw new TypeError("offline");
      return answer();
    });
    await lost.steps.begin("two_way");
    lost.steps.area("a1");
    await lost.steps.preview();
    // Still off when the zone is read, which says nothing of what the node goes on to do
    lost.fake.late = true;
    await lost.steps.apply();
    expect(lost.state()).toMatchObject({ stage: "idle", error: "It isn't known whether sync is on: offline" });
  });

  it("changes nothing with an answer that comes after it was left", async () => {
    const { steps, state } = setup(zone(), () => answer());
    await steps.begin("export");
    const asked = steps.preview();
    steps.cancel();
    await asked;
    expect(state()).toMatchObject({ stage: "idle", answer: null, busy: false, error: "" });
  });

  it("forgets the choices of another bridge", async () => {
    const { steps, state, syncs } = setup(zone({ targets: [] }), unsettled("name"), [], ["h1", "h2"]);
    await steps.begin("two_way");
    steps.area("a1");
    await steps.preview();
    steps.side("name", "hue");
    await steps.bridge("h2");
    expect(state()).toMatchObject({ instance: "h2", area: "", sides: {}, answer: null });
    steps.area("a1");
    await steps.preview();
    expect(syncs().at(-1)).not.toHaveProperty("resolutions");
    expect(state().answer?.conflicts).toHaveLength(1);
  });
});

describe("a zone whose sync is on", () => {
  it("offers the conflicts the node found, with the names only the bridge has", async () => {
    const far = { key: "light:far", folo: null, hue: [{ x: 0, y: 0, z: 0 }] };
    const { steps, syncs, writes, state, fake } = setup(zone({ hue_sync: link("a1") }), (body) =>
      answer({ conflicts: body.resolutions ? [] : [far] }),
    );
    fake.hue = zone({ targets: [point("far", "Far lamp")] });
    await steps.check();
    // It doesn't lead the person away from what they do
    expect(state()).toMatchObject({ stage: "idle", unsettled: true, names: { far: "Far lamp" } });
    expect(syncs()).toEqual([
      { zone_id: "z1", dry_run: true },
      { mode: "import", configuration_id: "a1", dry_run: true },
    ]);
    steps.settle();
    expect(state().stage).toBe("conflicts");
    steps.cancel();
    expect(state()).toMatchObject({ stage: "idle", unsettled: true });
    steps.settle();
    steps.side("light:far", "folo");
    await steps.preview();
    await steps.apply();
    // On already: nothing to link
    expect(writes()).toEqual([
      { zone_id: "z1", resolutions: { "light:far": "folo" }, if_seen: expect.any(String), dry_run: false },
    ]);
    expect(state().unsettled).toBe(false);
  });

  it("isn't asked about while another zone has its area", async () => {
    const held = setup(zone({ hue_sync: link("a1") }), () => answer(), [zone({ id: "z0", hue_sync: link("a1") })]);
    await held.steps.check();
    expect(held.syncs()).toEqual([]);
    expect(held.state()).toMatchObject({ stage: "idle", note: "", busy: false });
  });

  it("says when its area hasn't been made", async () => {
    const { steps, state } = setup(zone({ hue_sync: { mode: "export", configuration_id: "" } }), () =>
      answer({ changes_bridge: true, configuration_id: null }),
    );
    await steps.check();
    expect(state()).toMatchObject({ failed: true, note: "Its Hue area hasn't been made yet." });
  });

  it("finds the bridge that has its area", async () => {
    const far = zone({ targets: [], hue_sync: link("a9") });
    const { steps, state } = setup(far, () => answer(), [], ["h1", "h2"]);
    await steps.check();
    expect(state().error).toBe("No connected bridge has this zone's Hue area.");
  });

  it("asks nothing when sync is off, and says it is off only once that is saved", async () => {
    const off = setup(zone(), () => answer());
    await off.steps.check();
    expect(off.syncs()).toEqual([]);
    const on = setup(zone({ hue_sync: link("a1") }), () => answer());
    await on.steps.check();
    expect(on.state()).toMatchObject({ stage: "idle", note: "In step with “TV”." });
    on.refuse(true);
    await on.steps.off();
    expect(on.state()).toMatchObject({ note: "", error: "Hue sync is still on: the change couldn't be saved" });
    expect(on.zone().hue_sync).toEqual(link("a1"));
    // The change arrived and only its answer was lost, or nobody knows
    on.edit({ ...zone(), hue_sync: link("a1") });
    on.refuse(true);
    on.fake.unreachable = true;
    await on.steps.off();
    expect(on.state().error).toContain("It isn't known whether Hue sync is off yet");
    on.fake.unreachable = false;
    on.arrived({ mode: "off", configuration_id: "a1" });
    await on.steps.off();
    expect(on.state()).toMatchObject({ error: "", note: expect.stringContaining("Hue sync is off") });
    on.refuse(false);
    await on.steps.off();
    expect(on.stored.at(-1)).toEqual({ mode: "off", configuration_id: "a1" });
    expect(on.state().note).toContain("Hue sync is off");
  });
});
