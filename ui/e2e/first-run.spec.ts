import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

interface State {
  zones: { revision: number; zones: { id: string; flash_limiter: { enabled: boolean } }[] };
}

const read = (): State => JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

// A browser that has not been through it
test.use({ storageState: { cookies: [], origins: [] } });

/** A simulated node whose zones don't limit flashes. */
async function node(page: Page): Promise<State> {
  const state = read();
  for (const zone of state.zones.zones) zone.flash_limiter.enabled = false;
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/zones") return route.fulfill({ json: state.zones });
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
  await button(page, "Turn on the flash limiter for all zones").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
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
  await page.reload();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-first-run.png` });
  for (let step = 0; step < 5; step++) await button(page, "Continue").click();
  await button(page, "Skip this step").click();
  await button(page, "Finish").click();
  await button(page, "Open setup").click();
  await expect(page.getByRole("heading", { name: "Add other devices" })).toBeVisible();
});

/** A browser that had the limiter turned on for every zone, which were switched off again since. */
async function limitedBefore(page: Page, state: State): Promise<void> {
  const limiter = { on: true, zones: state.zones.zones.map((z) => z.id) };
  await page.addInitScript((value) => localStorage.setItem("folo.wizards", value), JSON.stringify({ limiter }));
}

const limiters = (state: State): boolean[] => state.zones.zones.map((z) => z.flash_limiter.enabled);

test("the limiter button covers zones it had limited once", async ({ page }) => {
  const state = await node(page);
  await limitedBefore(page, state);
  await page.goto("/");
  await button(page, "Start").click();
  // On its own it leaves a zone that was switched off
  expect(limiters(state)).toEqual(limiters(state).map(() => false));
  await button(page, "Turn on the flash limiter for all zones").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  expect(limiters(state)).toEqual(limiters(state).map(() => true));
});

test("an earlier limiter choice is taken back only by its own button", async ({ page }) => {
  const state = await node(page);
  await limitedBefore(page, state);
  await page.goto("/");
  await button(page, "Start").click();
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Don't turn it on in new zones").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  const saved = await page.evaluate(() => localStorage.getItem("folo.wizards") ?? "{}");
  expect((JSON.parse(saved) as { limiter: object }).limiter).toEqual({ on: false, zones: [] });
});

test("reading the warning again keeps the limiter choice", async ({ page }) => {
  await node(page);
  await page.goto("/");
  await button(page, "Start").click();
  await button(page, "Turn on the flash limiter for all zones").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  const choice = () =>
    page.evaluate(() => JSON.parse(localStorage.getItem("folo.wizards") ?? "{}").limiter.on as boolean);
  await button(page, "Flashing lights").click();
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Continue").click();
  await expect(page.getByRole("heading", { name: "This computer's job" })).toBeVisible();
  expect(await choice()).toBe(true);
  // Taking it back is a choice of its own
  await button(page, "Flashing lights").click();
  await button(page, "Don't turn it on in new zones").click();
  expect(await choice()).toBe(false);
});

test("a finished setup opened again keeps the limiter choice", async ({ page }) => {
  await node(page);
  await page.goto("/");
  await button(page, "Skip setup").click();
  await button(page, "Turn on the flash limiter for all zones").click();
  await button(page, "Open setup").click();
  await button(page, "Start").click();
  for (let step = 0; step < 6; step++) await button(page, "Continue").click();
  await button(page, "Finish").click();
  // It starts over, and so asks again
  await button(page, "Open setup").click();
  await button(page, "Start").click();
  await expect(page.getByRole("heading", { name: "Flashing lights" })).toBeVisible();
  await expect(button(page, "Continue without it")).toHaveCount(0);
  await button(page, "Continue").click();
  const saved = await page.evaluate(() => localStorage.getItem("folo.wizards") ?? "{}");
  expect((JSON.parse(saved) as { limiter: { on: boolean } }).limiter.on).toBe(true);
});
