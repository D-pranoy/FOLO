import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

// The state of a node with one zone and a 60-LED strip, captured from the node
// itself; no lights are behind it
const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

interface State {
  show: { revision: number; scenes: { layers_by_role: Record<string, { name: string }[]> }[] };
  zones: { revision: number; zones: Zone[] };
  sources: object;
}

interface Zone {
  id: string;
  reactive: string;
  active: boolean;
  ambient: { color: string };
  surfaces: { master: number; background: string }[];
  beat_offset_ms: number;
  album_colors: boolean;
  flash_limiter: { enabled: boolean };
}

const items = (type: string, ids: string[]) =>
  ids.map((id) => ({
    item: JSON.parse(
      readFileSync(new URL(`../../packs/folo/core/${type}/${id}.json`, import.meta.url), "utf8"),
    ) as object,
  }));
const library: Record<string, unknown> = {
  palettes: items("palettes", ["deep-night", "ocean", "fire"]),
  reactions: items("reactions", ["kick-punch", "bass-strobe", "slow-breathe", "vu-meter"]),
};

interface Saved {
  id: string;
  inputs: {
    audio: { device: string; app: string; app_mode: string; gain: number; auto_level: boolean };
    media: { enabled: boolean };
    screens: never[];
  };
}

const pack = (path: string): object =>
  JSON.parse(readFileSync(new URL(`../../packs/folo/${path}`, import.meta.url), "utf8")) as object;
const core = pack("core/folo-pack.json");
const scenes = ["genres:edm", "genres:jazz", "effects:vu-meter"].map((ref) => {
  const [name, id] = ref.split(":");
  return { ref: `folo/${ref}`, pack: `folo/${name}`, item: pack(`${name}/scenes/${id}.json`) };
});

/** A node that keeps the show document it is sent. */
async function node(
  page: Page,
  tweak: (now: any) => void = () => undefined, // eslint-disable-line @typescript-eslint/no-explicit-any
): Promise<{ names: () => string[]; zone: () => Zone | undefined; source: () => Saved }> {
  const now = structuredClone(state);
  tweak(now);
  const played = (now.zones.zones[0]?.surfaces[0] as { sources?: string[] } | undefined)?.sources?.[0] ?? "local";
  const presets = new Map<string, object>();
  let saved: Saved = {
    id: played,
    inputs: {
      audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
      media: { enabled: true },
      screens: [],
    },
  };
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/library/items") {
      const type = new URL(route.request().url()).searchParams.get("type") ?? "";
      if (type === "scenes") return route.fulfill({ json: [...scenes, ...presets.values()] });
      return route.fulfill({ json: library[type] ?? [] });
    }
    if (path === "/library/packs/folo%2Fcore") return route.fulfill({ json: core });
    if (path.startsWith("/library/packs/local%2Fmy-presets/items/scenes/")) {
      const id = path.split("/").pop() ?? "";
      if (route.request().method() === "DELETE") {
        presets.delete(id);
        return route.fulfill({ status: 204, body: "" });
      }
      const item = route.request().postDataJSON() as object;
      presets.set(id, { ref: `local/my-presets:${id}`, pack: "local/my-presets", item });
      return route.fulfill({ json: item });
    }
    if (path === "/scenes/folo%2Fgenres%3Aedm/apply") {
      const scene = now.show.scenes[0];
      const edm = scenes[0]?.item as { scene: { layers_by_role: Record<string, { name: string }[]> } };
      if (scene) scene.layers_by_role = structuredClone(edm.scene.layers_by_role);
      now.show.revision++;
      return route.fulfill({ json: {} });
    }
    if (path === "/show" && route.request().method() === "PUT") {
      const sent = route.request().postDataJSON() as State["show"];
      now.show = { ...sent, revision: now.show.revision + 1 };
      return route.fulfill({ json: now.show });
    }
    if (path.startsWith("/zones")) {
      const zone = now.zones.zones[0];
      if (zone && route.request().method() === "PUT") {
        Object.assign(zone, route.request().postDataJSON() as Zone);
        now.zones.revision++;
        return route.fulfill({ json: zone });
      }
      if (zone && path.endsWith("/deactivate")) {
        zone.active = false;
        now.zones.revision++;
        return route.fulfill({ json: {} });
      }
      return route.fulfill({ json: now.zones });
    }
    if (path === `/sources/${played}/inputs`) {
      return route.fulfill({
        json: {
          default_output: "Speakers",
          // Two monitors of one model report one name
          outputs: [{ name: "Speakers" }, { name: "Monitor" }, { name: "Monitor" }],
          inputs: [{ name: "Microphone" }],
          apps: [],
          screens: [],
          media: true,
        },
      });
    }
    if (path === `/sources/${played}`) {
      if (route.request().method() === "PUT") {
        saved = route.request().postDataJSON() as Saved;
        return route.fulfill({ json: saved });
      }
      return route.fulfill({ json: saved });
    }
    if (path === "/sources") return route.fulfill({ json: { ...now.sources, sources: [saved] } });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return {
    names: () => now.show.scenes[0]?.layers_by_role["strip.main"]?.map((l) => l.name) ?? [],
    zone: () => now.zones.zones[0],
    source: () => saved,
  };
}

