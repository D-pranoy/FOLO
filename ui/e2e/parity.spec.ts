import { expect, type Locator, type Page, test } from "@playwright/test";

import { parityNode, problemsOf } from "./parity-node";

// Lines of docs/specs/ui-parity-checklist.md that need a page to show them

const rows = (page: Page): Locator => page.getByRole("button", { name: /^Select / });
const undo = (page: Page): Promise<void> => page.getByRole("button", { name: "Undo" }).click();
const gain = (layer: { params: { gain: number } }): number => layer.params.gain;

const wled = {
  id: "w1",
  kind: "wled",
  name: "Shelf",
  enabled: true,
  rate_hz: 60,
  output: "element",
  settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
};
const calm = {
  state: "ok",
  label: "Speakers",
  rate: 48000,
  channels: 2,
  packets_per_s: 100,
  delay_ms: 2,
  glitches: 0,
  peaks_db: [-6, -30],
  clip: false,
  gain_db: 0,
  auto_gain_db: 0,
};

/**
 * The inspector and the tools beside the editor: on phones they are sheets, which
 * responsive.spec.ts opens. So a phone's browser is as wide as a small tablet here.
 */
async function beside(page: Page): Promise<void> {
  const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
  if (width >= 600) return;
  // Three pixels to each of the page's, which CI's WebKit draws slowly
  test.slow();
  await page.setViewportSize({ width: 640, height });
}

test("the brightness is one value in two places, clamped, and never written over while typed", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  const number = page.getByLabel("Brightness, %");
  const slider = page.getByRole("slider", { name: "Brightness", exact: true });
  await number.fill("50");
  await number.press("Enter");
  await expect(slider).toHaveValue("50");
  await expect(slider).toHaveCSS("--pct", "50.0%");
  await expect.poll(() => node.zone().surfaces[0].master).toBeCloseTo(0.2176, 3);
  // Beyond the end is the end, also when that is what it was
  for (const typed of ["500", "900"]) {
    await number.fill(typed);
    await number.press("Enter");
    await expect(number).toHaveValue("100");
  }
  await number.blur();
  await page.getByRole("heading", { name: "FOLO" }).click();
  await page.keyboard.press("]");
  await expect(number).toHaveValue("100");
  await expect(page.getByText("Unsaved")).toHaveCount(0);

  // The one in use keeps what is in it; the other follows, and it does too once left
  await number.fill("7");
  node.zone().surfaces[0].master = 0.2176;
  node.changed("zones");
  await expect(slider).toHaveValue("50");
  await expect(number).toHaveValue("7");
  await number.press("Enter");
  await expect(slider).toHaveValue("7");
  // The slider too: in use it stays, and follows once it is left
  await expect(page.getByText("Unsaved")).toHaveCount(0);
  await slider.focus();
  node.zone().surfaces[0].master = 0.2176;
  node.changed("zones");
  await expect(number).toHaveValue("50");
  await expect(slider).toHaveValue("7");
  await slider.blur();
  await expect(slider).toHaveValue("50");
  await number.fill("7");
  await number.press("Enter");

  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Home" }).click();
  await expect(page.getByLabel("Brightness, %")).toHaveValue("7");
  expect(problems).toEqual([]);
});

test("a number typed past its limit shows the limit, also when that is what it was", async ({ page }) => {
  await beside(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  const idle = page.getByLabel("Idle glow, %");
  await expect(idle).toHaveValue("0");
  // -99999 is taken as 0, which it is already: nothing changes but the field
  for (const leave of [() => idle.press("Enter"), () => idle.blur()]) {
    await idle.fill("-99999");
    await leave();
    await expect(idle).toHaveValue("0");
  }
  // What isn't a number puts back what was there
  await idle.fill("");
  await idle.press("Enter");
  await expect(idle).toHaveValue("0");
  await idle.fill("250");
  await idle.press("Enter");
  await expect(idle).toHaveValue("100");
  await expect.poll(() => node.layers()[0].params.floor as number).toBe(1);
});

test("a knob drives every segment, and leaves what was set by hand", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  await page.getByLabel("What a new knob sets").selectOption({ label: "Gain" });
  await page.getByRole("button", { name: "Add a knob" }).click();
  await expect.poll(() => node.state.show.scenes[0].macros).toHaveLength(1);
  expect(node.layers().map(gain)).toEqual([1, 1, 1]);

  const knobs = page.getByRole("region", { name: "Gain", exact: true });
  const turn = async (percent: string): Promise<void> => {
    await knobs.getByLabel("Gain, %").fill(percent);
    await knobs.getByLabel("Gain, %").press("Enter");
  };
  await turn("100");
  await expect.poll(() => node.layers().map(gain)).toEqual([1.9, 1.9, 1.9]);

  // The first segment is selected: its own gain leaves the knob
  await page.getByLabel("Gain, ×").fill("3");
  await page.getByLabel("Gain, ×").press("Enter");
  await expect(knobs).toContainText("Bass: Gain was set by hand");
  await page.getByRole("navigation", { name: "Scenes" }).getByRole("link", { name: "Gallery" }).click();
  await expect(knobs).toContainText("Bass: Gain was set by hand");
  await turn("0");
  await expect.poll(() => node.layers().map(gain)).toEqual([3, 0.1, 0.1]);
  await knobs.getByRole("button", { name: "Let Gain set Gain of Bass again" }).click();
  await expect.poll(() => node.layers().map(gain)).toEqual([0.1, 0.1, 0.1]);
  await undo(page);
  await expect.poll(() => node.layers().map(gain)).toEqual([3, 0.1, 0.1]);
  expect(problems).toEqual([]);
});

