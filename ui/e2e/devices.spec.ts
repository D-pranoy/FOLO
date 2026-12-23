import { readFileSync } from "node:fs";

import { expect, test } from "@playwright/test";

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as {
  providers: object;
};

const wled = {
  id: "w1",
  kind: "wled",
  name: "Desk strip",
  enabled: true,
  rate_hz: 60,
  output: "element",
  settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
};

test("changes a device only after the confirmation", async ({ page }) => {
  const changes: unknown[] = [];
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") {
      return route.fulfill({ json: { ...state, providers: { ...state.providers, providers: [wled] } } });
    }
    if (route.request().method() === "POST" && path === "/providers/w1/admin/power") {
      changes.push(route.request().postDataJSON());
      return route.fulfill({ json: {} });
    }
    if (path === "/providers/w1/admin/info") {
      return route.fulfill({ json: { name: "Desk strip", on: true, bri: 128, leds: { count: 60 }, segments: [] } });
    }
    if (path.startsWith("/providers/w1/admin/")) return route.fulfill({ json: { current: {}, changes: [] } });
    return route.fulfill({ json: [] });
  });

  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Settings on the device" }).click();
  await page.getByRole("button", { name: "Turn off" }).click();
  await expect(page.getByRole("alertdialog")).toContainText("Turn the device off.");
  expect(changes).toEqual([]);
  await page.getByRole("button", { name: "Apply" }).click();
  await expect.poll(() => changes).toEqual([{ on: false }]);
});