/** On phones the inspector and the editor's tools are sheets, and the canvases are folded. */
const onPhone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 600;

async function openSegment(page: Page, name: string): Promise<void> {
  if (onPhone(page)) await page.getByRole("button", { name: `Select ${name}` }).click();
}

async function openTool(page: Page, title: string): Promise<void> {
  if (onPhone(page)) await page.getByRole("button", { name: title }).click();
}

async function closeSheet(page: Page): Promise<void> {
  if (onPhone(page)) await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();
}

test("segments are listed, edited, saved and brought back", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/#/scenes/edit");
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);

  await page.getByRole("button", { name: "Add segment" }).click();
  await expect(rows).toHaveCount(4);
  await expect.poll(() => server.names().length).toBe(4);
  // The canvases redraw on the next frame, which a busy machine delays
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-music.png`, fullPage: true });

  const clear = page.getByRole("button", { name: "Clear" });
  await clear.click();
  await page.getByRole("button", { name: "Confirm clear" }).click();
  await expect(rows).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(4);
  await expect.poll(() => server.names().length).toBe(4);
  expect(problems).toEqual([]);
});

test("a folded card stays folded", async ({ page }) => {
  await node(page);
  await page.goto("/#/scenes/edit");
  const title = page.getByRole("button", { name: "Segments", exact: true });
  await title.click();
  await expect(title).toHaveAttribute("aria-expanded", "false");
  await page.reload();
  await expect(title).toHaveAttribute("aria-expanded", "false");
});

test("an Undo goes back into the scene it came from", async ({ page }) => {
  let now: any; // eslint-disable-line @typescript-eslint/no-explicit-any
  await node(page, (made) => {
    now = made;
    const other = structuredClone(made.show.scenes[0]);
    other.id = "bbbbbbbb";
    other.layers_by_role["strip.main"] = [{ ...other.layers_by_role["strip.main"][0], id: "0000000b", name: "OnlyB" }];
    made.show.scenes.push(other);
  });
  // The save that empties the scene is answered with another scene playing
  let switched = false;
  await page.route("**/api/v1/show", async (route) => {
    const sent = route.request().postDataJSON();
    if (!switched && sent.scenes[0].layers_by_role["strip.main"].length === 0) {
      sent.active[Object.keys(sent.active)[0] ?? ""] = "bbbbbbbb";
      switched = true;
    }
    sent.revision = now.show.revision + 1;
    now.show = sent;
    await route.fulfill({ json: sent });
  });
  await page.goto("/#/scenes/edit");
  await page.getByRole("button", { name: "Clear" }).click();
  await page.getByRole("button", { name: "Confirm clear" }).click();
  await expect(page.getByRole("button", { name: "Select OnlyB" })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  const names = (i: number) => now.show.scenes[i].layers_by_role["strip.main"].map((l: { name: string }) => l.name);
  await expect.poll(() => names(0)).toHaveLength(3);
  expect(names(1)).toEqual(["OnlyB"]);
});

test("adding a kind keeps a pending Undo and offers its own", async ({ page }) => {
  await node(page);
  await page.goto("/#/scenes/edit");
  const rows = page.getByRole("button", { name: /^Select / });
  await page.getByRole("button", { name: "Clear" }).click();
  await page.getByRole("button", { name: "Confirm clear" }).click();
  await page.getByRole("button", { name: "+ Lows" }).click();
  await expect(rows).toHaveCount(1);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(3);
});

test("two zones of one name can both be picked", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await node(page, (now) => now.zones.zones.push({ ...structuredClone(now.zones.zones[0]), id: "cccccccc" }));
  await page.goto("/");
  const second = page.getByRole("button", { name: /^Music 2 / });
  await second.click();
  await expect(second).toHaveAttribute("aria-pressed", "true");
  // Each says what it plays, and from where
  await expect(second).toContainText("This computer");
  expect(problems).toEqual([]);
});

test("a second finger leaves the first drag its end", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "touch is driven through the Chrome protocol");
  let now: any; // eslint-disable-line @typescript-eslint/no-explicit-any
  await node(page, (made) => (now = made));
  await page.goto("/#/scenes/edit");
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);
  if (onPhone(page)) await page.getByRole("button", { name: "LEDs", exact: true }).click();
  const track = page.getByLabel("Segment track");
  await track.scrollIntoViewIfNeeded();
  const box = await track.boundingBox();
  if (!box) throw new Error("not shown");
  const session = await page.context().newCDPSession(page);
  const at = (f: number, id: number) => ({ x: box.x + box.width * f, y: box.y + 18, id });
  const touch = (type: "touchStart" | "touchEnd", touchPoints: ReturnType<typeof at>[]) =>
    session.send("Input.dispatchTouchEvent", { type, touchPoints });
  await touch("touchStart", [at(0.1, 1)]);
  await touch("touchStart", [at(0.1, 1), at(0.8, 2)]);
  await touch("touchEnd", [at(0.1, 1)]);
  await touch("touchEnd", []);
  // A change made elsewhere reaches the page: nothing is still dragging
  await page.route("**/api/v1/show", async (route) => {
    const sent = route.request().postDataJSON();
    sent.scenes[0].layers_by_role["strip.main"][1].name = "FromNode";
    sent.revision = 50;
    now.show = sent;
    await route.fulfill({ json: sent });
  });
  await page.getByRole("button", { name: "Add segment" }).click();
  await expect(page.getByRole("button", { name: "Select FromNode" })).toBeVisible();
});

test("the inspector edits the selected segment", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/#/scenes/edit");
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);

  await openSegment(page, "Bass");
  await page.getByLabel("Segment name").fill("Kick");
  await expect.poll(() => server.names()[0]).toBe("Kick");
  const triggers = page.getByRole("group", { name: "Trigger" });
  await expect(page.getByRole("group", { name: "Flash every" })).toHaveCount(0);
  await triggers.getByRole("button", { name: "Beat" }).click();
  await expect(page.getByRole("group", { name: "Flash every" })).toBeVisible();
  await triggers.getByRole("button", { name: "Hits" }).click();
  await expect(page.getByLabel("Above avg, dB")).toHaveValue("4");
  await page.getByRole("button", { name: "Ocean" }).click();
  await expect(page.getByLabel("Color 4 of 4", { exact: true })).toHaveValue("#90e0ef");
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-inspector.png`, fullPage: true });

  await page.getByRole("button", { name: "Duplicate" }).click();
  await closeSheet(page);
  await expect(rows).toHaveCount(4);
  await openSegment(page, "Kick copy");
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("button", { name: "Confirm delete" }).click();
  await expect(rows).toHaveCount(3);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(4);
  expect(problems).toEqual([]);
});