test("a knob stops at the band's other end, and brings back what was there", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  const band = () => node.layers().map((l) => [l.params.freq_lo, l.params.freq_hi] as number[]);
  const was = band();
  await page.goto("/#/scenes/edit");
  await page.getByLabel("What a new knob sets").selectOption({ label: "Low" });
  await page.getByRole("button", { name: "Add a knob" }).click();
  const knob = page.getByRole("region", { name: "Low", exact: true }).getByLabel("Low, %");
  await knob.fill("100");
  await knob.press("Enter");
  await expect.poll(band).toEqual([
    [40, 160],
    [310, 2000],
    [3990, 16000],
  ]);
  for (const percent of ["0", "50"]) {
    await knob.fill(percent);
    await knob.press("Enter");
  }
  await expect.poll(band).toEqual(was);
  await expect(page.getByText("was set by hand")).toHaveCount(0);
  expect(problems).toEqual([]);
});

test("a strip takes layers of other effects, with controls from their schema", async ({ page }, info) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  const effects = (): string[] => node.layers().map((l) => (l as { effect: { id: string } }).effect.id);
  await page.goto("/#/scenes/edit");
  await page.getByRole("button", { name: "+ Blur" }).click();
  await expect.poll(effects).toEqual(["audio-visualizer", "audio-visualizer", "audio-visualizer", "blur"]);
  const blur = page.getByRole("region", { name: "Blur" });
  await blur.getByLabel("Radius, LEDs").fill("99");
  await blur.getByLabel("Radius, LEDs").press("Enter");
  await expect(blur.getByLabel("Radius, LEDs")).toHaveValue("16");
  await expect.poll(() => node.layers()[3].params).toEqual({ radius: 16 });
  // A new segment goes under it, so it is blurred too
  await page.getByRole("button", { name: "Add segment" }).click();
  await expect.poll(effects).toHaveLength(5);
  await page.waitForTimeout(300);
  await page.screenshot({ path: `screenshots/${info.project.name}-parity-editor.png`, fullPage: true });
  expect(effects()[4]).toBe("blur");
  await blur.getByRole("button", { name: "Remove Blur" }).click();
  await blur.getByRole("button", { name: "Confirm Blur" }).click();
  await expect(blur).toHaveCount(0);
  await undo(page);
  await expect(blur).toHaveCount(1);
  expect(problems).toEqual([]);
});

test("a provider's connection is changed, checked and taken back", async ({ page }, info) => {
  const problems = problemsOf(page);
  const node = await parityNode(page, { tweak: (state) => (state.providers.providers = [wled]) });
  const saved = () => node.state.providers.providers[0];
  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Connection" }).click();
  const save = page.getByRole("button", { name: "Save connection" });
  await page.getByLabel("Timeout").fill("0");
  await expect(page.getByRole("alert")).toContainText("Timeout: a whole number from 1 to 255");
  await expect(save).toBeDisabled();
  await page.screenshot({ path: `screenshots/${info.project.name}-parity-connection.png`, fullPage: true });
  await page.getByLabel("Timeout").fill("3");
  await page.getByRole("textbox", { name: "Address", exact: true }).first().fill("other.test");
  await page.getByLabel("Sent with").selectOption("dnrgb");
  expect(node.sent).toEqual([]);
  await save.click();
  await expect
    .poll(saved)
    .toEqual({ ...wled, settings: { kind: "wled", host: "other.test", transport: "dnrgb", timeout_s: 3 } });
  await undo(page);
  await expect.poll(saved).toEqual(wled);
  expect(problems).toEqual([]);
});

