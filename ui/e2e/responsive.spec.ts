import { readFileSync } from "node:fs";

import { expect, type Locator, type Page, test } from "@playwright/test";

// The layouts and touch rules of docs/architecture/ui.md#responsive-and-touch-rules
// against a simulated node. The sizes are set here, so one project an engine is enough.
// eslint-disable-next-line no-empty-pattern
test.beforeEach(({}, info) => {
  test.skip(!["desktop-chromium", "tablet-webkit"].includes(info.project.name), "the sizes are set here");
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
    await page.getByRole("button", { name: "Colours by range" }).tap();
    expect(await small(page.getByRole("dialog", { name: "Colours by range" }))).toEqual([]);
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
});

test("a tablet has two panes, with the inspector beside the list", async ({ browser, browserName }) => {
  const { viewport } = SIZES.tablet;
  const context = await browser.newContext({ viewport, hasTouch: browserName === "chromium" });
  const page = await context.newPage();
  await page.addInitScript(() =>
    localStorage.setItem("folo.wizards", JSON.stringify({ controller: { closed: true }, source: { closed: true } })),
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
  await page.mouse.wheel(0, 400);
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
