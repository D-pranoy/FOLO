import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

// Names, roles, focus and keys (docs/architecture/ui.md#accessibility), asked
// the way assistive technology does: through Playwright's role queries

interface Layer {
  id: string;
  name: string;
  lane: number;
  region: { start: number; end: number };
  params: { freq_lo: number; freq_hi: number; threshold: number; ceiling: number };
}

interface State {
  flash_warning: object;
  show: { revision: number; scenes: { layers_by_role: Record<string, Layer[]> }[] };
  zones: {
    revision: number;
    zones: { id: string; name: string; targets: unknown[]; surfaces: { master: number }[] }[];
  };
  providers: object;
}

const wled = {
  id: "w1",
  kind: "wled",
  name: "Desk strip",
  enabled: true,
  rate_hz: 60,
  output: "element",
  settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
};

const hyperion = {
  id: "h1",
  kind: "hyperion",
  name: "Wall",
  enabled: true,
  rate_hz: 30,
  output: "element",
  settings: { kind: "hyperion", host: "hyperion.test", http_port: 8090, flatbuffers_port: 19400, instance: 0 },
};

const strip = {
  id: "strip",
  name: "Desk strip",
  kind: "line",
  provider: { instance: "w1", target: "strip" },
  geometry: {
    kind: "line",
    path: [
      { x: -1, y: 1, z: 1 },
      { x: 1, y: 1, z: 1 },
    ],
    count: 60,
    positions: [],
  },
  capabilities: {},
  calibration: {},
};

const packFile = (path: string): object =>
  JSON.parse(readFileSync(new URL(`../../packs/folo/${path}`, import.meta.url), "utf8")) as object;

/** A node that keeps the show and the zone it is sent, and can be told to refuse them. */
async function node(page: Page, presets: object[] = [], answered = true) {
  const now = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;
  now.providers = { ...now.providers, providers: [wled, hyperion] };
  if (!answered) now.flash_warning = { answered: false, held: true, limiter: false, answered_at: 0 };
  const zone = now.zones.zones[0];
  if (!zone) throw new Error("the fixture has a zone");
  zone.targets = [strip];
  const server = { refuse: false, saves: 0, posts: [] as string[] };
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/system/flash-warning") {
      const { limiter } = request.postDataJSON() as { limiter: boolean };
      now.flash_warning = { answered: true, held: false, limiter, answered_at: 1766600000 };
      return route.fulfill({ json: now.flash_warning });
    }
    if (request.method() === "POST") server.posts.push(path);
    if (request.method() === "PUT" && server.refuse) {
      return route.fulfill({ status: 500, json: { error: { code: "internal", message: "no" } } });
    }
    if (path === "/show" && request.method() === "PUT") {
      server.saves++;
      now.show = { ...(request.postDataJSON() as State["show"]), revision: now.show.revision + 1 };
      return route.fulfill({ json: now.show });
    }
    if (path === `/zones/${zone.id}` && request.method() === "PUT") {
      Object.assign(zone, request.postDataJSON());
      now.zones.revision++;
      return route.fulfill({ json: zone });
    }
    if (path === "/zones") return route.fulfill({ json: now.zones });
    if (path === "/providers/w1/admin/info") {
      return route.fulfill({ json: { name: "Desk strip", on: true, bri: 128, leds: { count: 60 }, segments: [] } });
    }
    if (path === "/providers/h1/admin/instances") {
      const instances = [
        { instance: 0, name: "Desk", running: true },
        { instance: 1, name: "Shelf", running: true },
      ];
      return route.fulfill({ json: { selected: 0, instances } });
    }
    if (path.startsWith("/providers/h1/admin/")) return route.fulfill({ json: {} });
    if (path.startsWith("/providers/w1/admin/")) return route.fulfill({ json: { current: {}, changes: [] } });
    if (path === "/library/items" && request.url().includes("type=scenes")) return route.fulfill({ json: presets });
    if (path === "/library/packs/folo%2Fcore") return route.fulfill({ json: packFile("core/folo-pack.json") });
    if (path.startsWith("/library") || path === "/sources") return route.fulfill({ json: [] });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return {
    server,
    layer: (i: number) => now.show.scenes[0]?.layers_by_role["strip.main"]?.[i],
    layers: () => now.show.scenes[0]?.layers_by_role["strip.main"] ?? [],
    zone,
  };
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const spectrum = (page: Page) =>
  page.getByRole("application", { name: "Spectrum with the segments' frequency and level boxes" });