test("a zone that exists takes a light, has it drawn, and gives it up", async ({ page }) => {
  const problems = problemsOf(page);
  let leds = 30;
  const node = await parityNode(page, {
    tweak: (state) => (state.providers.providers = [wled]),
    answer: ({ path }) =>
      path === "/providers/w1/admin/info"
        ? { json: { name: "Shelf strip", leds: { count: leds, lc: 1 }, targets: ["strip"] } }
        : undefined,
  });
  await page.goto(`/#/zones/${(node.zone() as { id: string }).id}`);
  await page.getByRole("button", { name: "Add lights…" }).click();
  await page.getByRole("button", { name: "Show lights" }).click();
  await page.getByRole("checkbox", { name: /Shelf strip/ }).click();
  await page.getByRole("button", { name: "Add to the zone" }).click();
  await expect.poll(() => node.zone().targets).toHaveLength(1);
  // It shows what the zone plays: the strip the scene has layers for, over its own length
  await expect(page.getByText("Added Shelf strip to Music")).toBeVisible();
  expect(node.zone().surfaces.map((s: { role: string }) => s.role)).toEqual(["strip.main"]);
  expect(node.zone().mappings).toMatchObject([
    { surface: "s1", target: "strip", method: "manual", ranges: [{ cells: { count: 60 }, elements: { count: 30 } }] },
  ]);

  // Drawn by hand from its power side
  await page.getByRole("button", { name: /^Shelf strip · 30 LEDs/ }).click();
  await page.getByRole("button", { name: "Draw its line" }).click();
  const map = page.getByLabel("Map of the zone's lights, seen from above");
  await map.scrollIntoViewIfNeeded();
  const box = await map.boundingBox();
  if (!box) throw new Error("not shown");
  const at = (dx: number, dy: number): [number, number] => [box.x + box.width / 2 + dx, box.y + box.height / 2 + dy];
  await page.mouse.move(...at(-60, 40));
  await page.mouse.down();
  await page.mouse.move(...at(60, 40), { steps: 8 });
  await page.mouse.move(...at(60, -40), { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => node.zone().targets[0].geometry.path).toHaveLength(3);
  const [from, corner, to] = node.zone().targets[0].geometry.path as { x: number; y: number }[];
  expect([Number(from?.x) < 0, Number(corner?.x) > 0, Number(corner?.y) < 0, Number(to?.y) > 0]).toEqual(
    Array(4).fill(true),
  );

  // The strip was made longer
  leds = 45;
  await page.getByRole("button", { name: "Read the LED count again" }).click();
  await expect.poll(() => node.zone().targets[0].geometry.count).toBe(45);
  // The surface is the zone's own, of another length: only the light's ranges stretch
  expect(node.zone().surfaces[0].resolution.width).toBe(60);
  expect(node.zone().mappings[0]).toMatchObject({ elements_count: 30, ranges: [{ elements: { count: 30 } }] });

  await page.getByRole("button", { name: /^Take out of the zone/ }).click();
  await page.getByRole("button", { name: /^Take it out\?/ }).click();
  await expect.poll(() => node.zone().targets).toHaveLength(0);
  expect(node.zone().mappings).toEqual([]);
  // What the scene plays on stays, so the strip shows it again when it is added back
  expect(node.zone().surfaces.map((s: { role: string }) => s.role)).toEqual(["strip.main"]);
  await page.getByRole("button", { name: "Add lights…" }).click();
  await page.getByRole("button", { name: "Show lights" }).click();
  await page.getByRole("checkbox", { name: /Shelf strip/ }).click();
  await page.getByRole("button", { name: "Add to the zone" }).click();
  await expect.poll(() => node.zone().targets).toHaveLength(1);
  expect(node.zone().mappings).toMatchObject([{ surface: "s1", target: "strip" }]);
  expect(problems).toEqual([]);
});

test("a strip that is too long says so, and one without a line that a room sweep leaves it dark", async ({ page }) => {
  const problems = problemsOf(page);
  const line = (id: string, count: number, path: object[]): object => ({
    id,
    name: id,
    kind: "line",
    provider: { instance: "w1", address: { start: 0, count, channels: [] } },
    geometry: { kind: "line", count, path, positions: [] },
    capabilities: {},
    calibration: {},
  });
  const node = await parityNode(page, {
    tweak: (state) => {
      state.providers.providers = [wled];
      const ends = [
        { x: -1, y: 0, z: 1 },
        { x: 1, y: 0, z: 1 },
      ];
      state.zones.zones[0].targets = [line("strip", 2000, []), line("placed", 10, ends)];
    },
    answer: ({ path }) =>
      path === "/providers/w1/admin/info"
        ? { json: { name: "Shelf strip", leds: { count: 2500, lc: 1 }, targets: ["strip"] } }
        : undefined,
  });
  await page.goto(`/#/zones/${(node.zone() as { id: string }).id}`);
  await page.getByRole("button", { name: /^strip · 2000 LEDs/ }).click();
  await page.getByRole("button", { name: "Read the LED count again" }).click();
  await expect(page.getByText("strip has 2500 LEDs. FOLO drives the first 2000")).toBeVisible();
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);
  expect(node.sent).toEqual([]);

  await page.getByRole("button", { name: "Test on the lights…" }).click();
  await page.getByRole("button", { name: "Light them" }).click();
  const note = page.getByText("Without a line on the map");
  await expect(note).toContainText("strip. Draw it first.");
  await expect(note).not.toContainText("placed");
  expect(problems).toEqual([]);
});

