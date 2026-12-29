import { readFileSync } from "node:fs";

import { expect, type Locator, type Page, test } from "@playwright/test";

// The layouts and touch rules of docs/architecture/ui.md#responsive-and-touch-rules
// against a simulated node. The sizes are set here, so one project an engine is enough.
test.beforeEach(async ({ page, browserName }, info) => {
  test.skip(!["desktop-chromium", "tablet-webkit"].includes(info.project.name), "the sizes are set here");
  if (browserName !== "chromium") return;
  // Glass, whatever this machine's own setting is, which Chromium would take
  const session = await page.context().newCDPSession(page);
  const features = [{ name: "prefers-reduced-transparency", value: "no-preference" }];
  await session.send("Emulation.setEmulatedMedia", { features });
});

const read = (path: string): unknown => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
const pack = (path: string): unknown => read(`../../packs/folo/${path}`);

const items = (type: string, ids: string[]) => ids.map((id) => ({ item: pack(`core/${type}/${id}.json`) }));
const library: Record<string, unknown> = {
  palettes: items("palettes", ["deep-night", "ocean", "fire"]),
  reactions: items("reactions", ["kick-punch", "bass-strobe", "slow-breathe", "vu-meter"]),
  scenes: ["genres:edm", "genres:jazz", "effects:vu-meter", "effects:ledfx-strobe"].map((ref) => {
    const [name, id] = ref.split(":");
    return { ref: `folo/${ref}`, pack: `folo/${name}`, item: pack(`${name}/scenes/${id}.json`) };
  }),
};

const point = (x: number, y: number) => ({ x, y, z: 1 });
const light = (id: string, name: string, geometry: object) => ({
  id,
  name,
  kind: geometry && "path" in geometry ? "line" : "point",
  provider: { kind: "wled", instance: "w1", target: id },
  geometry,
  capabilities: {},
  calibration: {},
});

interface Zone {
  active: boolean;
  targets: { id: string; geometry: { position?: { x: number } } }[];
}

interface Node {
  /** The state it serves, for a test to change behind the page's back. */
  now: any; // eslint-disable-line @typescript-eslint/no-explicit-any
  segments: () => string[];
  /** A saved parameter of a segment. */
  param: (name: string, key: string) => unknown;
  zone: () => Zone;
}

/** A node with a zone of three lights, a WLED device and a paired source. */
async function node(page: Page): Promise<Node> {
  const now = structuredClone(read("./fixtures/state.json")) as any; // eslint-disable-line @typescript-eslint/no-explicit-any
  const zone = now.zones.zones[0];
  zone.reactive = "auto";
  zone.targets = [
    light("strip", "Shelf strip above the television", {
      kind: "line",
      path: [point(-0.8, 1.6), point(0.8, 1.6)],
      count: 60,
      positions: [],
    }),
    light("left", "Left lamp", { kind: "point", position: point(-1.5, 0.4) }),
    light("right", "Right lamp", { kind: "point", position: point(1.5, 0.4) }),
  ];
  now.providers.providers = [
    {
      id: "w1",
      kind: "wled",
      name: "Shelf strip above the television",
      enabled: true,
      rate_hz: 60,
      output: "element",
      settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
    },
    {
      id: "h1",
      kind: "hue",
      name: "The bridge in the living room",
      enabled: true,
      rate_hz: 40,
      output: "element",
      settings: { kind: "hue", bridge_id: "001788fffe000001", address: "bridge.test", streaming_mode: "managed" },
    },
  ];
  const source = (id: string, name: string) => ({
    id,
    name,
    role: "owner",
    inputs: {
      audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
      media: { enabled: true },
      screens: [],
    },
  });
  now.sources.sources = [source("aaaaaaaa", "The computer in the living room")];
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/library/items") return route.fulfill({ json: library[url.searchParams.get("type") ?? ""] ?? [] });
    if (path === "/library/packs/folo%2Fcore") return route.fulfill({ json: pack("core/folo-pack.json") });
    if (path === "/providers/discover") {
      return route.fulfill({
        json: [
          { kind: "wled", id: "aabbcc", name: "The shelf strip above the television", address: "192.0.2.14" },
          { kind: "hue", id: "001788fffe000002", name: "The bridge in the hall", address: "192.0.2.15" },
        ],
      });
    }
    if (path === "/providers/h1/admin/entertainment") {
      const area = (id: string, name: string) => ({ id, name, lights: ["Lamp"], in_use_by_another_app: true });
      return route.fulfill({ json: { areas: [area("a1", "Television area"), area("a2", "Dining table")] } });
    }
    if (path === "/providers/w1/admin/info") {
      return route.fulfill({ json: { name: "Shelf strip", leds: { count: 60, lc: 1 }, targets: ["strip"] } });
    }
    if (path === "/show" && request.method() === "PUT") {
      now.show = { ...request.postDataJSON(), revision: now.show.revision + 1 };
      return route.fulfill({ json: now.show });
    }
    if (path.endsWith("/deactivate")) {
      zone.active = false;
      now.zones.revision++;
      return route.fulfill({ json: {} });
    }
    if (path.startsWith("/zones")) {
      if (request.method() !== "PUT") return route.fulfill({ json: now.zones });
      Object.assign(zone, request.postDataJSON());
      now.zones.revision++;
      return route.fulfill({ json: zone });
    }
    if (path.endsWith("/inputs")) {
      return route.fulfill({
        json: {
          default_output: "Speakers",
          outputs: [{ name: "Speakers of the television in the living room (High Definition Audio)" }],
          inputs: [],
          apps: [],
          screens: [{ id: "s1", name: "Built-in display", width: 1920, height: 1080, primary: true }],
          media: true,
        },
      });
    }
    if (path === "/sources/local") return route.fulfill({ json: source("local", "This computer") });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  const layers = () => now.show.scenes[0].layers_by_role["strip.main"];
  return {
    now,
    param: (name, key) => layers().find((l: { name: string }) => l.name === name)?.params[key],
    segments: () => now.show.scenes[0].layers_by_role["strip.main"].map((l: { name: string }) => l.name),
    zone: () => zone,
  };
}

const PAGES = {
  home: "/#/",
  zones: "/#/zones",
  "zone-setup": "/#/zones/93fb610b",
  gallery: "/#/scenes",
  editor: "/#/scenes/edit",
  sources: "/#/sources",
  devices: "/#/devices",
  system: "/#/system",
} as const;

/** What reaches past the side of the page, unless something cuts it off. */
const overflowing = (page: Page): Promise<string[]> =>
  page.evaluate(() => {
    const wide = document.documentElement.clientWidth;
    const clipped = (element: Element | null): boolean =>
      !!element &&
      element !== document.body &&
      (getComputedStyle(element).overflowX !== "visible" || clipped(element.parentElement));
    const found = [...document.body.querySelectorAll("*")]
      .filter((e) => {
        const box = e.getBoundingClientRect();
        return box.width > 0 && (box.right > wide + 1 || box.left < -1) && !clipped(e.parentElement);
      })
      .map((e) => `${e.tagName} ${e.className} ${e.textContent.trim().slice(0, 40)}`);
    if (document.documentElement.scrollWidth > wide) found.push(`the page: ${document.documentElement.scrollWidth}`);
    return found;
  });