const track = (page: Page) => page.getByRole("application", { name: "Segment track" });
/** The editor with its canvases, which are folded on phones until they are asked for. */
async function editor(page: Page): Promise<void> {
  await page.goto("/#/scenes/edit");
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);
  for (const card of ["Spectrum", "LEDs"]) {
    const fold = page.getByRole("heading", { name: card }).getByRole("button");
    // By keyboard, so that a canvas focused next is one the keyboard reached
    if ((await fold.getAttribute("aria-expanded")) === "false") await fold.press("Enter");
  }
}
/**
 * The inspector beside the list: on phones it is a sheet over it, whose keys and focus
 * responsive.spec.ts has. So a phone's browser is as wide as a small tablet here.
 */
async function beside(page: Page): Promise<void> {
  const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
  if (width >= 600) return;
  // Three pixels to each of the page's, which CI's WebKit draws slowly
  test.slow();
  await page.setViewportSize({ width: 640, height });
}
/** What some live region of the page says. */
const said = (page: Page, text: string | RegExp) => page.getByRole("status").filter({ hasText: text });

test("the arrow keys edit a segment on the spectrum and the track, and are saved", async ({ page }) => {
  await beside(page);
  const { server, layer, layers } = await node(page);
  await editor(page);
  const canvas = spectrum(page);
  await expect(canvas).toHaveAccessibleDescription(
    /^Arrow keys move the box.* Escape ends editing\. Selected: Bass, whole box$/,
  );
  await canvas.focus();
  await page.keyboard.press("ArrowUp");
  await expect(said(page, "Bass: 25 Hz to 160 Hz, −49.5 to −14.5 dB")).toHaveCount(1);
  await expect.poll(() => layer(0)?.params.threshold).toBe(-49.5);

  // Its first part after the whole box is the low edge
  await page.keyboard.press("Enter");
  await expect(said(page, "Bass low edge: 25 Hz")).toHaveCount(1);
  await expect(canvas).toHaveAccessibleDescription(/Selected: Bass, low edge$/);
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => layer(0)?.params.freq_lo).toBe(25.7);
  await expect(page.getByLabel("Low, Hz")).toHaveValue("25.7");
  await page.keyboard.press("PageDown");
  await expect(button(page, "Select Mids")).toHaveAttribute("aria-pressed", "true");

  await track(page).focus();
  await page.keyboard.press("Shift+ArrowRight");
  // Over Highs by then, so on a row of its own
  await expect(said(page, "Mids: LED 30 to 49, row 2")).toHaveCount(1);
  await expect(page.getByLabel("First LED, value")).toHaveValue("30");
  await expect.poll(() => layers().map((l) => l.lane)).toEqual([0, 1, 0]);
  await page.keyboard.press("ArrowUp");
  await expect(said(page, "Mids: no row to go to, row 2")).toHaveCount(1);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("ArrowUp");
  await expect(said(page, "Mids: LED 20 to 39, row 1")).toHaveCount(1);
  await expect.poll(() => layers().map((l) => l.lane)).toEqual([0, 0, 0]);

  // Escape ends editing, and the arrows scroll; the next one lets go of the segment
  await page.keyboard.press("Escape");
  await expect(said(page, /^Editing ended/)).toHaveCount(1);
  await expect(track(page)).toHaveAccessibleDescription(/^Enter starts editing.* scroll the page\./);
  await expect(page.getByText(/^Enter starts editing/).and(page.locator(".shown"))).toHaveCount(1);
  await expect(button(page, "Select Mids")).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByLabel("First LED, value")).toHaveValue("20");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: /^Select /, pressed: true })).toHaveCount(0);
  await expect(track(page)).toBeFocused();
  const saves = server.saves;
  await page.keyboard.press("Delete");
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);
  expect(server.saves).toBe(saves);
});