test("a light the zone has already is refused, after an Undo and from another page", async ({ page }) => {
  const problems = problemsOf(page);
  const node = await parityNode(page, {
    tweak: (state) => (state.providers.providers = [wled]),
    answer: ({ path }) =>
      path === "/providers/w1/admin/info"
        ? { json: { name: "Shelf strip", leds: { count: 30, lc: 1 }, targets: ["strip"] } }
        : undefined,
  });
  await page.goto(`/#/zones/${(node.zone() as { id: string }).id}`);
  const pick = async (): Promise<void> => {
    await page.getByRole("button", { name: "Add lights…" }).click();
    await page.getByRole("button", { name: "Show lights" }).click();
    await page.getByRole("checkbox", { name: /Shelf strip/ }).click();
  };
  const add = page.getByRole("button", { name: "Add to the zone" });
  await pick();
  await add.click();
  await expect.poll(() => node.zone().targets).toHaveLength(1);

  await page.getByRole("button", { name: /^Shelf strip · 30 LEDs/ }).click();
  await page.getByRole("button", { name: /^Take out of the zone/ }).click();
  await page.getByRole("button", { name: /^Take it out\?/ }).click();
  await expect.poll(() => node.zone().targets).toHaveLength(0);
  await pick();
  await undo(page);
  await expect.poll(() => node.zone().targets).toHaveLength(1);
  await add.click();
  await expect(page.getByText("Not added: Shelf strip. Another light here already has the id")).toBeVisible();
  expect(node.zone().targets).toHaveLength(1);
  expect(node.zone().mappings).toHaveLength(1);

  // Another page adds it while this one has it ticked, and this one hasn't heard yet
  const full = structuredClone(node.zone()) as { targets: object[]; mappings: object[] };
  await page.getByRole("button", { name: /^Shelf strip · 30 LEDs/ }).click();
  await page.getByRole("button", { name: /^Take out of the zone/ }).click();
  await page.getByRole("button", { name: /^Take it out\?/ }).click();
  await expect.poll(() => node.zone().targets).toHaveLength(0);
  await expect(page.getByText("Unsaved")).toHaveCount(0);
  await pick();
  Object.assign(node.zone(), { targets: full.targets, mappings: full.mappings });
  node.state.zones.revision++;
  await add.click();
  await expect(page.getByText("Not added: Shelf strip.")).toBeVisible();
  expect(node.zone().targets).toHaveLength(1);
  await expect(page.getByRole("button", { name: /^Shelf strip · 30 LEDs/ })).toBeVisible();
  expect(problems).toEqual([]);
});

