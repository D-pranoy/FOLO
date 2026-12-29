// The steps of the first runs that do something (docs/architecture/ui.md#wizards).
import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

interface State {
  info: { role: string };
  providers: { revision: number; providers: object[] };
  flash_warning: object;
}

const read = (): State => JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

// A browser that has not been through it
test.use({ storageState: { cookies: [], origins: [] } });

const local = {
  id: "local",
  name: "Source",
  role: "owner",
  public_key: "",
  surfaces: [],
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
};

/** A new controller's warning isn't answered yet, unless it is `answered`. */
async function node(page: Page, role: string, answered = role !== "controller") {
  const state = read();
  state.info.role = role;
  if (!answered) state.flash_warning = { answered: false, held: true, limiter: false, answered_at: 0 };
  let asked: Record<string, unknown> | null = null;
  let owned = false;
  const sent: string[] = [];
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const method = request.method();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (method !== "GET") sent.push(`${method} ${path}`);
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/system/flash-warning" && method === "POST") {
      const { limiter } = request.postDataJSON() as { limiter: boolean };
      state.flash_warning = { answered: true, held: false, limiter, answered_at: 1766600000 };
      return route.fulfill({ json: state.flash_warning });
    }
    if (path === "/sources/local") return route.fulfill({ json: local });
    if (path === "/sources/local/inputs") {
      const screens = [{ id: "one", name: "Display", width: 2560, height: 1440, primary: true }];
      const outputs = [{ name: "Speakers" }];
      return route.fulfill({
        json: { default_output: "Speakers", outputs, inputs: [], apps: [], screens, media: true },
      });
    }
    if (path === "/providers" && method === "POST") {
      const provider = {
        id: "w1",
        enabled: true,
        rate_hz: 60,
        output: "element",
        ...(request.postDataJSON() as object),
      };
      state.providers = { ...state.providers, revision: state.providers.revision + 1, providers: [provider] };
      return route.fulfill({ status: 201, json: provider });
    }
    if (path.startsWith("/system/join-request")) {
      if (method === "DELETE" && owned) {
        asked = { ...asked, state: "connected", verification_code: undefined, expires: undefined };
        const error = { code: "already_paired", message: "too late to cancel" };
        return route.fulfill({ status: 409, json: { error } });
      }
      if (method === "POST" && path.endsWith("/confirm")) {
        asked = { ...asked, state: "connected" };
        return route.fulfill({ status: 204 });
      }
      if (method === "POST") {
        const expires = Math.floor(Date.now() / 1000) + 600;
        const controller = { id: "awbfmb6x7xznqlxu", name: "Living room" };
        asked = { controller, state: "pending", verification_code: "012345", expires };
      }
      if (asked) return route.fulfill({ json: asked });
      return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "none" } } });
    }
    return route.fulfill({ json: [] });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return {
    sent,
    problems,
    /** The controller is this source's owner by the time the next cancel arrives; until then the page can't read it. */
    own: () => (owned = true),
  };
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const heading = (page: Page, name: string) => page.getByRole("heading", { name, exact: true });