test("a held key speaks once, and Escape takes a pointer's drag back", async ({ page }) => {
  await beside(page);
  await node(page);
  await editor(page);
  await track(page).focus();
  await page.evaluate(() => {
    const heard: string[] = [];
    Object.assign(window, { heard });
    new MutationObserver((changes) => {
      for (const change of changes) {
        const region = (change.target instanceof Element ? change.target : change.target.parentElement)?.closest(
          "[role=status]",
        );
        if (region?.textContent?.includes("LED")) heard.push(region.textContent);
      }
    }).observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  for (let i = 0; i < 15; i++) await page.keyboard.down("ArrowRight");
  await page.keyboard.up("ArrowRight");
  const heard = () => page.evaluate(() => (window as unknown as { heard: string[] }).heard);
  await expect.poll(async () => (await heard()).at(-1)).toBe("Bass: LED 15 to 34, row 2");
  // Over Mids by then, so on a row of its own. A slow machine may let it settle on the way, but never at each press
  expect((await heard()).length).toBeLessThan(5);

  const box = await track(page).boundingBox();
  if (!box) throw new Error("not shown");
  const first = page.getByLabel("First LED, value");
  await expect(first).toHaveValue("15");
  const at = (led: number) => box.x + 10 + ((box.width - 20) * led) / 60;
  await page.mouse.move(at(25), box.y + 52);
  await page.mouse.down();
  await page.mouse.move(at(35), box.y + 52, { steps: 4 });
  await expect(first).not.toHaveValue("15");
  await page.keyboard.press("Escape");
  await expect(first).toHaveValue("15");
  await page.mouse.move(at(40), box.y + 52);
  await page.mouse.up();
  await expect(first).toHaveValue("15");
});

test("after a click the arrow and Page keys scroll, until Enter starts editing", async ({ page }) => {
  const { server, layer } = await node(page);
  await editor(page);
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);
  const at = { x: 60, y: 18 };
  const hint = page.locator(".wrap", { has: track(page) }).locator(".hint");
  const top = () => page.evaluate(() => window.scrollY);
  await track(page).click({ position: at });
  await expect(track(page)).toBeFocused();
  const from = await top();
  for (const key of ["ArrowDown", "ArrowRight", "PageDown"]) await page.keyboard.press(key);
  await expect.poll(top).toBeGreaterThan(from);
  await expect(button(page, "Select Bass")).toHaveAttribute("aria-pressed", "true");
  await expect(track(page)).toHaveAccessibleDescription(/^Enter starts editing.* scroll the page\. Selected: Bass/);
  await expect(hint).toHaveCSS("clip-path", "inset(50%)");
  // Longer than an edit takes to be sent
  await page.waitForTimeout(300);
  expect(server.saves).toBe(0);

  await page.keyboard.press("Enter");
  await expect(track(page)).toHaveAccessibleDescription(/^Left and right move the segment.* Escape ends editing\./);
  await expect(hint).toHaveCSS("clip-path", "none");
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => layer(0)?.region.start).toBe(1);

  // The row it ends on is the last thing it saves
  await expect.poll(() => layer(0)?.lane).toBe(1);
  const saves = server.saves;
  // Over Mids by now, so on the second row
  await track(page).click({ position: { x: 60, y: 52 } });
  await expect(button(page, "Select Bass")).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("ArrowRight");
  await page.waitForTimeout(300);
  expect(server.saves).toBe(saves);
});