test("the reference object is chosen, dragged and turned, and the room swept", async ({ page }, info) => {
  const problems = problemsOf(page);
  const node = await parityNode(page, {
    // A screen zone, whose canvas lies on its reference
    tweak: (state) => {
      const zone = state.zones.zones[0];
      zone.type = "screen";
      const axis = { x: 0, y: 0, z: 0 };
      const plane = { origin: { x: -0.6, y: 0, z: 0.34 }, u: { ...axis, x: 1.2 }, v: { ...axis, z: -0.68 } };
      const canvas = { id: "c", kind: "canvas", role: "canvas.screen", placement: { kind: "plane", plane } };
      zone.surfaces.push({ ...zone.surfaces[0], ...canvas, resolution: { width: 64, height: 36 } });
    },
  });
  await page.goto(`/#/zones/${(node.zone() as { id: string }).id}`);
  const reference = () =>
    node.zone().reference as {
      kind: string;
      position: { x: number; y: number; z: number };
      orientation: { yaw: number };
    };
  await page
    .getByRole("group", { name: "The room is arranged around" })
    .getByRole("button", { name: "Where you sit" })
    .click();
  await expect.poll(() => reference().kind).toBe("listening");
  const map = page.getByLabel("Map of the zone's lights, seen from above");
  await map.scrollIntoViewIfNeeded();
  const box = await map.boundingBox();
  if (!box) throw new Error("not shown");
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  // The room is 4 m both ways, with 24 px around it
  const metre = Math.min(box.width - 48, box.height - 48) / 4;
  await page.mouse.move(x + metre, y + metre, { steps: 4 });
  await page.mouse.up();
  // The map snaps to 5 cm, and where its middle lies on the screen decides which step it is
  const off = ({ x: east, y: north }: { x: number; y: number }) => Math.max(Math.abs(east - 1), Math.abs(north + 1));
  await expect.poll(() => off(reference().position)).toBeLessThan(0.051);
  const placed = { ...reference().position };
  expect(placed.z).toBe(0);
  await page.getByRole("button", { name: "TV", exact: true }).first().click();
  await expect.poll(() => reference()).toMatchObject({ kind: "tv", position: { ...placed, z: 1 } });
  await page.getByLabel("Turned, °").fill("90");
  await page.getByLabel("Turned, °").press("Enter");
  await expect.poll(() => reference().orientation.yaw).toBe(90);
  await page.waitForTimeout(300);
  await page.screenshot({ path: `screenshots/${info.project.name}-parity-placement.png`, fullPage: true });

  // The kind it is already changes nothing, and TV, desk, TV comes back to the same TV with its canvas
  await page.getByLabel("Width, m").fill("1.6");
  await page.getByLabel("Width, m").press("Enter");
  await expect.poll(() => node.zone().reference.size.width as number).toBe(1.6);
  const canvas = () =>
    node.zone().surfaces.find((s: { role: string }) => s.role === "canvas.screen").placement.plane as {
      origin: { x: number; y: number };
    };
  const [set, lies] = [structuredClone(reference()), structuredClone(canvas())];
  const kinds = page.getByRole("group", { name: "The room is arranged around" });
  const puts = node.sent.length;
  await kinds.getByRole("button", { name: "TV", exact: true }).click();
  await kinds.getByRole("button", { name: "Desk" }).click();
  await expect.poll(() => reference().kind).toBe("desk");
  expect(node.sent.length).toBe(puts + 1);
  await kinds.getByRole("button", { name: "TV", exact: true }).click();
  await expect.poll(reference).toEqual(set);
  expect(canvas()).toEqual(lies);
  await undo(page);
  await expect.poll(() => reference().kind).toBe("desk");
  await undo(page);
  await expect.poll(reference).toEqual(set);
  // The canvas still goes where the TV goes
  await page.getByLabel("Turned, °").fill("0");
  await page.getByLabel("Turned, °").press("Enter");
  const from = (point: { x: number; y: number }) =>
    Math.max(Math.abs(point.x - (placed.x - 0.8)), Math.abs(point.y - placed.y));
  await expect.poll(() => from(canvas().origin)).toBeLessThan(0.001);

  await page.getByRole("button", { name: "Test on the lights…" }).click();
  await page.getByRole("button", { name: "Light them" }).click();
  const tests = () => node.sent.filter((s) => s.path.endsWith("/test")).map((s) => s.body.pattern as string);
  expect(tests()).toEqual([]);
  for (const name of ["Left to right", "Front to back", "Floor to ceiling"]) {
    await page.getByRole("button", { name }).click();
  }
  await expect.poll(tests).toEqual(["left_right", "front_back", "floor_ceiling"]);
  expect(problems).toEqual([]);
});

test("segments are split, reset and changed from the keyboard, but not while typing", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page, {
    // The node's own Reset: one layer in place of the scene's
    answer: ({ path }) => {
      if (path !== "/show/reset") return undefined;
      const roles = node.state.show.scenes[0].layers_by_role;
      roles["strip.main"] = [{ ...roles["strip.main"][0], name: "Reset" }];
      node.state.show.revision++;
      return {};
    },
  });
  await page.goto("/#/scenes/edit");
  await expect(rows(page)).toHaveCount(3);

  // Typing is typing
  const name = page.getByLabel("Segment name");
  await name.click();
  for (const key of ["Delete", "[", "]", "ControlOrMeta+d", "Escape"]) await page.keyboard.press(key);
  await expect(rows(page)).toHaveCount(3);
  await expect(name).toBeVisible();
  await expect(page.getByLabel("Brightness, %")).toHaveValue("100");

  await page.getByRole("heading", { name: "FOLO" }).click();
  await page.keyboard.press("ControlOrMeta+d");
  await expect(rows(page)).toHaveCount(4);
  // Delete is for the segment whose row has the focus
  await page.keyboard.press("Delete");
  await expect(rows(page)).toHaveCount(4);
  await page.getByRole("button", { name: /^Select /, pressed: true }).focus();
  await page.keyboard.press("Delete");
  await expect(rows(page)).toHaveCount(3);
  await undo(page);
  await expect(rows(page)).toHaveCount(4);
  await page.keyboard.press("Escape");
  await expect(page.getByText("Pick a segment from the list")).toBeVisible();

  // Asked twice, in a button that keeps its size
  await page.getByLabel("Segments to split into").fill("5");
  const split = page.getByRole("button", { name: "Auto split" });
  const width = (await split.boundingBox())?.width;
  await split.click();
  const sure = page.getByRole("button", { name: "Replace all?" });
  expect((await sure.boundingBox())?.width).toBe(width);
  await sure.click();
  await expect(rows(page)).toHaveCount(5);
  await undo(page);
  await expect(rows(page)).toHaveCount(4);

  await page.getByRole("button", { name: "Reset all" }).click();
  await page.getByRole("button", { name: "Confirm reset" }).click();
  await expect
    .poll(() => node.sent.filter((s) => s.path === "/show/reset").map((s) => s.body))
    .toEqual([{ zones: [node.zone().id] }]);
  await expect.poll(() => node.layers().map((l) => (l as { name: string }).name)).toEqual(["Reset"]);
  await undo(page);
  await expect(rows(page)).toHaveCount(4);
  await expect.poll(() => node.layers()).toHaveLength(4);
  // Each kind is added
  await page.getByRole("button", { name: "+ Mids" }).click();
  await expect.poll(() => node.layers().map((l) => (l as { name: string }).name)).toContain("Mids 2");
  // Every segment has a row of its own from the start
  await page.getByRole("button", { name: "+ Highs" }).click();
  await expect.poll(() => node.layers().every((l: { lane: number }) => l.lane >= 0)).toBe(true);
  expect(problems).toEqual([]);
});

