import { describe, expect, it } from "vitest";

import { ApiError } from "../../api/client";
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

const link = (area: string): HueSync => ({ mode: "two_way", configuration_id: area });
const answer = (change: object = {}) => ({
  applied: false,
  changes_bridge: false,
  configuration_id: "a1",
  zone: zone(),
  base: null,
  conflicts: [],
  ...change,
});
const nameConflict = { key: "name", folo: "Lounge", hue: "TV" };

const SYNC = "POST /providers/h1/admin/zone_sync";
const AREAS = "GET /providers/h1/admin/entertainment";
const areas = {
  areas: [
    { id: "a1", name: "TV", lights: ["Lamp"] },
    { id: "a2", name: "Desk", lights: [] },
  ],
};

/** The steps of one zone against a node; `replies` are its `zone_sync` answers in turn. */
function setup(first: Zone, replies: Reply[]) {
  let now = first;
  const left = [...replies];
  const node = mockNode({ [AREAS]: () => areas, [SYNC]: (sent) => left.shift()?.(sent) });
  const stored: HueSync[] = [];
  let state!: SyncState;
  const steps = createSync(
    {
      client: node.client,
      zone: () => now,
      providers: () => [bridge("h1")],
      store: (sync) => {
        stored.push(sync);
        now = { ...now, hue_sync: sync };
      },
      run: (action) => action(node.client),
    },
    (next) => (state = next),
  );
  const syncs = () => node.sent.filter((s) => s.method === "POST").map((s) => s.body as Record<string, unknown>);
  return { steps, stored, syncs, state: () => state, edit: (z: Zone) => (now = z) };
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
    // The node syncs the first in the document
    expect(heldBy([first, second], second)?.id).toBe("z0");
    expect(heldBy([first, second], first)).toBeUndefined();
    const off = zone({ id: "z0", hue_sync: { mode: "off", configuration_id: "a1" } });
    expect(heldBy([off, second], second)).toBeUndefined();
  });
});