/** The controls in `root` that a finger can't hit over 48 by 48 px. */
const small = (root: Locator): Promise<string[]> =>
  root.evaluate((element) => {
    const REACH = 23.5;
    const found: string[] = [];
    for (const control of element.querySelectorAll<HTMLElement>("button, a[href], input, select, textarea, summary")) {
      // A switch or a check box is hit by its label
      const box = control.matches('[type="checkbox"], [type="radio"]') ? control.closest("label") : control;
      if (!box?.checkVisibility() || (control as HTMLButtonElement).disabled) continue;
      const { width, height } = box.getBoundingClientRect();
      if (width >= 2 * REACH && height >= 2 * REACH) continue;
      // Compact to look at, so its padding must take the finger
      box.scrollIntoView({ block: "center" });
      const { left, top } = box.getBoundingClientRect();
      const [x, y] = [left + width / 2, top + height / 2];
      const takes = (dx: number, dy: number): boolean => {
        const hit = document.elementFromPoint(x + dx, y + dy);
        return !!hit && (box.contains(hit) || hit.closest("label")?.control === control);
      };
      if (takes(REACH, 0) && takes(-REACH, 0) && takes(0, REACH) && takes(0, -REACH)) continue;
      const name = control.getAttribute("aria-label") ?? control.textContent.trim();
      found.push(`${control.tagName} "${name}" ${Math.round(width)}×${Math.round(height)}`);
    }
    return found;
  });

/** Opens every card and group of effects, so that what they hold is measured too. */
async function unfold(page: Page): Promise<void> {
  const folds = page.locator('main h2 button[aria-expanded="false"]');
  while (await folds.count()) await folds.first().click();
  const groups = page.locator("main details:not([open]) > summary");
  while (await groups.count()) await groups.first().click();
}

async function settled(page: Page, name: keyof typeof PAGES): Promise<void> {
  await page.goto(PAGES[name]);
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  await expect(page.getByText("Connecting…")).toHaveCount(0);
  if (name === "gallery")
    await expect(page.getByRole("button", { name: /^Apply /, includeHidden: true }).first()).toBeAttached();
}

const box = async (locator: Locator) => {
  const found = await locator.boundingBox();
  if (!found) throw new Error("not shown");
  return found;
};

const SIZES = {
  phone: { viewport: { width: 360, height: 740 }, touch: true },
  tablet: { viewport: { width: 768, height: 1024 }, touch: true },
  desktop: { viewport: { width: 1280, height: 800 }, touch: false },
} as const;

for (const [size, { viewport, touch }] of Object.entries(SIZES)) {
  test.describe(size, () => {
    test.use({ viewport, hasTouch: touch, isMobile: touch });

    for (const name of Object.keys(PAGES) as (keyof typeof PAGES)[]) {
      test(`${name} fits${touch ? ", and fingers hit its controls" : ""}`, async ({ page }, info) => {
        const problems: string[] = [];
        page.on("pageerror", (error) => problems.push(error.message));
        await node(page);
        await settled(page, name);
        await page.screenshot({
          path: `screenshots/responsive/${info.project.name}-${size}-${name}.png`,
          fullPage: true,
        });
        await unfold(page);
        expect(await overflowing(page)).toEqual([]);
        if (touch) expect(await small(page.locator("body"))).toEqual([]);
        expect(problems).toEqual([]);
      });
    }
  });
}

/** Every step of the wizards, as this browser would keep it. */
const STEPS: [name: string, address: string, stored: object][] = [
  ...["role", "audio", "lights", "zone", "scene", "add"].map((at): [string, string, object] => [
    `first run, ${at}`,
    "/",
    { controller: { at, done: ["welcome", "warning"] } },
  ]),
  ...["type", "name", "lights", "place", "test", "on", "scene"].map((at): [string, string, object] => [
    `create a zone, ${at}`,
    "/#/setup/create-zone",
    { "create-zone": { at }, "create-zone-draft": { name: "Shelf", zone: "93fb610b" } },
  ]),
  ["add WLED, find", "/#/setup/add-wled", {}],
  ["add WLED, check", "/#/setup/add-wled", { "add-wled": { at: "check" }, "add-wled-draft": { provider: "w1" } }],
  ["add a source, how", "/#/setup/add-source", {}],
  ["add a source, join", "/#/setup/add-source", { "add-source": { at: "join" } }],
  ["screen sync, screen", "/#/setup/screen-sync", {}],
  ["pair a bridge, find", "/#/setup/pair-hue", {}],
  ["pair a bridge, button", "/#/setup/pair-hue", { "pair-hue-draft": { instance: "h1" } }],
];

for (const [size, { viewport, touch }] of Object.entries(SIZES)) {
  test.describe(`wizards on a ${size}`, () => {
    test.use({ viewport, hasTouch: touch, isMobile: touch });

    test(`each step fits${touch ? ", and fingers hit its controls" : ""}`, async ({ page }, info) => {
      // Many pages, one after the other
      test.setTimeout(300_000);
      const problems: string[] = [];
      page.on("pageerror", (error) => problems.push(error.message));
      await node(page);
      await page.goto("/");
      const wizard = page.locator(".wizard");
      for (const [name, address, stored] of STEPS) {
        const setUp = { controller: { done: ["warning"], closed: true }, ...stored };
        await page.evaluate((value) => localStorage.setItem("folo.wizards", value), JSON.stringify(setUp));
        await page.goto("about:blank");
        await page.goto(address);
        await expect(wizard, name).toBeVisible();
        await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
        const search = wizard.getByRole("button", { name: "Search the network" });
        if (await search.count()) {
          await search.click();
          await expect(
            wizard.getByRole("button", { name: /The bridge in the hall|Search again/ }).first(),
          ).toBeVisible();
        }
        await page.screenshot({
          path: `screenshots/responsive/${info.project.name}-${size}-${name.replace(/[ ,]+/g, "-")}.png`,
          fullPage: true,
        });
        expect.soft(await overflowing(page), name).toEqual([]);
        // A button too low for its text would show it over the next one
        const cut = await wizard.evaluate((element) =>
          [...element.querySelectorAll("button")]
            .filter((button) => button.scrollHeight > button.clientHeight + 2)
            .map((button) => button.textContent.trim()),
        );
        expect.soft(cut, name).toEqual([]);
        if (touch) expect.soft(await small(page.locator("body")), name).toEqual([]);
      }
      expect(problems).toEqual([]);
    });

    test(`Hue screens fit in their pages${touch ? ", and fingers hit their controls" : ""}`, async ({ page }, info) => {
      await node(page);
      const wizard = page.locator(".wizard");
      const fits = async (name: string): Promise<void> => {
        await page.screenshot({
          path: `screenshots/responsive/${info.project.name}-${size}-${name}.png`,
          fullPage: true,
        });
        expect.soft(await overflowing(page), name).toEqual([]);
        if (touch) expect.soft(await small(page.locator("body")), name).toEqual([]);
      };
      await settled(page, "devices");
      await page.getByRole("button", { name: "Who uses it" }).click();
      await expect(page.getByText("Television area", { exact: false }).first()).toBeVisible();
      await fits("hue-use");
      await page.getByRole("button", { name: "Pair a Hue bridge" }).click();
      await expect(wizard.getByRole("heading")).toBeInViewport();
      await fits("hue-pair");
      await settled(page, "zone-setup");
      await page.getByRole("group", { name: "Hue sync" }).getByRole("button", { name: "Two-way" }).click();
      await expect(wizard.getByRole("radio", { name: /Television area/ })).toBeVisible();
      await fits("hue-sync-area");
    });
  });
}