test("there is no room for a kind on a strip of one LED", async ({ page }) => {
  await parityNode(page, {
    tweak: (state) => (state.zones.zones[0].surfaces[0].resolution.width = 1),
  });
  await page.goto("/#/scenes/edit");
  await page.getByRole("button", { name: "+ Mids" }).click();
  await expect(page.getByText("No room on the strip for another segment")).toBeVisible();
  await expect(rows(page)).toHaveCount(3);
});

test("the inspector's bands, solo, colours and help change the segment", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  const first = () => node.layers()[0];
  await page.getByRole("group", { name: "Frequency band presets" }).getByRole("button", { name: "Presence" }).click();
  await expect.poll(() => [first().params.freq_lo, first().params.freq_hi]).toEqual([4000, 6000]);
  await page.getByRole("button", { name: "Solo", exact: true }).click();
  await expect.poll(() => first().solo).toBe(true);
  await page.getByRole("switch", { name: "Bass on" }).uncheck({ force: true });
  await expect.poll(() => first().enabled).toBe(false);

  await page.getByRole("button", { name: "Remove color 1", exact: true }).click();
  await page.getByRole("button", { name: "Add color", exact: true }).click();
  await page.getByRole("button", { name: "⇄ Reverse" }).click();
  await expect.poll(() => first().params.palette).toEqual(["#4B00FF", "#4B00FF", "#000080"]);

  await page.getByRole("group", { name: "Mode" }).getByRole("button", { name: "Scan" }).click();
  await expect(page.getByText("An eye bounces between the ends")).toBeVisible();
  await expect(page.getByLabel("Eye size, %")).toBeVisible();
  const triggers = page.getByRole("group", { name: "Trigger" });
  await triggers.getByRole("button", { name: "Beat" }).click();
  await page.getByRole("group", { name: "Flash every" }).getByRole("button", { name: "1 bar" }).click();
  await expect.poll(() => first().params.beats).toBe(4);
  expect(problems).toEqual([]);
});

test("the meters follow the levels, and hits thresholds come back from the average", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  await expect(rows(page)).toHaveCount(3);
  node.levels({ "1": [-20.04, 0.857, -40] });
  await expect(page.getByText("-20.0 dB | 86% out")).toBeVisible();
  const triggers = page.getByRole("group", { name: "Trigger" });
  await triggers.getByRole("button", { name: "Hits" }).click();
  await expect(page.getByLabel("Above avg, dB")).toHaveValue("4");
  await triggers.getByRole("button", { name: "Level" }).click();
  await expect(page.getByLabel("Threshold, dB")).toHaveValue("-36");
  await expect(page.getByLabel("Full at, dB")).toHaveValue("-28");
  expect(problems).toEqual([]);
});

