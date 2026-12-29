import { readFileSync } from "node:fs";

import { expect, type Page, test, type WebSocketRoute } from "@playwright/test";

interface State {
  zones: { revision: number; zones: { id: string; flash_limiter: { enabled: boolean } }[] };
  flash_warning: { answered: boolean; held: boolean; limiter: boolean; answered_at: number };
}

const read = (): State => JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

// A browser that has not been through it
test.use({ storageState: { cookies: [], origins: [] } });

const HELD = { answered: false, held: true, limiter: false, answered_at: 0 };
const HELD_TEXT = "Light output is off until the photosensitivity warning is answered.";

/** A simulated new node whose zones don't limit flashes; `admin` is whether this page may answer. */
async function node(page: Page, { warning = HELD, admin = true } = {}): Promise<State> {
  const state = read();
  state.flash_warning = { ...warning };
  for (const zone of state.zones.zones) zone.flash_limiter.enabled = false;
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/zones") return route.fulfill({ json: state.zones });
    if (path === "/system/flash-warning") {
      if (!admin) {
        const error = { code: "insufficient_scope", message: "this needs a key with the admin scope", details: {} };
        return route.fulfill({ status: 403, json: { error } });
      }
      const { limiter } = route.request().postDataJSON() as { limiter: boolean };
      state.flash_warning = { answered: true, held: false, limiter, answered_at: 1766600000 };
      if (limiter) for (const zone of state.zones.zones) zone.flash_limiter.enabled = true;
      state.zones.revision++;
      return route.fulfill({ json: state.flash_warning });
    }
    const zone = state.zones.zones.find((z) => path === `/zones/${z.id}`);
    if (zone && route.request().method() === "PUT") {
      Object.assign(zone, route.request().postDataJSON());
      state.zones.revision++;
      return route.fulfill({ json: zone });
    }
    return route.fulfill({ json: [] });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return state;
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("skipping setup still shows the warning, and turns the limiter on", async ({ page }) => {
  const state = await node(page);
  await page.goto("/");
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
  await button(page, "Skip setup").click();
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  await expect(page.getByText("Photosensitivity warning.")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Skip/ })).toHaveCount(0);
  await expect(page.getByText(HELD_TEXT)).toBeVisible();
  await button(page, "Turn on the flash limiter for all zones").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  await expect(page.getByText(HELD_TEXT)).toHaveCount(0);
  expect(state.zones.zones.map((z) => z.flash_limiter.enabled)).toEqual(state.zones.zones.map(() => true));
  await page.reload();
  await expect(button(page, "Open setup")).toBeVisible();
  await expect(button(page, "Skip setup")).toHaveCount(0);
});

test("setup resumes after a reload, and reopens at what was skipped", async ({ page }, info) => {
  await node(page);
  await page.goto("/");
  await button(page, "Start").click();
  await button(page, "Continue without it").click();
  // The node's answer has come, and the step is kept
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-first-run.png` });
  for (let step = 0; step < 5; step++) await button(page, "Continue").click();
  await button(page, "Skip this step").click();
  await button(page, "Finish").click();
  await button(page, "Open setup").click();
  await expect(page.getByRole("heading", { name: "Add other devices" })).toBeVisible();
});

/** A browser that finished its first run, at a node that has no answer. */
async function finishedBefore(page: Page): Promise<void> {
  const controller = { at: "done", done: ["welcome", "warning", "done"], closed: true };
  await page.addInitScript((value) => localStorage.setItem("folo.wizards", value), JSON.stringify({ controller }));
}

test("the node's missing answer brings the warning back in a browser that was through it", async ({ page }) => {
  const state = await node(page);
  await finishedBefore(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  await button(page, "Continue without it").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  expect(state.flash_warning).toMatchObject({ answered: true, limiter: false });
  expect(state.zones.zones.some((z) => z.flash_limiter.enabled)).toBe(false);
});

test("a new browser isn't asked what the node knows, and can change the choice", async ({ page }) => {
  const state = await node(page, { warning: { answered: true, held: false, limiter: true, answered_at: 1 } });
  await page.goto("/");
  await button(page, "Start").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await button(page, "Back").click();
  await expect(page.getByText("new zones get it too")).toBeVisible();
  await button(page, "Don't turn it on in new zones").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  expect(state.flash_warning.limiter).toBe(false);
});

test("someone who can't answer is told, and the lights stay off", async ({ page }, info) => {
  const state = await node(page, { admin: false });
  let live!: WebSocketRoute;
  await page.routeWebSocket("**/api/v1/live", (socket) => void (live = socket));
  await finishedBefore(page);
  await page.goto("/");
  await button(page, "Continue without it").click();
  await expect(page.getByRole("alert")).toHaveText("Only someone with an admin key can answer this.");
  const left = async (): Promise<void> => {
    await button(page, "Leave it to an admin").click();
    await expect(page.getByRole("heading", { name: "Waiting for an admin" })).toBeVisible();
    await expect(page.getByText(HELD_TEXT)).toBeVisible();
    // It is no answer: nothing else opens
    await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
    await expect(button(page, "Open setup")).toHaveCount(0);
  };
  await left();
  await page.screenshot({ path: `screenshots/${info.project.name}-output-held.png` });
  await button(page, "Read the warning").click();
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  await button(page, "Leave it to an admin").click();
  // The next one to open the page gets the warning too, at any address
  await page.goto("/#/zones");
  await page.reload();
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  expect(state.flash_warning.held).toBe(true);

  // An admin answers in another browser
  await button(page, "Continue without it").click();
  await left();
  state.flash_warning = { answered: true, held: false, limiter: false, answered_at: 1766600000 };
  live.send(JSON.stringify({ type: "config_changed", data: { document: "system", revision: 1 } }));
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  await expect(page.getByText(HELD_TEXT)).toHaveCount(0);
});

test("reading the warning again keeps the limiter choice", async ({ page }) => {
  const state = await node(page);
  await page.goto("/");
  await button(page, "Start").click();
  await button(page, "Turn on the flash limiter for all zones").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await button(page, "Flashing lights").click();
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Continue").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  expect(state.flash_warning.limiter).toBe(true);
  // Taking it back is a choice of its own
  await button(page, "Flashing lights").click();
  await button(page, "Don't turn it on in new zones").click();
  await expect.poll(() => state.flash_warning.limiter).toBe(false);
});

test("a finished setup opened again keeps the limiter choice", async ({ page }) => {
  const state = await node(page);
  await page.goto("/");
  await button(page, "Skip setup").click();
  await button(page, "Turn on the flash limiter for all zones").click();
  await button(page, "Open setup").click();
  await button(page, "Start").click();
  for (let step = 0; step < 6; step++) await button(page, "Continue").click();
  await button(page, "Finish").click();
  // It starts over, but doesn't ask what the node knows; the warning is one press away
  await button(page, "Open setup").click();
  await button(page, "Start").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await button(page, "Flashing lights").click();
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Continue").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  expect(state.flash_warning.limiter).toBe(true);
  expect(state.zones.zones.map((z) => z.flash_limiter.enabled)).toEqual(state.zones.zones.map(() => true));
});
