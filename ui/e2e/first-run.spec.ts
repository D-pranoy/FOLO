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
  await expect(page.getByRole("heading", { name: "Add a source" })).toBeVisible();
});