test.describe("on a phone", () => {
  test.use({ viewport: SIZES.phone.viewport, hasTouch: true, isMobile: true });

  test("the sections are at the foot of the screen, and a new one starts at its top", async ({ page }) => {
    await node(page);
    await settled(page, "gallery");
    const nav = page.getByRole("navigation", { name: "Sections" });
    const { y, height, width } = await box(nav);
    expect(y + height).toBeCloseTo(SIZES.phone.viewport.height, 0);
    expect(width).toBe(SIZES.phone.viewport.width);
    await page.evaluate(() => scrollTo(0, 9999));
    await nav.getByRole("link", { name: "Home" }).tap();
    await expect(page.getByRole("heading", { name: "Zones" })).toBeVisible();
    expect(await page.evaluate(() => scrollY)).toBe(0);
  });

  test("an edit on its way doesn't move the page under the finger", async ({ page }) => {
    const server = await node(page);
    // Fills the header's first line, and no more
    server.now.info.name = "Den";
    await settled(page, "zone-setup");
    const map = page.getByLabel("Map of the zone's lights, seen from above");
    const before = await box(map);
    expect(await overflowing(page)).toEqual([]);
    await page.route("**/api/v1/zones/*", () => undefined);
    await map.focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("PageDown");
    await page.keyboard.press("ArrowRight");
    await expect(page.getByText("Unsaved", { exact: true })).toBeVisible();
    expect((await box(map)).y).toBe(before.y);
  });

  test("signing in and the other controllers fit, and fingers hit their controls", async ({ page }, info) => {
    await node(page);
    await settled(page, "system");
    const menu = page.locator("header").getByRole("button").first();
    await menu.tap();
    const list = page.getByRole("group", { name: "Controllers" });
    await expect(list).toBeFocused();
    expect(await overflowing(page)).toEqual([]);
    expect(await small(page.locator("body"))).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);

    await page.route("**/api/v1/state", (route) =>
      route.fulfill({ status: 401, json: { error: { code: "unauthorized", message: "a key is needed" } } }),
    );
    await page.reload();
    await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
    await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
    await page.screenshot({ path: `screenshots/responsive/${info.project.name}-phone-sign-in.png`, fullPage: true });
    expect(await overflowing(page)).toEqual([]);
    expect(await small(page.locator("body"))).toEqual([]);
  });

  test("a segment opens in a sheet, whose sliders have steppers", async ({ page }, info) => {
    const server = await node(page);
    await settled(page, "editor");
    // Lists and sliders first: the canvases are folded
    await expect(page.getByLabel("Segment track")).toHaveCount(0);
    const row = page.getByRole("button", { name: "Select Mids" });
    await row.tap();
    const sheet = page.getByRole("dialog", { name: "Selected segment" });
    await expect(sheet.getByLabel("Segment name")).toHaveValue("Mids");
    // Its glass is not inside a panel's: backdrop filters are never nested
    const nested = await sheet.evaluate((dialog) => {
      for (let up = dialog.parentElement; up; up = up.parentElement) {
        if (getComputedStyle(up).backdropFilter !== "none") return true;
      }
      return false;
    });
    expect(nested).toBe(false);
    await page.waitForTimeout(300);
    await page.screenshot({ path: `screenshots/responsive/${info.project.name}-phone-inspector.png` });
    expect(await small(sheet)).toEqual([]);
    expect(await overflowing(page)).toEqual([]);

    const gain = sheet.getByRole("spinbutton", { name: "Gain, ×" });
    await expect(gain).toHaveValue("1");
    await sheet.getByRole("button", { name: "Increase Gain" }).tap();
    await expect(gain).toHaveValue("1.05");

    await sheet.getByRole("button", { name: "Close" }).tap();
    await expect(sheet).toHaveCount(0);
    await row.tap();
    // Beside it
    await page.touchscreen.tap(180, 30);
    await expect(sheet).toHaveCount(0);

    // Deleting closes it, and the Undo can be reached
    await row.tap();
    await sheet.getByRole("button", { name: "Delete" }).tap();
    await sheet.getByRole("button", { name: "Confirm delete" }).tap();
    await expect(sheet).toHaveCount(0);
    await expect(row).toHaveCount(0);
    await page.getByRole("button", { name: "Undo" }).tap();
    await expect(row).toBeVisible();
    await expect.poll(() => server.segments()).toEqual(["Bass", "Mids", "Highs"]);
  });

  test("Escape in a sheet disarms a button first, and closes the sheet after that", async ({ page }) => {
    await node(page);
    await settled(page, "editor");
    const row = page.getByRole("button", { name: "Select Mids" });
    await row.tap();
    const sheet = page.getByRole("dialog", { name: "Selected segment" });
    await sheet.getByRole("button", { name: "Delete" }).focus();
    await page.keyboard.press("Enter");
    await expect(sheet.getByRole("button", { name: "Confirm delete" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(sheet.getByRole("button", { name: "Delete", exact: true })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    // The browser closes it a moment before the page knows, which then takes its content out
    await expect(page.locator("dialog h2")).toHaveCount(0);
    // It went to the sheet alone: the segment is there, still selected, and has the focus
    await expect(row).toHaveAttribute("aria-pressed", "true");
    await expect(row).toBeFocused();

    // Deleted from the sheet by keyboard, the focus goes to the segment that is selected now
    await page.keyboard.press("Enter");
    await sheet.getByRole("button", { name: "Delete", exact: true }).focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(sheet).toHaveCount(0);
    await expect(row).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Select Highs" })).toBeFocused();
  });

  test("the tools are sheets, and their Undo is inside", async ({ page }, info) => {
    await node(page);
    await settled(page, "editor");
    await page.getByRole("button", { name: "Reactive presets" }).tap();
    const sheet = page.getByRole("dialog", { name: "Reactive presets" });
    const strobe = sheet.getByRole("button", { name: /Bass strobe/ });
    await strobe.tap();
    await expect(strobe).toHaveAttribute("aria-pressed", "true");
    await page.waitForTimeout(300);
    await page.screenshot({ path: `screenshots/responsive/${info.project.name}-phone-presets.png` });
    expect(await small(sheet)).toEqual([]);
    await sheet.getByRole("button", { name: "Undo" }).tap();
    await expect(strobe).toHaveAttribute("aria-pressed", "false");
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    for (const tool of ["Colours by range", "Knobs", "More layers"]) {
      await page.getByRole("button", { name: tool }).tap();
      const open = page.getByRole("dialog", { name: tool });
      await expect(open.getByRole("heading", { name: tool })).toBeFocused();
      expect(await small(open), tool).toEqual([]);
      expect(await overflowing(page), tool).toEqual([]);
      await page.keyboard.press("Escape");
      await expect(open).toHaveCount(0);
    }
  });

  /** A finger that stays down for longer than a long press. */
  async function hold(target: Locator): Promise<void> {
    await target.scrollIntoViewIfNeeded();
    const { x, y, width, height } = await box(target);
    const at = { clientX: x + width / 2, clientY: y + height / 2, pointerId: 7, pointerType: "touch", bubbles: true };
    await target.dispatchEvent("pointerdown", at);
    await expect(target.page().getByRole("dialog")).toBeVisible();
    await target.dispatchEvent("pointerup", at);
  }

  test("a long press opens a segment's menu, and says what a tooltip would", async ({ page }, info) => {
    const server = await node(page);
    await settled(page, "editor");
    await hold(page.getByRole("button", { name: "Select Bass" }));
    const menu = page.getByRole("dialog", { name: "Bass" });
    await page.waitForTimeout(300);
    await page.screenshot({ path: `screenshots/responsive/${info.project.name}-phone-menu.png` });
    expect(await small(menu)).toEqual([]);
    await menu.getByRole("button", { name: "Duplicate" }).tap();
    await expect(menu).toHaveCount(0);
    await expect.poll(() => server.segments()).toContain("Bass copy");

    await hold(page.getByRole("button", { name: "Reset all" }));
    await expect(page.getByRole("dialog")).toContainText("Back to the default scene");
  });

  test("lifting the finger after a long press chooses nothing in the menu", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "only Chromium's protocol can hold a finger down");
    const server = await node(page);
    await settled(page, "editor");
    const row = page.getByRole("button", { name: "Select Bass" });
    const menu = page.getByRole("dialog", { name: "Bass" });
    const item = menu.getByRole("button", { name: "Duplicate" });
    await hold(row);
    await page.waitForTimeout(300);
    const under = await box(item);
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);

    // The row where Duplicate will be, and a real finger on it
    const y = under.y + under.height / 2;
    await row.evaluate((node, to) => {
      // Room to scroll up, as the row is near the top
      document.body.style.paddingTop = "100vh";
      const { top, height } = node.getBoundingClientRect();
      scrollBy({ top: top + height / 2 - to, behavior: "instant" });
    }, y);
    const at = await box(row);
    const x = at.x + at.width / 2;
    expect(Math.abs(at.y + at.height / 2 - y)).toBeLessThan(5);
    const finger = await page.context().newCDPSession(page);
    await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await expect(menu).toBeVisible();
    await page.waitForTimeout(300);
    expect(await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.textContent.trim(), [x, y] as const)).toBe(
      "Duplicate",
    );
    await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await page.waitForTimeout(300);
    await expect(menu).toBeVisible();
    expect(server.segments()).not.toContain("Bass copy");

    // A new press does choose
    await item.tap();
    await expect(menu).toHaveCount(0);
    await expect.poll(() => server.segments()).toContain("Bass copy");
  });
});

