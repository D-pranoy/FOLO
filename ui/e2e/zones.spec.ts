import { readFileSync } from "node:fs";

import { expect, test } from "@playwright/test";

interface Stored {
  zones: { revision: number; zones: Record<string, unknown>[] };
  providers: object;
}

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as Stored;

const wled = {
  id: "w1",
  kind: "wled",
  name: "Shelf",
  enabled: true,
  rate_hz: 60,
  output: "element",
  settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
};

test("sets up a zone, and lights it only after the confirmation", async ({ page }) => {
  const now = structuredClone(state);
  now.providers = { ...now.providers, providers: [wled] };
  const tests: unknown[] = [];
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/zones" && request.method() === "POST") {
      const made = { ...now.zones.zones[0], ...(request.postDataJSON() as object), id: "shelf" };
      now.zones = { ...now.zones, revision: now.zones.revision + 1, zones: [...now.zones.zones, made] };
      return route.fulfill({ status: 201, json: made });
    }
    if (path === "/zones") return route.fulfill({ json: now.zones });
    if (path === "/zones/shelf/test") {
      tests.push(request.postDataJSON());
      return route.fulfill({ status: 202, body: "" });
    }
    if (path === "/providers/w1/admin/info") {
      return route.fulfill({ json: { name: "Shelf strip", leds: { count: 60, lc: 1 }, targets: ["strip"] } });
    }
    return route.fulfill({ json: [] });
  });

  await page.goto("/#/zones");
  await page.getByRole("button", { name: "Set up a new zone" }).click();
  await page.getByLabel("Zone name").fill("Shelf");
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByRole("button", { name: "Show lights" }).click();
  await page.getByRole("checkbox", { name: /Shelf strip/ }).click();
  await page.getByRole("button", { name: "Save and place" }).click();
  await expect(page.getByLabel("Map of the zone's lights, seen from above")).toBeVisible();
  await page.getByRole("button", { name: "Test on the lights…" }).click();
  expect(tests).toEqual([]);
  await page.getByRole("button", { name: "Light them" }).click();
  await page.getByRole("button", { name: "Identify all" }).click();
  await expect.poll(() => tests).toEqual([{ pattern: "identify", target: "", seconds: 6 }]);
});