test("a click ends editing also while an arrow key is down", async ({ page }) => {
  const { server, layer } = await node(page);
  await editor(page);
  await track(page).focus();
  await page.keyboard.down("ArrowRight");
  await expect.poll(() => layer(0)?.region.start).toBe(1);
  const box = await track(page).boundingBox();
  if (!box) throw new Error("not shown");
  // Highs, by its right end
  await track(page).click({ position: { x: box.width - 60, y: 18 } });
  await expect(button(page, "Select Highs")).toHaveAttribute("aria-pressed", "true");
  // The row it ends on is the last thing the held key saves
  await expect.poll(() => layer(0)?.lane).toBe(1);
  const saves = server.saves;
  await page.keyboard.down("ArrowRight");
  await page.keyboard.up("ArrowRight");
  await page.waitForTimeout(300);
  expect(server.saves).toBe(saves);
});

test("buttons move a segment too, and keep focus where they can't", async ({ page }) => {
  const { layer } = await node(page);
  await editor(page);
  const moves = page.getByRole("group", { name: "Move Bass" });
  const left = moves.getByRole("button", { name: "Left" });
  await expect(left).toHaveAttribute("aria-disabled", "true");
  await moves.getByRole("button", { name: "Right" }).click();
  await expect(left).toHaveAttribute("aria-disabled", "false");
  await expect.poll(() => layer(0)?.region.start).toBe(1);
  await expect(said(page, "Bass: LED 1 to 20, row 2")).toHaveCount(1);
  await left.focus();
  await page.keyboard.press("Enter");
  await expect(left).toHaveAttribute("aria-disabled", "true");
  await expect(left).toBeFocused();

  // A row by button is said, and leaves nothing on the canvas that would go stale
  await moves.getByRole("button", { name: "Row up" }).click();
  await expect(said(page, "Bass: LED 0 to 19, row 1")).toHaveCount(1);
  await expect(page.getByText("Bass: LED 0 to 19, row 1")).toHaveCount(1);
});

test("a zoomed track follows the keys", async ({ page }) => {
  await node(page);
  await editor(page);
  const zoom = page.getByRole("group", { name: "Zoom the track" });
  await zoom.getByRole("button", { name: "Zoom in" }).click();
  await zoom.getByRole("button", { name: "Zoom in" }).click();
  await track(page).focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("PageDown");
  await page.keyboard.press("PageDown");
  await expect(said(page, /^Highs: LED/)).toHaveCount(1);
  // The middle of the view is on it now
  const { width } = (await track(page).boundingBox()) ?? { width: 0 };
  await track(page).hover({ position: { x: width / 2, y: 24 } });
  await expect(page.getByText(/^LED \d+ · Highs$/)).toBeVisible();
});

test("a light is placed by key and by number, inside the room", async ({ page }) => {
  const { zone } = await node(page);
  const path = () => (zone.targets[0] as typeof strip).geometry.path.map((p) => [p.x, p.y]);
  await page.goto(`/#/zones/${zone.id}`);
  const map = page.getByRole("application", { name: "Map of the zone's lights, seen from above" });
  await map.focus();
  await page.keyboard.press("PageDown");
  await expect(said(page, "Desk strip: 1.00 m left, 1.00 m forward")).toHaveCount(1);
  await page.keyboard.press("ArrowLeft");
  await expect.poll(path).toEqual([
    [-1.05, 1],
    [0.95, 1],
  ]);
  const end = page.getByRole("group", { name: "End of Desk strip" });
  await end.getByLabel("back to front, m").fill("9");
  await end.getByLabel("back to front, m").press("Enter");
  await expect(end.getByLabel("back to front, m")).toHaveValue("2.00");
  await expect.poll(path).toEqual([
    [-1.05, 1],
    [0.95, 2],
  ]);
});