test("a tablet has two panes, with the inspector beside the list", async ({ browser, browserName }) => {
  const { viewport } = SIZES.tablet;
  const context = await browser.newContext({ viewport, hasTouch: browserName === "chromium" });
  const page = await context.newPage();
  await page.addInitScript(() =>
    localStorage.setItem("folo.wizards", JSON.stringify({ controller: { done: ["warning"], closed: true } })),
  );
  await node(page);
  await settled(page, "editor");
  const list = await box(page.getByRole("button", { name: "Select Bass" }));
  const name = await box(page.getByLabel("Segment name"));
  expect(name.x).toBeGreaterThan(list.x + list.width);
  const nav = await box(page.getByRole("navigation", { name: "Sections" }));
  expect(nav.y + nav.height).toBeLessThan(list.y);
  await context.close();
});

test("a desktop has three columns, and the inspector stays in view", async ({ page }) => {
  await node(page);
  await page.setViewportSize(SIZES.desktop.viewport);
  await settled(page, "editor");
  const nav = page.getByRole("navigation", { name: "Sections" });
  const name = page.getByLabel("Segment name");
  const columns = [await box(nav), await box(page.getByLabel("LED strip")), await box(name)];
  expect(columns[1]?.x).toBeGreaterThan((columns[0]?.x ?? 0) + (columns[0]?.width ?? 0));
  expect(columns[2]?.x).toBeGreaterThan((columns[1]?.x ?? 0) + (columns[1]?.width ?? 0));
  await page.getByRole("button", { name: "Select Highs" }).click();
  await page.evaluate(() => scrollTo(0, 400));
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(200);
  await expect(name).toBeInViewport();
  await expect(nav).toBeInViewport();
});

test("the track zooms by buttons, the wheel and two fingers", async ({ page, browserName }) => {
  await page.goto("/gallery.html");
  const zoom = page.getByRole("group", { name: "Zoom the track" });
  await zoom.getByRole("button", { name: "Zoom in" }).click();
  await expect(zoom).toContainText("2.0×");
  await zoom.getByRole("button", { name: "Fit" }).click();
  await expect(zoom).toContainText("1.0×");

  const track = page.getByLabel("Segment track");
  await track.scrollIntoViewIfNeeded();
  await track.dispatchEvent("wheel", { deltaY: -70, ctrlKey: true, bubbles: true, cancelable: true });
  await expect(zoom).toContainText("2.0×");
  await zoom.getByRole("button", { name: "Fit" }).click();

  if (browserName !== "chromium") return;
  // Two fingers on the empty row pinch: the first one's new segment is not made
  const { x, y, width, height } = await box(track);
  const session = await page.context().newCDPSession(page);
  const send = (type: "touchStart" | "touchMove" | "touchEnd", xs: number[]) =>
    session.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: xs.map((f, id) => ({ x: x + width * f, y: y + height - 14, id })),
    });
  await send("touchStart", [0.45]);
  await send("touchStart", [0.45, 0.55]);
  await send("touchMove", [0.4, 0.6]);
  await send("touchMove", [0.35, 0.65]);
  await send("touchEnd", []);
  await expect(zoom).toContainText("3.0×");
  await expect(page.getByTestId("count")).toHaveText("3 segments");
});