describe("what changes", () => {
  it("lists each side's changes", () => {
    const after = zone({ name: "TV", type: "screen", targets: [point("lamp", "Lamp", 1), point("new", "Strip")] });
    const before = zone({ targets: [point("lamp", "Lamp"), point("old", "Old lamp"), point("w", "Shelf", 0, "w1")] });
    const kept = { ...after, targets: [...after.targets, point("w", "Shelf", 0, "w1")] };
    const preview = readAnswer(answer({ zone: kept, changes_bridge: true }));
    expect(changesOf(before, preview, "TV")).toEqual({
      zone: [
        "Its name becomes “TV”.",
        "Its type becomes TV or screen.",
        "Moves Lamp.",
        "Adds Strip.",
        "Removes Old lamp.",
      ],
      bridge: ["Changes the Hue area “TV” to match."],
    });
    const made = readAnswer(answer({ zone: zone(), changes_bridge: true, configuration_id: null }));
    expect(changesOf(zone(), made, "").bridge).toEqual(["Makes a new Hue area “Lounge”."]);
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
    const { steps, stored, syncs, state } = setup(zone(), [() => answer(), () => answer({ applied: true })]);
    await steps.begin("two_way");
    expect(state()).toMatchObject({ stage: "area", area: "" });
    steps.area("a1");
    await steps.preview();
    expect(state().stage).toBe("preview");
    expect(syncs()).toEqual([{ mode: "two_way", zone: zone(), configuration_id: "a1", dry_run: true }]);
    expect(stored).toEqual([]);

    await steps.apply();
    expect(stored).toEqual([link("a1")]);
    expect(syncs()[1]).toEqual({ zone_id: "z1", dry_run: false });
    expect(state()).toMatchObject({ stage: "idle", note: "In step with “TV”.", error: "" });
  });

  it("settles conflicts before the preview, and sends the sides chosen", async () => {
    const { steps, syncs, state } = setup(zone(), [
      () => answer({ conflicts: [nameConflict] }),
      () => answer({ zone: zone({ name: "TV" }) }),
      () => answer({ applied: true }),
    ]);
    await steps.begin("two_way");
    steps.area("a1");
    await steps.preview();
    expect(state()).toMatchObject({ stage: "conflicts", sides: {} });
    steps.side("name", "hue");
    await steps.preview();
    expect(state().stage).toBe("preview");
    expect(syncs()[1]).toMatchObject({ resolutions: { name: "hue" }, dry_run: true });
    steps.back();
    expect(state()).toMatchObject({ stage: "conflicts", sides: { name: "hue" } });
    expect(state().answer?.conflicts).toHaveLength(1);
    await steps.apply();
    expect(syncs()).toHaveLength(2);
  });

  it("previews again when the zone changed since", async () => {
    const { steps, stored, syncs, state, edit } = setup(zone(), [() => answer(), () => answer()]);
    await steps.begin("export");
    await steps.preview();
    edit(zone({ name: "Den" }));
    await steps.apply();
    expect(stored).toEqual([]);
    expect(syncs().every((b) => b.dry_run === true)).toBe(true);
    expect(state()).toMatchObject({ stage: "preview", error: expect.stringContaining("new preview") });
  });

  it("says that it is on when the first sync fails, and not when it wasn't saved", async () => {
    const refused = () => Response.json({ error: { code: "provider_error", message: "no answer" } }, { status: 502 });
    const failed = setup(zone(), [() => answer(), refused]);
    await failed.steps.begin("export");
    await failed.steps.preview();
    await failed.steps.apply();
    expect(failed.state()).toMatchObject({ stage: "idle", error: "Sync is on, but couldn't run yet: no answer" });

    let state!: SyncState;
    const node = mockNode({ [AREAS]: () => areas, [SYNC]: () => answer() });
    const steps = createSync(
      {
        client: node.client,
        zone,
        providers: () => [bridge("h1")],
        store: () => undefined,
        run: () => Promise.reject(new ApiError(0, "unsaved", "there are changes that couldn't be saved")),
      },
      (next) => (state = next),
    );
    await steps.begin("export");
    await steps.preview();
    await steps.apply();
    expect(state.error).toBe("there are changes that couldn't be saved");
  });

  it("changes nothing with an answer that comes after it was left", async () => {
    const { steps, state } = setup(zone(), [() => answer()]);
    await steps.begin("export");
    const asked = steps.preview();
    steps.cancel();
    await asked;
    expect(state()).toMatchObject({ stage: "idle", answer: null, busy: false, error: "" });
  });

  it("offers the area it had before", async () => {
    const { steps, state } = setup(zone({ hue_sync: { mode: "off", configuration_id: "a2" } }), []);
    await steps.begin("export");
    expect(state().area).toBe("a2");
  });
});

describe("a zone whose sync is on", () => {
  it("shows the conflicts the node found, with the names only the bridge has", async () => {
    const far = { key: "light:far", folo: null, hue: [{ x: 0, y: 0, z: 0 }] };
    const { steps, syncs, state } = setup(zone({ hue_sync: link("a1") }), [
      () => answer({ conflicts: [far] }),
      () => answer({ zone: zone({ targets: [point("far", "Far lamp")] }) }),
      () => answer(),
      () => answer({ applied: true }),
    ]);
    await steps.check();
    expect(state()).toMatchObject({ stage: "conflicts", area: "a1", names: { far: "Far lamp" } });
    expect(syncs()).toEqual([
      { zone_id: "z1", dry_run: true },
      { mode: "import", configuration_id: "a1", dry_run: true },
    ]);
    steps.side("light:far", "folo");
    await steps.preview();
    await steps.apply();
    expect(syncs().slice(2)).toEqual([
      { zone_id: "z1", resolutions: { "light:far": "folo" }, dry_run: true },
      { zone_id: "z1", resolutions: { "light:far": "folo" }, dry_run: false },
    ]);
  });

  it("asks nothing when sync is off, and keeps the area's id when it is switched off", async () => {
    const off = setup(zone(), []);
    await off.steps.check();
    expect(off.syncs()).toEqual([]);
    const on = setup(zone({ hue_sync: link("a1") }), [() => answer()]);
    await on.steps.check();
    expect(on.state()).toMatchObject({ stage: "idle", note: "In step with “TV”." });
    on.steps.off();
    expect(on.stored).toEqual([{ mode: "off", configuration_id: "a1" }]);
  });
});