test("another section takes focus and names the document", async ({ page, browserName }) => {
  await node(page);
  await page.goto("/");
  await expect(page).toHaveTitle("Home · FOLO");
  const sections = page.getByRole("navigation", { name: "Sections" });
  await sections.getByRole("link", { name: "Devices" }).click();
  await expect(page).toHaveTitle("Devices · FOLO");
  await expect(page.getByText("Devices page")).toBeFocused();

  // WebKit's Tab skips links unless the system says otherwise
  if (browserName !== "chromium") return;
  await page.reload();
  await expect(page.getByRole("heading", { name: "Devices", exact: true })).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(button(page, "Go to the page")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Devices page")).toBeFocused();
});

test("a confirmation takes focus, Escape cancels it, and what opened it has focus again", async ({ page }) => {
  const { server } = await node(page);
  await page.goto("/#/devices");
  const settings = button(page, "Settings on the device").first();
  await settings.click();
  await expect(settings).toHaveAttribute("aria-expanded", "true");
  const region = await settings.getAttribute("aria-controls");
  await expect(page.locator(`[id="${region}"]`)).toBeVisible();

  const remove = button(page, "Remove").first();
  await remove.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("alertdialog", { name: "Confirm the change" });
  await expect(dialog).toHaveAccessibleDescription(/^Remove Desk strip\?/);
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(remove).toBeFocused();
  expect(server.posts).toEqual([]);
});

test("a list of instances keeps the focus, and its button asks", async ({ page }) => {
  await node(page);
  await page.goto("/#/devices");
  await button(page, "Settings on the device").nth(1).click();
  const list = page.getByLabel("Instance");
  await list.focus();
  await list.selectOption("Shelf");
  await expect(list).toBeFocused();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await button(page, "Switch").click();
  await expect(page.getByRole("alertdialog").getByRole("button", { name: "Cancel" })).toBeFocused();
});

test("one Escape disarms Delete, and only the next closes the form around it", async ({ page }) => {
  const item = packFile("effects/scenes/vu-meter.json");
  await node(page, [{ ref: "local/my-presets:vu-meter", pack: "local/my-presets", item }]);
  await page.goto("/#/scenes");
  await page.getByRole("button", { name: /^Details for / }).click();
  // By keyboard: a click gives a button no focus in Safari, and so nothing to give back
  await button(page, "Edit").focus();
  await page.keyboard.press("Enter");
  const name = page.getByLabel("Preset name");
  await expect(name).toBeFocused();
  await name.fill("Evening");
  await button(page, "Delete").focus();
  await page.keyboard.press("Enter");
  await expect(button(page, "Confirm delete")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(page, "Delete")).toBeFocused();
  await expect(name).toHaveValue("Evening");
  await page.keyboard.press("Escape");
  await expect(name).toHaveCount(0);
  await expect(button(page, "Edit")).toBeFocused();
});

test("each step of zone setup starts at its title, and the list at what led away", async ({ page }) => {
  const { zone } = await node(page);
  await page.goto("/#/zones");
  await button(page, "Set up a new zone").click();
  await expect(page.getByRole("heading", { name: "What is this zone for?" })).toBeFocused();
  await button(page, "Cancel").click();
  await expect(button(page, "Set up a new zone")).toBeFocused();
  await button(page, "Edit").first().click();
  await expect(page.getByRole("heading", { name: `Place the lights of ${zone.name}` })).toBeFocused();
  await button(page, "Test on the lights…").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alertdialog").getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(button(page, "Test on the lights…")).toBeFocused();
  await button(page, "Back to the zones").click();
  await expect(button(page, "Edit").first()).toBeFocused();
});

test("focus follows the selection when a segment goes, and Ctrl+Z brings it back", async ({ page }) => {
  await beside(page);
  await node(page);
  await editor(page);
  const remove = button(page, "Delete");
  await remove.focus();
  await page.keyboard.press("Enter");
  const confirm = button(page, "Confirm delete");
  await expect(confirm).toBeFocused();
  await expect(said(page, "Press again: Confirm delete")).toHaveCount(1);
  // By keyboard there is no hurry, and Escape means no
  await page.waitForTimeout(3300);
  await page.keyboard.press("Escape");
  await expect(remove).toBeFocused();
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);

  // Held, Enter only arms it; and armed by a click that gives no focus, it disarms by itself
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await expect(confirm).toBeFocused();
  await page.keyboard.press("Escape");
  await remove.evaluate((element: HTMLElement) => {
    element.blur();
    element.click();
  });
  await expect(confirm).toHaveCount(1);
  await expect(remove).toHaveCount(1);
  await remove.focus();

  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(2);
  await expect(button(page, "Select Mids")).toBeFocused();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(page.getByRole("button", { name: /^Select / })).toHaveCount(3);
  await expect(button(page, "Select Mids")).toBeFocused();
});