test("the track and the strip say what is under the pointer, and a click beside it all deselects", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "a finger doesn't hover");
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/#/scenes/edit");
  await expect(rows(page)).toHaveCount(3);
  const track = page.getByLabel("Segment track");
  await track.scrollIntoViewIfNeeded();
  const box = await track.boundingBox();
  if (!box) throw new Error("not shown");
  const led = (n: number): number => 10 + ((n + 0.5) * (box.width - 20)) / 60;
  await track.hover({ position: { x: led(10), y: 18 } });
  await expect(page.getByText("LED 10 · Bass")).toBeVisible();
  await page.mouse.down();
  await page.mouse.move(box.x + led(15), box.y + 18, { steps: 4 });
  await expect(page.getByText("Bass · LED 5–24 (20) · row 1")).toBeVisible();
  await page.mouse.up();
  await expect.poll(() => node.layers()[0].region).toEqual({ kind: "cells", start: 5, end: 24 });

  await page.getByLabel("LED strip").hover({ position: { x: led(22), y: 20 } });
  await expect(page.getByText("LED 22 · Bass, Mids")).toBeVisible();
  // One after the other, and round again
  for (const name of ["Mids", "Bass"]) {
    await page.getByLabel("LED strip").click({ position: { x: led(22), y: 20 } });
    await expect(page.getByRole("button", { name: `Select ${name}` })).toHaveAttribute("aria-pressed", "true");
  }
  const empty = (await track.boundingBox())?.height ?? 0;
  await track.click({ position: { x: led(30), y: empty - 12 } });
  await expect(page.getByText("Pick a segment from the list")).toBeVisible();

  const spectrum = page.getByLabel("Spectrum with the segments' frequency and level boxes");
  const readout = page.getByText(/Hz · -\d+ dB/);
  const size = await spectrum.boundingBox();
  if (!size) throw new Error("not shown");
  await spectrum.hover({ position: { x: size.width * 0.3, y: 200 } });
  const right = await readout.boundingBox();
  await spectrum.hover({ position: { x: size.width * 0.8, y: 200 } });
  const left = await readout.boundingBox();
  expect(Number(right?.x)).toBeGreaterThan(size.x + size.width / 2);
  expect(Number(left?.x)).toBeLessThan(size.x + size.width / 2);
  expect(problems).toEqual([]);
});

test("presets apply to every segment, or without their range", async ({ page }) => {
  await beside(page);
  const problems = problemsOf(page);
  const node = await parityNode(page);
  const modes = () => node.layers().map((l: { params: { mode: string } }) => l.params.mode);
  await page.goto("/#/scenes/edit");
  await page.getByRole("switch", { name: /keep/i }).check({ force: true });
  await page.getByRole("button", { name: /Bass strobe/ }).click();
  await expect.poll(modes).toEqual(["pulse", "pulse", "spectrum"]);
  expect(node.layers()[0].params).toMatchObject({ freq_lo: 25, trigger: "level" });
  const scopes = page.getByRole("group", { name: "Apply presets to" });
  await scopes.getByRole("button", { name: "All segments" }).click();
  await expect(page.getByText("Applies the motion to every segment.")).toBeVisible();
  await page.getByRole("button", { name: /Bass strobe/ }).click();
  await expect.poll(modes).toEqual(["pulse", "pulse", "pulse"]);
  expect(node.layers()[2].params).toMatchObject({ freq_lo: 2000 });
  await undo(page);
  await expect.poll(modes).toEqual(["pulse", "pulse", "spectrum"]);
  expect(problems).toEqual([]);
});

test("Home shows what plays, controls it, and says when it is offline", async ({ page }) => {
  const problems = problemsOf(page);
  const node = await parityNode(page);
  await page.goto("/");
  const media = { state: "playing", app: "Player", title: "A song", artist: "A band", album: "", art: 0, colors: [] };
  const beat = { bpm: 120, confidence: 1, locked: true, phase: 0, bar_beat: 0 };
  node.live({
    sources: { local: { state: "connected", input: calm, media, beat } },
    zones: { [node.zone().id]: { active: true, ambient: 1, quiet_s: 9 } },
  });
  await expect(page.getByText("100 fps")).toBeVisible();
  // The tempo's dot starts anew on each beat, by opacity alone
  const dot = page.locator(".tempo .dot");
  // Slowed down, so that a busy machine still sees it
  await page.addStyleTag({ content: ".tempo .dot { animation-duration: 60s !important; }" });
  const flashes = () =>
    dot.evaluate((e) =>
      e.getAnimations().flatMap((a) => (a.effect as KeyframeEffect).getKeyframes().flatMap((k) => Object.keys(k))),
    );
  node.live({ sources: { local: { state: "connected", input: calm, media, beat: { ...beat, bar_beat: 1 } } } });
  await expect
    .poll(async () => (await flashes()).filter((k) => !["offset", "computedOffset", "easing", "composite"].includes(k)))
    .toEqual(["opacity", "opacity"]);
  await expect(dot).not.toHaveClass(/first/);
  await page.getByRole("button", { name: /A song · A band/ }).click();
  await expect(page.getByRole("button", { name: "Music", exact: true })).toBeInViewport();
  for (const name of ["Previous track", "Play or pause", "Next track"])
    await page.getByRole("button", { name }).click();
  await expect
    .poll(() => node.sent.filter((s) => s.path === "/sources/local/media/control").map((s) => s.body.action as string))
    .toEqual(["previous", "play_pause", "next"]);
  await page.getByRole("switch", { name: /Ambient light on pause/ }).uncheck({ force: true });
  await expect.poll(() => node.zone().ambient.on_pause).toBe(false);
  for (const [name, mode] of [
    ["Off", "off"],
    ["On", "on"],
  ] as const) {
    await page.getByRole("group", { name: "Audio reactive" }).getByRole("button", { name, exact: true }).click();
    await expect.poll(() => node.zone().reactive).toBe(mode);
  }

  await node.drop();
  await expect(page.getByText("Offline").first()).toBeVisible();
  await expect(page.getByText("– fps")).toBeVisible();
  expect(problems).toEqual([]);
});