test("a cleared name can be typed anew, spaces and all", async ({ page }) => {
  const server = await node(page);
  await page.goto("/#/scenes/edit");
  await openSegment(page, "Bass");
  const name = page.getByLabel("Segment name");
  await name.click();
  await page.keyboard.press("ControlOrMeta+A");
  await page.keyboard.press("Backspace");
  await expect(name).toHaveValue("");
  await page.keyboard.type("Big kick");
  await expect(name).toHaveValue("Big kick");
  await expect.poll(() => server.names()[0]).toBe("Big kick");
  await name.fill("");
  await name.blur();
  await expect.poll(() => server.names()[0]).toBe("Segment");
});

test("presets and range colours change the segments", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await node(page);
  await page.goto("/#/scenes/edit");
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);

  await openTool(page, "Reactive presets");
  const strobe = page.getByRole("button", { name: /^.*Bass strobe/ });
  await strobe.click();
  await expect(strobe).toHaveAttribute("aria-pressed", "true");
  await closeSheet(page);
  await expect(rows.first()).toContainText("Pulse · Hits");

  await openTool(page, "Colours by range");
  await page.getByLabel("All segments: use a palette").selectOption("Fire");
  await expect(page.getByLabel("All segments: color 4 of 4")).toHaveValue("#fff1a0");
  await expect(page.getByText("These segments have different colors")).toHaveCount(0);
  await closeSheet(page);

  await openTool(page, "Reactive presets");
  await page.getByRole("group", { name: "Apply presets to" }).getByRole("button", { name: "As new segment" }).click();
  await page.getByRole("button", { name: /Slow breathe/ }).click();
  await closeSheet(page);
  await expect(rows).toHaveCount(4);
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-presets.png`, fullPage: true });
  expect(problems).toEqual([]);
});

test("applying a preset offers Undo, and two of one name are both listed", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await node(page);
  const reactions = library.reactions as object[];
  await page.route("**/api/v1/library/items?type=reactions", (route) =>
    route.fulfill({ json: [...reactions, reactions[1]] }),
  );
  await page.goto("/#/scenes/edit");
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows.first()).toContainText("Fill");
  await openTool(page, "Reactive presets");
  await expect(page.getByRole("button", { name: /Bass strobe/ })).toHaveCount(2);
  await page
    .getByRole("button", { name: /Bass strobe/ })
    .first()
    .click();
  await closeSheet(page);
  await expect(rows.first()).toContainText("Pulse · Hits");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows.first()).toContainText("Fill");
  await openTool(page, "Reactive presets");
  await page.getByRole("group", { name: "Apply presets to" }).getByRole("button", { name: "As new segment" }).click();
  await page.getByRole("button", { name: /Slow breathe/ }).click();
  await closeSheet(page);
  await expect(rows).toHaveCount(4);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(3);
});

test("the zone's mode, brightness, output and ambient light are saved", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/");

  await page.getByRole("group", { name: "Audio reactive" }).getByRole("button", { name: "Auto" }).click();
  await expect.poll(() => server.zone()?.reactive).toBe("auto");
  // The ambient light is the zone's, under Zones; Home's indicator leads there
  await expect(page.getByRole("heading", { name: "Ambient light" })).toHaveCount(0);
  await page.getByRole("button", { name: "Ambient light settings" }).click();
  await expect(page.getByRole("heading", { name: "Ambient light" })).toBeVisible();
  await expect(page.getByLabel("Switch to ambient light after")).toBeVisible();
  await page.getByRole("button", { name: "Pink" }).click();
  await expect.poll(() => server.zone()?.ambient.color).toBe("#FF3399");
  await page.getByLabel("Background", { exact: false }).fill("#112233");
  await expect.poll(() => server.zone()?.surfaces[0]?.background).toBe("#112233");
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-zones-light.png`, fullPage: true });
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Home" }).click();

  const percent = page.getByLabel("Brightness, %").first();
  await expect(percent).toHaveValue("100");
  await page.getByRole("heading", { name: "FOLO" }).click();
  await page.keyboard.press("[");
  await expect(percent).toHaveValue("95");
  await expect.poll(() => server.zone()?.surfaces[0]?.master).toBeCloseTo(0.893, 2);

  const output = page.getByRole("switch", { name: "Lights" });
  await output.click();
  await expect(output).not.toBeChecked();
  await expect(page.getByText("Lights off", { exact: true })).toBeVisible();

  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-zone.png`, fullPage: true });
  expect(problems).toEqual([]);
});

test("music, audio input and settings are saved", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/");

  await page.getByRole("switch", { name: "Album colors" }).check({ force: true });
  await expect.poll(() => server.zone()?.album_colors).toBe(true);
  await page.getByLabel("Beat timing, ms").fill("40");
  await page.getByLabel("Beat timing, ms").blur();
  await expect.poll(() => server.zone()?.beat_offset_ms).toBe(40);
  await page.getByRole("button", { name: "Reset beat timing" }).click();
  await expect.poll(() => server.zone()?.beat_offset_ms).toBe(0);

  // The audio input is the source's, under Sources
  await expect(page.getByLabel("Listen to", { exact: false })).toHaveCount(0);
  const sections = page.getByRole("navigation", { name: "Sections" });
  await sections.getByRole("link", { name: "Sources" }).click();
  await page.getByLabel("Listen to", { exact: false }).selectOption("in:Microphone");
  await expect.poll(() => server.source().inputs.audio.device).toBe("in:Microphone");
  await sections.getByRole("link", { name: "Home" }).click();

  const settings = page.getByRole("button", { name: "Settings", exact: true });
  await expect(settings).toHaveAttribute("aria-expanded", "false");
  await settings.click();
  await expect(page.getByText("including in people with no history of epilepsy")).toBeVisible();
  await page.getByRole("switch", { name: "Limit flashes in all zones" }).check({ force: true });
  await expect.poll(() => server.zone()?.flash_limiter.enabled).toBe(true);

  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-input.png`, fullPage: true });
  expect(problems).toEqual([]);
});