test("Delete removes a segment only from its row or a canvas", async ({ page }) => {
  await beside(page);
  await node(page);
  await editor(page);
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);
  for (const elsewhere of [
    page.getByRole("slider", { name: "Gain" }),
    page.getByRole("switch", { name: "Bass on" }),
    page.getByLabel("Color 1 of 3", { exact: true }),
    button(page, "Solo Bass"),
    button(page, "Fill"),
  ]) {
    await elsewhere.focus();
    await page.keyboard.press("Delete");
  }
  await page.getByRole("heading", { name: "FOLO" }).click();
  await page.keyboard.press("Delete");
  await expect(rows).toHaveCount(3);

  // The row's own segment, not the selected one
  await button(page, "Select Mids").focus();
  await page.keyboard.press("Delete");
  await expect(button(page, "Select Mids")).toHaveCount(0);
  await expect(button(page, "Select Bass")).toHaveAttribute("aria-pressed", "true");
  await expect(button(page, "Select Highs")).toBeFocused();
  await track(page).click({ position: { x: 60, y: 18 } });
  await page.keyboard.press("Delete");
  await expect(rows).toHaveCount(1);
  await expect(track(page)).toBeFocused();
});

test("shortcuts keep out of fields, and the brackets can be turned off", async ({ page }) => {
  await beside(page);
  const { zone } = await node(page);
  await editor(page);
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);
  await page.getByLabel("Segment name").focus();
  for (const key of ["Delete", "Escape", "ControlOrMeta+d", "ControlOrMeta+z"]) await page.keyboard.press(key);
  await expect(rows).toHaveCount(3);
  await expect(button(page, "Select Bass")).toHaveAttribute("aria-pressed", "true");

  await page.goto("/#/");
  const percent = page.getByLabel("Brightness, %").first();
  await expect(percent).toHaveValue("100");
  await percent.focus();
  await page.keyboard.press("[");
  await expect(percent).toHaveValue("100");
  await page.getByRole("heading", { name: "FOLO" }).click();
  await page.keyboard.press("[");
  await expect(percent).toHaveValue("95");
  await expect.poll(() => zone.surfaces[0]?.master).toBeLessThan(1);
  await button(page, "Settings").click();
  await page.getByRole("switch", { name: "Change the brightness with the [ and ] keys" }).uncheck({ force: true });
  await page.keyboard.press("[");
  await expect(percent).toHaveValue("95");
});

test("a failed save is said, and so is its recovery", async ({ page }) => {
  const { server } = await node(page);
  await page.goto("/#/scenes/edit");
  server.refuse = true;
  await button(page, "Add segment").click();
  await expect(said(page, "Save failed")).toHaveCount(1);
  server.refuse = false;
  await button(page, "Retry").click();
  await expect(said(page, "Changes saved")).toHaveCount(1);
});