test("a controller's steps do their work in place", async ({ page }, info) => {
  const server = await node(page, "controller");
  await page.goto("/");
  await button(page, "Start").click();
  await button(page, "Continue without it").click();

  await expect(heading(page, "This computer's job")).toBeVisible();
  await page.getByRole("button", { name: /^It sends its sound/ }).click();
  await expect(page.getByText("folo --role source")).toBeVisible();
  await button(page, "Continue").click();

  await expect(heading(page, "Audio")).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Listen to" })).toBeVisible();
  await button(page, "Continue").click();

  await expect(heading(page, "Find lights")).toBeVisible();
  await page.getByRole("combobox", { name: "Kind of device" }).selectOption("wled");
  await page.getByRole("textbox", { name: "Address" }).fill("wled.test");
  await button(page, "Add").click();
  await expect.poll(() => server.sent).toContain("POST /providers");
  await page.screenshot({ path: `screenshots/${info.project.name}-first-run-lights.png`, fullPage: true });
  await button(page, "Continue").click();

  // A task opens over it, and gives the page back
  await expect(heading(page, "Create a zone")).toBeVisible();
  await page.getByRole("link", { name: "Create a zone" }).click();
  await expect(heading(page, "What is this zone for?")).toBeVisible();
  await expect(heading(page, "Create a zone")).toHaveCount(0);
  await button(page, "Finish later").click();
  await expect(heading(page, "Create a zone")).toBeVisible();
  await button(page, "Continue").click();

  await expect(page.getByRole("searchbox", { name: "Search the scenes" })).toBeVisible();
  await button(page, "Skip this step").click();
  await expect(page.getByRole("link", { name: "Add a source" })).toBeVisible();
  await button(page, "Continue").click();
  await button(page, "Finish").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a source joins without an invite, and checks its inputs", async ({ page }) => {
  const server = await node(page, "source");
  await page.goto("/");
  await button(page, "Start").click();
  await button(page, "Continue").click();
  await expect(heading(page, "Join a controller")).toBeVisible();
  await button(page, "Ask without an invite").click();
  await page.getByRole("textbox", { name: "Controller's address" }).fill("folo.local:8777");
  await page
    .getByRole("textbox", { name: "Controller's public key" })
    .fill("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8");
  await button(page, "Ask to join").click();
  await expect(page.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
  // Nothing goes on before both people have answered
  await expect(button(page, "Continue")).toHaveCount(0);
  await page.reload();
  // It counts a press only once it has stayed in one place, and here it may have to be scrolled to
  await button(page, "The codes match").scrollIntoViewIfNeeded();
  await page.waitForTimeout(1100);
  await button(page, "The codes match").click();
  await expect(page.getByText(/^Paired\. This computer now belongs/)).toBeVisible();
  await expect(page.getByText("awbf-mb6x-7xzn-qlxu")).toBeVisible();
  await expect(page.getByText("folo pair reset")).toBeVisible();
  await button(page, "Continue").click();
  await expect(heading(page, "Check inputs")).toBeVisible();
  await expect(page.getByRole("switch", { name: /^Display/ })).toBeAttached();
  await button(page, "Continue").click();
  await button(page, "Finish").click();
  expect(server.sent).toEqual(["POST /system/join-request", "POST /system/join-request/confirm"]);
  expect(server.problems).toEqual([]);
});

// Every address that leads to a light: the sections, a zone, and each task
const ADDRESSES = ["#/zones", "#/zones/93fb610b", "#/scenes", "#/scenes/edit", "#/home", "#/devices"].concat(
  ["create-zone", "add-wled", "add-source", "pair-hue", "screen-sync", "add-device"].map((task) => `#/setup/${task}`),
);

test("no address leads past the unanswered warning", async ({ page }) => {
  const server = await node(page, "controller");
  // A zone wizard left at its last steps, and a first run stored without its warning
  await page.addInitScript(() => {
    const stored = {
      controller: { closed: true, at: "scene", done: ["welcome"] },
      "create-zone": { at: "on", done: ["type", "name", "lights", "place", "test"] },
      "create-zone-draft": { zone: "93fb610b" },
    };
    if (!localStorage.getItem("folo.wizards")) localStorage.setItem("folo.wizards", JSON.stringify(stored));
  });
  await page.goto("/");
  await expect(heading(page, "Flashing lights")).toBeVisible();
  for (const address of ADDRESSES) {
    // Both ways in: a link in the open page, and a page opened there
    await page.evaluate((hash) => (location.hash = hash), address);
    await expect(heading(page, "Flashing lights")).toBeVisible();
    await expect(page.getByRole("heading")).toHaveCount(2);
    await page.reload();
    await expect(heading(page, "Flashing lights")).toBeVisible();
    await expect(page.getByRole("heading")).toHaveCount(2);
    await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
  }
  expect(server.sent).toEqual([]);
  await page.evaluate(() => (location.hash = "#/setup/create-zone"));
  await button(page, "Continue without it").click();
  // The address kept the task for afterwards
  await expect(heading(page, "Turn the zone on")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a new browser opened at a task sees the warning first", async ({ page }) => {
  await node(page, "controller");
  await page.goto("/#/setup/create-zone");
  await expect(heading(page, "Welcome to FOLO")).toBeVisible();
  await button(page, "Skip setup").click();
  await expect(heading(page, "Flashing lights")).toBeVisible();
  await expect(heading(page, "What is this zone for?")).toHaveCount(0);
  await button(page, "Continue without it").click();
  await expect(heading(page, "What is this zone for?")).toBeVisible();
});

test("the first run pairs the bridge it found, and comes back to its step", async ({ page }) => {
  const server = await node(page, "controller", true);
  const bridge = { kind: "hue", id: "001788fffe000001", name: "Hall bridge", address: "bridge.test" };
  await page.route("**/api/v1/providers/discover", (route) => route.fulfill({ json: [bridge] }));
  await page.route("**/api/v1/providers/w1/hue/pair", (route) =>
    route.fulfill({ json: { state: "waiting", message: "Press the link button on the bridge", seconds_left: 29 } }),
  );
  await page.route("**/api/v1/providers/hue/probe", (route) =>
    route.fulfill({
      json: { bridge_id: bridge.id, name: "Hall bridge", model: "BSB002", address: "192.0.2.4", signed: true },
    }),
  );
  await page.addInitScript(() => {
    const stored = { controller: { at: "lights", done: ["welcome", "warning", "role", "audio"] } };
    if (!localStorage.getItem("folo.wizards")) localStorage.setItem("folo.wizards", JSON.stringify(stored));
  });
  await page.goto("/");
  await expect(heading(page, "Find lights")).toBeVisible();
  // A typed one goes there too, where its address is asked which bridge it is
  await page.getByRole("combobox", { name: "Kind of device" }).selectOption("hue");
  await page.getByRole("textbox", { name: "Address" }).fill("192.0.2.4");
  await button(page, "Pair").click();
  await expect(heading(page, "Is this your bridge?")).toBeFocused();
  await expect(page).toHaveTitle("Pair a Hue bridge · FOLO");
  await expect(page.getByText("This is what the device at 192.0.2.4 says of itself.")).toBeVisible();
  await button(page, "Finish later").click();
  await expect(heading(page, "Find lights")).toBeFocused();
  expect(server.sent).toEqual([]);

  await button(page, "Search the network").click();
  await button(page, "Pair Hall bridge").click();
  await expect(heading(page, "Press the button on the bridge")).toBeFocused();
  await expect(page.getByText(/control the lights of Hall bridge/)).toBeVisible();
  // It is added, so a reload doesn't ask for it again
  await page.reload();
  await expect(page.getByText(/control the lights of Hall bridge/)).toBeVisible();
  await button(page, "Start").click();
  await expect(page.getByRole("timer")).toHaveText("29 s left");
  // The pressed button is gone, but not the focus
  await expect(heading(page, "Press the button on the bridge")).toBeFocused();
  await button(page, "Finish later").click();
  await expect(heading(page, "Find lights")).toBeFocused();
  await expect(button(page, "Pair Hall bridge")).toBeVisible();
  expect(server.sent.filter((what) => what === "POST /providers")).toHaveLength(1);
  expect(server.problems).toEqual([]);
});

test("the warning is one press away in every setup opened again", async ({ page }) => {
  await node(page, "controller");
  await page.goto("/");
  // Not before it was answered: it comes by itself then
  await expect(button(page, "Flashing lights")).toHaveCount(0);
  await button(page, "Skip setup").click();
  await button(page, "Continue without it").click();
  await button(page, "Open setup").click();
  await expect(heading(page, "Welcome to FOLO")).toBeVisible();
  await button(page, "Start").click();
  await expect(heading(page, "This computer's job")).toBeVisible();
  await button(page, "Flashing lights").click();
  await expect(heading(page, "Flashing lights")).toBeVisible();
  await expect(button(page, "Flashing lights")).toHaveCount(0);
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Continue").click();
  // Back to where it was
  await expect(heading(page, "This computer's job")).toBeVisible();
  // Left half way, it opens again further on, and the warning is still there
  await button(page, "Continue").click();
  await page.reload();
  await expect(heading(page, "Audio")).toBeVisible();
  await button(page, "Flashing lights").click();
  await expect(page.getByText("Photosensitivity warning.")).toBeVisible();
  await expect(button(page, "Turn on the flash limiter for all zones")).toBeVisible();
});

for (const [press, warns] of [
  ["Cancel the request", false],
  ["The codes differ", true],
] as const) {
  test(`setup says that "${press}" came too late`, async ({ page }) => {
    const server = await node(page, "source");
    await page.goto("/");
    await button(page, "Start").click();
    await button(page, "Continue").click();
    await button(page, "Ask without an invite").click();
    await page.getByRole("textbox", { name: "Controller's address" }).fill("folo.local:8777");
    const key = page.getByRole("textbox", { name: "Controller's public key" });
    await key.fill("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8");
    await button(page, "Ask to join").click();
    await expect(page.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
    server.own();
    await button(page, press).click();
    const said = page.getByRole("alert");
    await expect(said).toContainText("Too late to cancel: that controller owns this computer now.");
    await expect(page.getByText("folo pair reset")).toBeVisible();
    // Setup may go on, and what it says stays
    await expect(button(page, "Continue")).toBeVisible();
    await page.waitForTimeout(1500);
    await expect(said).toContainText("Too late to cancel");
    await expect(page.getByText(/someone may be between the two computers/)).toHaveCount(warns ? 1 : 0);
    expect(server.problems).toEqual([]);
  });
}