test("the music panel is that of the source the strip plays", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page, (now) => {
    now.zones.zones[0].surfaces[0].sources = ["bbbbbbbb"];
  });
  await page.goto("/");
  const players = page.getByRole("switch", { name: "Read media players" });
  // A forced click doesn't notice the bottom navigation over it
  await players.evaluate((input) => input.scrollIntoView({ block: "center" }));
  await players.uncheck({ force: true });
  await expect.poll(() => server.source().inputs.media.enabled).toBe(false);
  expect(server.source().id).toBe("bbbbbbbb");
  expect(problems).toEqual([]);
});

test("effects apply, search, and presets are saved and deleted", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/#/scenes");
  const rows = page.getByRole("button", { name: /^Select / });

  const search = page.getByRole("searchbox", { name: "Search effects" });
  await search.fill("house");
  const edm = page.getByRole("button", { name: /^Apply EDM festival/ });
  await expect(page.getByRole("button", { name: /^Apply / })).toHaveCount(1);
  await edm.click();
  await expect(edm).toHaveAttribute("aria-current", "true");
  // The segments it laid are in the editor, and Undo still works from there
  const pages = page.getByRole("navigation", { name: "Scenes" });
  await pages.getByRole("link", { name: "Edit" }).click();
  await expect(rows).not.toHaveCount(3);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(3);
  await pages.getByRole("link", { name: "Gallery" }).click();
  await search.fill("");

  await page.getByRole("button", { name: "Save current" }).click();
  await page.getByLabel("Preset name").fill("Evening");
  await page.getByRole("button", { name: "Save preset" }).click();
  const mine = page.getByRole("button", { name: /^Apply Evening/ });
  await expect(mine).toHaveAttribute("aria-current", "true");

  await page.getByRole("button", { name: "Details for Evening" }).click();
  await page.getByRole("button", { name: "☆ Make default" }).click();
  await expect(mine).toHaveAccessibleName(/default/);
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-effects.png`, fullPage: true });

  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByRole("button", { name: "Delete", exact: true }).first().click();
  await page.getByRole("button", { name: "Confirm delete" }).first().click();
  await expect(mine).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(mine).toHaveAccessibleName(/default/);
  expect(server.names()).toHaveLength(3);
  expect(problems).toEqual([]);
});

test("a flashing effect says so and links to the warning", async ({ page }) => {
  const strobe = {
    ref: "folo/effects:ledfx-strobe",
    pack: "folo/effects",
    item: pack("effects/scenes/ledfx-strobe.json"),
  };
  await node(page);
  await page.route("**/api/v1/library/items?type=scenes", (route) => route.fulfill({ json: [strobe] }));
  await page.goto("/#/scenes");
  await page.getByRole("searchbox", { name: "Search effects" }).fill("strobe");
  await expect(page.getByRole("button", { name: /^Apply .*, flashing$/ })).toBeVisible();
  await page.getByRole("link", { name: /^Flashing: / }).click();
  const warning = page.locator("#photosensitivity-warning");
  await expect(warning).toBeFocused();
  await expect(warning).toContainText("flashing lights can trigger seizures");
});

test("the sections are linked, a reload stays put, and Advanced is remembered", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await node(page);
  await page.goto("/");
  const sections = page.getByRole("navigation", { name: "Sections" });
  await expect(sections.getByRole("link", { name: "Home" })).toHaveAttribute("aria-current", "page");
  await sections.getByRole("link", { name: "Scenes" }).click();
  await expect(page.getByRole("searchbox", { name: "Search effects" })).toBeVisible();
  for (const name of ["Zones", "Sources", "Devices", "System"]) {
    await sections.getByRole("link", { name }).click();
    await expect(page.getByRole("heading", { name })).toBeVisible();
  }
  await page.getByRole("switch", { name: "Advanced" }).check({ force: true });
  await page.reload();
  await expect(page.getByRole("heading", { name: "System" })).toBeVisible();
  await expect(page.getByRole("switch", { name: "Advanced" })).toBeChecked();
  await sections.getByRole("link", { name: "Home" }).click();
  await expect(page.getByRole("heading", { name: "Zones" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(0);
  expect(problems).toEqual([]);
});