test("the zone bar says what changes, not what it opens with", async ({ page }) => {
  const { zone } = await node(page);
  let send: (label?: string) => void = () => undefined;
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    send = (label) => {
      const input = {
        state: "ok",
        label,
        rate: 48000,
        channels: 2,
        packets_per_s: 100,
        delay_ms: 10,
        glitches: 0,
        peaks_db: [-6, -9],
        clip: false,
        gain_db: 0,
        auto_gain_db: 0,
      };
      const id = (zone.surfaces[0] as { sources?: string[] }).sources?.[0] ?? "local";
      const data = { sources: { [id]: { state: "connected", ...(label ? { input } : {}) } }, zones: {}, providers: {} };
      ws.send(JSON.stringify({ type: "status", data }));
    };
    ws.onMessage((message) => {
      if (String(message).includes("input:")) send("Speakers");
    });
  });
  await page.goto("/");
  await expect(page.getByText("Speakers", { exact: true })).toHaveCount(1);
  await page.waitForTimeout(2000);
  await expect(said(page, /Speakers|Lights on|No audio/)).toHaveCount(0);
  send("Microphone");
  await expect(said(page, "Microphone")).toHaveCount(1);
  send();
  await expect(said(page, "No audio")).toHaveCount(1);
});

test("everything that can be pressed has a name, and what folds says what it folds", async ({ page }) => {
  await node(page);
  const controls = "button|link|switch|slider|textbox|searchbox|spinbutton|combobox";
  for (const section of ["", "scenes", "scenes/edit", "zones", "sources", "devices", "system"]) {
    // Loaded anew: a change of the hash alone starts no load, so there would be no idle network to wait for
    await page.goto("about:blank");
    await page.goto(`/#/${section}`);
    await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
    // The page behind the section has had its answers
    await page.waitForLoadState("networkidle");
    // One look at all of them, as one may still appear between two: `- button "Name"`, or `- button` without one
    const seen = (await page.locator("body").ariaSnapshot()).split("\n");
    const found = seen.filter((line) => new RegExp(`^\\s*- '?(${controls})\\b`).test(line));
    expect(found.length, `controls of #/${section}`).toBeGreaterThan(8);
    const unnamed = found.filter((line) => !new RegExp(`^\\s*- '?(${controls}) "\\s*[^"\\s]`).test(line));
    expect(unnamed, `without a name in #/${section}`).toEqual([]);
    const loose = await page.evaluate(() => {
      const ids = [...document.querySelectorAll("[id]")].map((e) => e.id);
      return {
        folds: [...document.querySelectorAll("[aria-expanded='true']")]
          .filter((e) => !document.getElementById(e.getAttribute("aria-controls") ?? ""))
          .map((e) => e.textContent),
        canvases: [...document.querySelectorAll("canvas:not([aria-hidden])")].filter((e) => !e.ariaLabel).length,
        twice: ids.filter((id, i) => ids.indexOf(id) !== i),
      };
    });
    expect(loose, `#/${section}`).toEqual({ folds: [], canvases: 0, twice: [] });
  }
});

test.describe("in a browser that has not been set up", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("going to the page never leads past the first run and its warning", async ({ page }) => {
    await node(page, [], false);
    await page.goto("/");
    const skip = button(page, "Go to the page");
    const warning = page.getByRole("heading", { name: "Flashing lights" });
    await expect(button(page, "Skip setup")).toBeVisible();
    const welcome = page.getByRole("heading", { level: 2 }).first();
    await expect(welcome).toBeFocused();
    await skip.focus();
    await page.keyboard.press("Enter");
    await expect(welcome).toBeFocused();
    await expect(page.getByText("Home page")).toHaveCount(0);

    await button(page, "Skip setup").click();
    await expect(warning).toBeFocused();
    await skip.focus();
    await page.keyboard.press("Enter");
    await expect(warning).toBeFocused();
    await button(page, "Continue without it").click();
    await expect(page.getByText("Home page")).toBeFocused();
  });
});