test("a change that can't be saved says so, and is sent again", async ({ page }) => {
  let broken = true;
  const node = await parityNode(page, {
    answer: ({ method, path }) =>
      broken && method === "PUT" && path.startsWith("/zones/")
        ? { status: 500, json: { error: { code: "internal", message: "the disk is full" } } }
        : undefined,
  });
  await page.goto("/");
  await page.getByRole("group", { name: "Audio reactive" }).getByRole("button", { name: "Off" }).click();
  await expect(page.getByText("Save failed")).toBeVisible();
  expect(node.zone().reactive).toBe("on");
  broken = false;
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("Save failed")).toHaveCount(0);
  expect(node.zone().reactive).toBe("off");
});

test("the ambient light takes any colour, a style and a brightness", async ({ page }) => {
  const node = await parityNode(page);
  // Its card folds like the others, and opens again for Home's indicator
  await page.goto("/#/zones");
  await page.getByRole("button", { name: "Edit" }).click();
  const card = page.getByRole("button", { name: "Ambient light", exact: true });
  await card.click();
  await expect(card).toHaveAttribute("aria-expanded", "false");
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Home" }).click();
  await page.getByRole("button", { name: "Ambient light settings" }).click();
  await expect(card).toHaveAttribute("aria-expanded", "true");
  const ambient = () => node.zone().ambient;
  await page.getByLabel("Custom ambient color").fill("#123456");
  await page.getByRole("button", { name: "Breathe" }).click();
  await page.getByLabel("Brightness, %").fill("50");
  await page.getByLabel("Brightness, %").press("Enter");
  await expect.poll(ambient).toMatchObject({ color: "#123456", style: "breathe" });
  await expect.poll(() => ambient().level as number).toBeCloseTo(0.2176, 3);
  await page.getByRole("group", { name: "Reactive mode" }).getByRole("button", { name: "Off" }).click();
  await expect.poll(() => node.zone().reactive).toBe("off");
});

test("the input is listed again on request, and its gain is reset", async ({ page }) => {
  let scans = 0;
  const node = await parityNode(page, {
    answer: ({ path }) => {
      if (path !== "/sources/local/inputs") return undefined;
      scans++;
      const apps = [{ exe: "player.exe", name: "Player", active: true }];
      return { json: { default_output: "Speakers", outputs: [], inputs: [], apps, screens: [], media: true } };
    },
  });
  await page.goto("/#/sources");
  node.live({ sources: { local: { state: "connected", input: { ...calm, clip: true } } } });
  await expect(page.locator("option", { hasText: "Player · playing" }).first()).toBeAttached();
  await expect(page.getByText("-6 dB")).toBeVisible();
  await expect(page.getByText("-30 dB")).toBeVisible();
  const before = scans;
  await page.getByRole("button", { name: "Rescan" }).click();
  await expect.poll(() => scans).toBeGreaterThan(before);
  const saved = () => node.state.sources.sources.find((s: { id: string }) => s.id === "local")?.inputs.audio;
  await page.getByLabel("Gain, dB").fill("90");
  await page.getByLabel("Gain, dB").press("Enter");
  await expect.poll(() => saved()?.gain as number).toBe(24);
  await page.getByRole("button", { name: "Reset gain" }).click();
  await expect.poll(() => saved()?.gain as number).toBe(0);
  await page.getByRole("switch", { name: "Auto level" }).check({ force: true });
  await expect.poll(() => saved()?.auto_level as boolean).toBe(true);
});

test("nothing on the page moves at rest, and previews stand still under reduced motion", async ({ page, isMobile }) => {
  await beside(page);
  await parityNode(page);
  for (const route of ["/", "/#/scenes", "/#/scenes/edit", "/#/zones", "/#/devices"]) {
    await page.goto(route);
    await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
    await page.mouse.move(0, 0);
    await expect
      .poll(() => page.evaluate(() => document.getAnimations().filter((a) => a.playState === "running").length))
      .toBe(0);
  }
  await page.goto("/#/scenes/edit");
  const tile = page.getByRole("button", { name: /Bass strobe/ });
  const running = () =>
    page.evaluate(
      () =>
        document.getAnimations().filter((a) => {
          const time = a.effect?.getComputedTiming();
          return a.playState === "running" && Number(time?.duration) > 1;
        }).length,
    );
  if (!isMobile) {
    await tile.hover();
    await expect.poll(running).toBeGreaterThan(0);
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await tile.hover();
  await expect.poll(running).toBe(0);
});