test("a menu keeps its segment when the page's Delete key is pressed", async ({ page }) => {
  const server = await node(page);
  await settled(page, "editor");
  await page.getByRole("button", { name: "Select Bass" }).click({ button: "right" });
  const menu = page.getByRole("dialog", { name: "Bass" });
  await expect(menu).toBeVisible();
  // The page's shortcuts are not the menu's
  await page.keyboard.press("Delete");
  await expect(page.getByRole("button", { name: /^Select /, includeHidden: true })).toHaveCount(3);
  await menu.getByRole("button", { name: "Delete" }).click();
  await expect(menu).toHaveCount(0);
  await expect.poll(() => server.segments()).toEqual(["Mids", "Highs"]);
});

test("a menu closes when its segment goes", async ({ page }) => {
  const server = await node(page);
  let answer = (): void => undefined;
  const held = new Promise<void>((resolve) => (answer = resolve));
  // Another client deletes Bass while this save is on its way
  await page.route("**/api/v1/show", async (route) => {
    const sent = route.request().postDataJSON();
    await held;
    const layers = sent.scenes[0].layers_by_role;
    layers["strip.main"] = layers["strip.main"].filter((l: { name: string }) => l.name !== "Bass");
    server.now.show = { ...sent, revision: server.now.show.revision + 1 };
    await route.fulfill({ json: server.now.show });
  });
  await settled(page, "editor");
  const saving = page.waitForRequest("**/api/v1/show");
  await page.getByRole("button", { name: "Add segment" }).click();
  await saving;
  await page.getByRole("button", { name: "Select Bass" }).click({ button: "right" });
  await expect(page.getByRole("dialog", { name: "Bass" })).toBeVisible();
  answer();
  await expect(page.getByRole("button", { name: "Select Bass", includeHidden: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

/** Real touches, through the Chrome protocol; the last call of a gesture passes no fingers. */
async function fingers(page: Page): Promise<(...at: [number, number][]) => Promise<void>> {
  const session = await page.context().newCDPSession(page);
  let down = 0;
  return async (...at) => {
    const type = at.length > down ? "touchStart" : at.length < down ? "touchEnd" : "touchMove";
    down = at.length;
    const touchPoints = at.map(([x, y], id) => ({ x, y, id }));
    await session.send("Input.dispatchTouchEvent", { type, touchPoints });
  };
}

test.describe("two fingers", () => {
  test.use({ viewport: SIZES.tablet.viewport, hasTouch: true, isMobile: true });
  test.skip(({ browserName }) => browserName !== "chromium", "touch is driven through the Chrome protocol");

  test("zoom the map, take a drag back and keep the picked light", async ({ page }) => {
    const server = await node(page);
    await settled(page, "zone-setup");
    const left = page.getByRole("button", { name: "Left lamp", exact: true });
    const zoom = page.getByRole("group", { name: "Zoom the map" });
    const map = page.getByLabel("Map of the zone's lights, seen from above");
    await left.tap();
    await map.evaluate((canvas) => canvas.scrollIntoView({ block: "center" }));
    const { x, y, width, height } = await box(map);
    const [cx, cy] = [x + width / 2, y + height / 2];
    const touch = await fingers(page);

    // The first finger is on the floor, and had slipped already
    await touch([cx - 40, cy + 40]);
    await touch([cx - 40, cy + 55]);
    await touch([cx - 40, cy + 55], [cx + 40, cy + 55]);
    await touch([cx - 80, cy + 55], [cx + 80, cy + 55]);
    await touch();
    await expect(zoom).toContainText("2.0×");
    await expect(left).toHaveAttribute("aria-pressed", "true");
    await zoom.getByRole("button", { name: "Fit" }).tap();

    // The first finger drags another lamp, which the second one puts back
    const scale = Math.min(width - 48, height - 48) / 4;
    const lamp: [number, number] = [cx + 1.5 * scale, cy - 0.4 * scale];
    const saved = page.waitForRequest((request) => request.method() === "PUT");
    await touch(lamp);
    await touch([lamp[0] - 30, lamp[1] + 30]);
    await touch([lamp[0] - 60, lamp[1] + 60]);
    await touch([lamp[0] - 60, lamp[1] + 60], [cx - 60, cy + 90]);
    await touch();
    await saved;
    await expect(left).toHaveAttribute("aria-pressed", "true");
    const at = () => server.zone().targets.find((t) => t.id === "right")?.geometry.position?.x;
    await expect.poll(at).toBe(1.5);

    // One finger still drags, and a tap on the floor still deselects
    await touch(lamp);
    await touch([lamp[0] - scale / 2, lamp[1]]);
    await touch();
    await expect.poll(at).toBe(1);
    await touch([cx, cy + 60]);
    await touch();
    await expect(page.getByText("Pick a light on the map or in the list.")).toBeVisible();
  });

  test("zoom the track from a segment without selecting it", async ({ page }) => {
    const server = await node(page);
    await settled(page, "editor");
    const track = page.getByLabel("Segment track");
    await track.evaluate((canvas) => canvas.scrollIntoView({ block: "center" }));
    const { x, y, width } = await box(track);
    const touch = await fingers(page);
    // It had dragged Mids to the left
    await touch([x + width * 0.5, y + 16]);
    await touch([x + width * 0.4, y + 16]);
    await touch([x + width * 0.4, y + 16], [x + width * 0.6, y + 16]);
    await touch([x + width * 0.3, y + 16], [x + width * 0.7, y + 16]);
    await touch();
    await expect(page.getByRole("group", { name: "Zoom the track" })).toContainText("2.0×");
    await expect(page.getByRole("button", { name: "Select Bass" })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "Select Mids" })).toContainText("LED 20–39");
    expect(server.segments()).toEqual(["Bass", "Mids", "Highs"]);
  });
});

// Chromium saves it by itself when the field goes; WebKit, and so every iPhone, doesn't
test.describe("the canvases with fingers and keys", () => {
  test.use({ viewport: SIZES.tablet.viewport, hasTouch: true, isMobile: true });
  test.skip(({ browserName }) => browserName !== "chromium", "touch is driven through the Chrome protocol");

  test("a held finger draws, a tap leaves the keys to the page, and Escape ends editing", async ({ page }) => {
    const server = await node(page);
    await settled(page, "editor");
    const track = page.getByLabel("Segment track");
    await track.evaluate((canvas) => canvas.scrollIntoView({ block: "center" }));
    const { x, y, width, height } = await box(track);
    const touch = await fingers(page);
    const mids = page.getByRole("button", { name: "Select Mids" });

    // A tap on a segment picks it; the arrow keys are the page's until Enter
    await touch([x + width * 0.5, y + 16]);
    await touch();
    await expect(mids).toHaveAttribute("aria-pressed", "true");
    await expect(track).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await expect(mids).toContainText("LED 20–39");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowRight");
    await expect(mids).toContainText("LED 21–40");

    // A finger on the empty row ends editing, and draws once it was held
    const row = y + height - 14;
    await touch([x + width * 0.2, row]);
    await page.waitForTimeout(700);
    await touch([x + width * 0.3, row]);
    await touch([x + width * 0.4, row]);
    await touch();
    await expect.poll(() => server.segments().length).toBe(4);
    await page.keyboard.press("ArrowRight");
    await expect(mids).toContainText("LED 21–40");

    // Escape: out of editing first, and only then does it let go of the segment
    const picked = page.getByRole("button", { name: /^Select /, pressed: true });
    await page.keyboard.press("Enter");
    await page.keyboard.press("Escape");
    await expect(picked).toHaveCount(1);
    await expect(track).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(picked).toHaveCount(0);
  });
});

test.describe("a number being typed on a phone", () => {
  test.use({ viewport: SIZES.phone.viewport, hasTouch: true, isMobile: true });

  /** Types over what High holds, without leaving the field. */
  async function type(page: Page, value: string): Promise<void> {
    await page.getByRole("button", { name: "Select Mids" }).tap();
    await page.getByRole("spinbutton", { name: "High, Hz" }).tap();
    await page.keyboard.press("Control+a");
    await page.keyboard.type(value);
  }

  test("is saved when the sheet is pulled shut", async ({ page }) => {
    // Made-up events, since a mouse would take the focus from the field and WebKit has no touches to drive
    await page.addInitScript(() => (Element.prototype.setPointerCapture = () => undefined));
    const server = await node(page);
    await settled(page, "editor");
    await type(page, "3000");
    const title = page.getByRole("heading", { name: "Selected segment" });
    const at = (clientY: number) => ({ clientX: 60, clientY, pointerId: 7, pointerType: "touch", bubbles: true });
    await title.dispatchEvent("pointerdown", at(150));
    await title.dispatchEvent("pointermove", at(400));
    await title.dispatchEvent("pointerup", at(550));
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect.poll(() => server.param("Mids", "freq_hi")).toBe(3000);
  });

  test("is saved when the phone is turned", async ({ page }) => {
    const server = await node(page);
    await settled(page, "editor");
    await type(page, "4000");
    await page.setViewportSize({ width: 740, height: 360 });
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect.poll(() => server.param("Mids", "freq_hi")).toBe(4000);
  });
});

test.describe("Home on a phone", () => {
  test.use({ viewport: SIZES.phone.viewport, hasTouch: true, isMobile: true });

  test("turns the lights off with the first control, apart from the audio mode", async ({ page }) => {
    const server = await node(page);
    await settled(page, "home");
    const lights = page.getByRole("switch", { name: "Lights" });
    const mode = page.getByText("Audio reactive", { exact: true });
    await expect(lights).toBeChecked();
    await expect(lights).toBeInViewport({ ratio: 1 });
    await expect(mode).toBeInViewport({ ratio: 1 });
    expect((await box(lights)).y).toBeLessThan((await box(mode)).y);
    await lights.tap();
    await expect(lights).not.toBeChecked();
    await expect(page.getByText("Lights off")).toBeVisible();
    expect(server.zone().active).toBe(false);
  });

  test("says which zone's lights they are when there are more", async ({ page }) => {
    const server = await node(page);
    const zones = server.now.zones.zones;
    zones.push({ ...structuredClone(zones[0]), id: "cccccccc", name: "Desk" });
    // Two of one name are told apart as in the list
    zones.push({ ...structuredClone(zones[0]), id: "dddddddd" });
    await settled(page, "home");
    await expect(page.getByRole("switch", { name: "Lights in Music", exact: true })).toBeVisible();
    await expect(page.getByText("Lights in Music", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: /^Desk / }).tap();
    await expect(page.getByRole("switch", { name: "Lights in Desk", exact: true })).toBeVisible();
    await page.getByRole("button", { name: /^Music 2 / }).tap();
    await expect(page.getByRole("switch", { name: "Lights in Music 2", exact: true })).toBeVisible();
  });

  test("says that the lights couldn't be switched", async ({ page }) => {
    await node(page);
    await page.route("**/deactivate", (route) =>
      route.fulfill({ status: 500, json: { error: { code: "internal", message: "no answer" } } }),
    );
    await settled(page, "home");
    await page.getByRole("switch", { name: "Lights" }).tap();
    await expect(page.getByText("Couldn't switch the lights: no answer")).toBeVisible();
    await expect(page.getByRole("switch", { name: "Lights" })).toBeChecked();
  });

  test("opens a zone's scenes in one tap, with effects to choose from", async ({ page }) => {
    const server = await node(page);
    server.now.zones.zones.push({ ...structuredClone(server.now.zones.zones[0]), id: "cccccccc", name: "Desk" });
    await settled(page, "home");
    await page.getByRole("link", { name: "Scenes for Desk" }).tap();
    await expect(page).toHaveURL(/#\/scenes$/);
    const zones = page.getByRole("group", { name: "Zone" });
    await expect(zones.getByRole("button", { name: "Desk" })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: /^Apply / }).first()).toBeInViewport({ ratio: 1 });
    // Its name in full, with a badge beside it
    const name = page.getByText("Strobe", { exact: true });
    expect(await name.evaluate((text) => text.scrollWidth - text.clientWidth)).toBeLessThanOrEqual(0);
  });
});

test("the gallery names each effect and its source on a desktop", async ({ page }) => {
  await node(page);
  await page.setViewportSize(SIZES.desktop.viewport);
  await settled(page, "gallery");
  await unfold(page);
  for (const [name, source] of [
    ["Strobe", "Effect"],
    ["EDM festival", "Genre"],
  ] as const) {
    const entry = page.getByRole("button", { name: new RegExp(`^Apply ${name}`) });
    await expect(entry.getByText(source, { exact: true })).toBeVisible();
    const text = entry.getByText(name, { exact: true });
    expect(await text.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  }
});

test.describe("with a mouse", () => {
  // Fingers get steppers at both ends instead
  test.use({ hasTouch: false, isMobile: false });

  test("the inspector's sliders keep their length in a narrow column", async ({ page }) => {
    await node(page);
    for (const width of [1280, 1030]) {
      await page.setViewportSize({ width, height: 800 });
      await settled(page, "editor");
      expect((await box(page.getByRole("slider", { name: "Low", exact: true }))).width).toBeGreaterThan(240);
    }
  });
});

test("a zoomed track lets the page scroll, and pans by a sideways turn", async ({ page }) => {
  await page.goto("/gallery.html");
  const zoom = page.getByRole("group", { name: "Zoom the track" });
  await zoom.getByRole("button", { name: "Zoom in" }).click();
  await expect(zoom).toContainText("2.0×");
  /** Whether the track took it from the page. */
  const taken = (turn: { deltaX?: number; deltaY?: number; shiftKey?: boolean }) =>
    page
      .getByLabel("Segment track")
      .evaluate((canvas, init) => !canvas.dispatchEvent(new WheelEvent("wheel", init)), { ...turn, cancelable: true });
  // A trackpad's scrolling is never quite straight
  expect(await taken({ deltaX: -4, deltaY: 60 })).toBe(false);
  expect(await taken({ deltaX: 40, deltaY: 6 })).toBe(true);
  expect(await taken({ deltaY: 60, shiftKey: true })).toBe(true);
});

/** The texts in view that fall short of 4.5:1 against what is really behind them, blurred glass and all. */
async function faint(page: Page, root = "body"): Promise<string[]> {
  const bare = await page.addStyleTag({
    content: "*, ::before, ::after, ::placeholder { color: transparent !important; text-shadow: none !important }",
  });
  const picture = (await page.screenshot()).toString("base64");
  await bare.evaluate((style) => (style as HTMLElement).remove());
  return page.evaluate(
    async ([data, root]) => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = innerWidth;
      canvas.height = innerHeight;
      const ctx = canvas.getContext("2d", { willReadFrequently: true }) as CanvasRenderingContext2D;
      ctx.drawImage(image, 0, 0, innerWidth, innerHeight);
      const linear = (c: number): number => (c <= 10.31475 ? c / 3294.6 : ((c / 255 + 0.055) / 1.055) ** 2.4);
      const luminance = ([r = 0, g = 0, b = 0]: number[]): number =>
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
      const found: string[] = [];
      const texts = document.createTreeWalker(document.querySelector(root) as Element, NodeFilter.SHOW_TEXT);
      for (let text = texts.nextNode(); text; text = texts.nextNode()) {
        const of = text.parentElement;
        // Controls that can't be used are exempt, and so is what only screen readers get
        if (of && of.getBoundingClientRect().width <= 1) continue;
        if (
          !of?.checkVisibility() ||
          !text.textContent?.trim() ||
          of.closest(":disabled, [aria-disabled=true], [aria-hidden], style")
        )
          continue;
        const range = document.createRange();
        range.selectNodeContents(text);
        const { x, y, width, height } = range.getBoundingClientRect();
        if (width < 4 || x < 0 || y < 0 || x + width > innerWidth || y + height > innerHeight) continue;
        const seen = document.elementFromPoint(x + width / 2, y + height / 2);
        if (!of.contains(seen)) continue;
        let alpha = 1;
        for (let up: Element | null = of; up; up = up.parentElement) alpha *= Number(getComputedStyle(up).opacity);
        const [r = 0, g = 0, b = 0, a = 1] = (getComputedStyle(of).color.match(/[\d.]+/g) ?? []).map(Number);
        const { data: pixels } = ctx.getImageData(x, y, Math.ceil(width), Math.ceil(height));
        const ratios: number[] = [];
        for (let i = 0; i < pixels.length; i += 4) {
          const under = [...pixels.slice(i, i + 3)];
          const over = [r, g, b].map((c, j) => c * a * alpha + (under[j] ?? 0) * (1 - a * alpha));
          const [dark = 0, light = 0] = [luminance(under), luminance(over)].sort((one, other) => one - other);
          ratios.push((light + 0.05) / (dark + 0.05));
        }
        // The worst twentieth, so that a border a glyph's box touches isn't it
        const ratio = ratios.sort((one, other) => one - other)[Math.floor(ratios.length / 20)] ?? 21;
        if (ratio < 4.5)
          found.push(`"${text.textContent.trim().slice(0, 30)}" ${ratio.toFixed(2)} at ${Math.round(y)}`);
      }
      return found;
    },
    [picture, root] as const,
  );
}

/** Once what opened has stopped moving: a slow machine takes longer than the sheet's 200 ms. */
async function still(page: Page): Promise<void> {
  await page.waitForTimeout(300);
  await page.evaluate(async () => {
    const ending = document.getAnimations().filter((a) => Number.isFinite(a.effect?.getComputedTiming().endTime));
    await Promise.allSettled(ending.map((a) => a.finished));
  });
}

test.describe("text on the glass", () => {
  test.use({ viewport: SIZES.phone.viewport, hasTouch: true, isMobile: true });

  test("is readable over the page's brightest colours", async ({ page, browserName }, info) => {
    test.skip(browserName !== "chromium", "only Chromium can be told to show the glass");
    await node(page);
    const shot = (name: string) =>
      page.screenshot({ path: `screenshots/responsive/${info.project.name}-phone-glass-${name}.png` });

    // The bottom bar, over the ambient light's swatches
    await settled(page, "zone-setup");
    const pink = page.getByRole("button", { name: "Pink" });
    await pink.evaluate((swatch) => {
      const { top, height } = swatch.getBoundingClientRect();
      scrollTo(0, scrollY + top + height / 2 - (innerHeight - 32));
    });
    await shot("bar");
    expect.soft(await faint(page), "the bar").toEqual([]);

    // And over white, which a cover can be
    const whiten = (z = 0) =>
      page.addStyleTag({
        content: `main::after { content: ''; position: fixed; inset: 0; z-index: ${z}; background: #fff }`,
      });
    await whiten();
    expect.soft(await faint(page, "nav"), "the bar over white").toEqual([]);

    await page.reload();
    await settled(page, "home");
    expect.soft(await faint(page), "Home").toEqual([]);
    await settled(page, "gallery");
    expect.soft(await faint(page), "the gallery").toEqual([]);

    await settled(page, "editor");
    expect.soft(await faint(page), "the editor").toEqual([]);
    await page.getByRole("button", { name: "Select Mids" }).tap();
    await still(page);
    await shot("inspector");
    expect.soft(await faint(page), "the inspector").toEqual([]);
    await page.getByRole("button", { name: "Close" }).tap();
    await page.getByRole("button", { name: "Select Highs" }).click({ button: "right" });
    await still(page);
    await shot("menu");
    expect.soft(await faint(page), "the menu").toEqual([]);
    // Over the bottom bar too, which would darken the sheet's end
    await whiten(50);
    expect.soft(await faint(page, "dialog[open]"), "the menu over white").toEqual([]);
    await page.getByRole("button", { name: "Edit" }).tap();
    await still(page);
    expect.soft(await faint(page, "dialog[open]"), "the inspector over white").toEqual([]);
    const remove = page.getByRole("dialog").getByRole("button", { name: "Delete" });
    await remove.scrollIntoViewIfNeeded();
    await expect(remove).toBeInViewport({ ratio: 1 });
    expect.soft(await faint(page, "dialog[open]"), "the inspector's end over white").toEqual([]);
  });

  test("is readable where nothing is blurred", async ({ page }) => {
    await node(page);
    await settled(page, "zone-setup");
    // As in a browser that says it can blur and doesn't
    const sharp = "*, ::backdrop { -webkit-backdrop-filter: none !important; backdrop-filter: none !important }";
    await page.addStyleTag({ content: sharp });
    await page.getByRole("button", { name: "Pink" }).evaluate((swatch) => {
      const { top, height } = swatch.getBoundingClientRect();
      scrollTo(0, scrollY + top + height / 2 - (innerHeight - 20));
    });
    expect.soft(await faint(page, "nav"), "the bar over swatches").toEqual([]);

    await settled(page, "editor");
    await page.addStyleTag({ content: sharp });
    // The page's own text and swatches, moved up behind the sheet's
    await page.evaluate(() => scrollTo(0, 150));
    await page.getByRole("button", { name: "Select Mids" }).click({ button: "right" });
    await still(page);
    expect.soft(await faint(page, "dialog[open]"), "the menu").toEqual([]);
    await page.getByRole("button", { name: "Edit" }).tap();
    await still(page);
    expect.soft(await faint(page, "dialog[open]"), "the inspector").toEqual([]);
    // Black and white stripes are as sharp as a page can be
    await page.addStyleTag({
      content:
        "main::after { content: ''; position: fixed; inset: 0; z-index: 50; background: repeating-linear-gradient(#fff 0 3px, #000 3px 6px) }",
    });
    expect.soft(await faint(page, "dialog[open]"), "the inspector over stripes").toEqual([]);
  });
});

test.describe("sheets on a phone", () => {
  test.use({ viewport: SIZES.phone.viewport, hasTouch: true, isMobile: true });

  test("an inspector opened from the menu still offers a pending Undo", async ({ page }) => {
    await node(page);
    await settled(page, "editor");
    await page.getByRole("button", { name: "+ Lows" }).tap();
    await expect(page.getByRole("button", { name: "Undo" })).toBeVisible();
    await page.getByRole("button", { name: "Select Bass" }).click({ button: "right" });
    await page.getByRole("dialog", { name: "Bass" }).getByRole("button", { name: "Edit" }).tap();
    const inspector = page.getByRole("dialog", { name: "Selected segment" });
    await expect(inspector.getByRole("button", { name: "Undo" })).toBeVisible();
  });

  test("a menu closes with its page", async ({ page }) => {
    await node(page);
    await settled(page, "home");
    await page.goto("/#/scenes/edit");
    await page.getByRole("button", { name: "Select Bass" }).click({ button: "right" });
    await expect(page.getByRole("dialog", { name: "Bass" })).toBeVisible();
    await page.goBack();
    await expect(page.getByRole("heading", { name: "Zones" })).toBeVisible();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });

  test("a stepper at its end can still be let go, and the arrows of a list stay together", async ({ page }) => {
    await node(page);
    await settled(page, "home");
    // A disabled button may swallow the end of the press that got it there
    const more = page.getByRole("button", { name: "Increase Brightness" });
    await expect(more).toHaveAttribute("aria-disabled", "true");
    expect(await more.evaluate((button: HTMLButtonElement) => button.disabled)).toBe(false);
    await settled(page, "sources");
    const [up, down] = [
      page.getByRole("button", { name: /^Move .* up/ }),
      page.getByRole("button", { name: /^Move .* down/ }),
    ];
    // Asked together with what is above it still settling
    await expect.poll(async () => (await box(up.first())).y - (await box(down.first())).y).toBe(0);
  });
});

test.describe("one finger on a canvas", () => {
  test.use({ viewport: SIZES.tablet.viewport, hasTouch: true, isMobile: true });
  test.skip(({ browserName }) => browserName !== "chromium", "touch is driven through the Chrome protocol");

  const rows = (page: Page) => page.getByRole("button", { name: /^Select / });
  const scrolled = (page: Page) => page.evaluate(() => scrollY);
  /** The canvas's box, once it is in the middle of the screen. */
  async function middle(canvas: Locator) {
    await canvas.evaluate((element) => element.scrollIntoView({ block: "center" }));
    return box(canvas);
  }
  /** A finger that lands, waits and then moves by steps. */
  async function swipe(page: Page, from: [number, number], by: [number, number], wait = 0): Promise<void> {
    const touch = await fingers(page);
    await touch(from);
    await page.waitForTimeout(wait);
    for (let step = 1; step <= 6; step++) await touch([from[0] + (by[0] * step) / 6, from[1] + (by[1] * step) / 6]);
    await touch();
  }

  test("scrolls the page from an empty part, and draws after a hold", async ({ page }) => {
    const server = await node(page);
    await settled(page, "editor");
    const spectrum = page.getByLabel("Spectrum with the segments' frequency and level boxes");
    const track = page.getByLabel("Segment track");
    for (const [canvas, at, across] of [
      // Under the boxes' thresholds and over their ceilings there is nothing
      [spectrum, [0.5, 0.06], [120, 60]],
      [track, [0.5, 0.8], [120, 0]],
    ] as const) {
      const { x, y, width, height } = await middle(canvas);
      const from: [number, number] = [x + width * at[0], y + height * at[1]];
      const before = await scrolled(page);
      await swipe(page, from, [6, -200]);
      await expect.poll(() => scrolled(page)).toBeGreaterThan(before + 50);
      // Sideways neither scrolls nor draws
      await middle(canvas);
      await swipe(page, from, [150, 0]);
      await page.waitForTimeout(300);
      await expect(rows(page)).toHaveCount(3);
      await expect(page.getByRole("button", { name: "Select Bass" })).toHaveAttribute("aria-pressed", "true");

      await middle(canvas);
      const still = await scrolled(page);
      await swipe(page, from, [...across], 700);
      await expect(rows(page)).toHaveCount(4);
      expect(await scrolled(page)).toBe(still);
      // Back to three, with Bass picked
      await page.getByRole("button", { name: "Delete", exact: true }).tap();
      await page.getByRole("button", { name: "Confirm delete" }).tap();
      await expect(rows(page)).toHaveCount(3);
      await page.getByRole("button", { name: "Select Bass" }).tap();
    }
    await expect.poll(() => server.segments()).toEqual(["Bass", "Mids", "Highs"]);
  });

  test("still drags what it lands on, and pans only a zoomed map", async ({ page }) => {
    const server = await node(page);
    await settled(page, "editor");
    const track = await middle(page.getByLabel("Segment track"));
    let still = await scrolled(page);
    // Down a row
    await swipe(page, [track.x + track.width * 0.5, track.y + 16], [0, 40]);
    await expect.poll(() => server.now.show.scenes[0].layers_by_role["strip.main"][1].lane).toBe(1);
    expect(await scrolled(page)).toBe(still);

    await settled(page, "zone-setup");
    const left = page.getByRole("button", { name: "Left lamp", exact: true });
    await left.tap();
    const map = page.getByLabel("Map of the zone's lights, seen from above");
    // The page is only just taller than the screen
    await page.addStyleTag({ content: "main { padding-bottom: 900px }" });
    let floor = await middle(map);
    still = await scrolled(page);
    const from = (): [number, number] => [floor.x + floor.width / 2, floor.y + floor.height / 2 + 40];
    await swipe(page, from(), [0, -200]);
    await expect.poll(() => scrolled(page)).toBeGreaterThan(still + 50);
    await expect(left).toHaveAttribute("aria-pressed", "true");

    await page.getByRole("group", { name: "Zoom the map" }).getByRole("button", { name: "Zoom in" }).tap();
    floor = await middle(map);
    still = await scrolled(page);
    await swipe(page, from(), [0, -100]);
    expect(await scrolled(page)).toBe(still);
  });
});
