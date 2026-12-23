import { readFileSync } from "node:fs";

import { expect, test } from "@playwright/test";

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as {
  info: { role: string };
  sources: { revision: number; sources: object[] };
};

test("an open invite is cancelled and a source unpaired, each after a second click", async ({ page }) => {
  const now = structuredClone(state);
  now.info.role = "controller";
  const inputs = {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  };
  now.sources.sources = [{ id: "desk", name: "Desk PC", role: "owner", public_key: "", surfaces: [], inputs }];
  const expires = Math.floor(Date.now() / 1000) + 600;
  let invites = [
    { id: "kept", uses: 1, expires },
    { id: "open", uses: 1, expires },
  ];
  const deleted: string[] = [];
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    const method = route.request().method();
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path === "/sources/invites" && method === "GET") return route.fulfill({ json: invites });
    if (method === "DELETE") {
      deleted.push(path);
      if (path === "/sources/invites/open") invites = invites.filter((i) => i.id !== "open");
      if (path === "/sources/desk") now.sources = { ...now.sources, revision: now.sources.revision + 1, sources: [] };
      return route.fulfill({ status: 204 });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");

  // Two alike are told apart by their number
  const cancel = page.getByRole("button", { name: /^Cancel invite/ });
  await page.getByRole("button", { name: "Cancel invite 2", exact: true }).click();
  expect(deleted).toEqual([]);
  await page.getByRole("button", { name: "Cancel it? 2", exact: true }).click();
  await expect(cancel).toHaveCount(1);

  await page.getByRole("button", { name: "Desk PC", exact: true }).click();
  await page.getByRole("button", { name: "Unpair" }).click();
  expect(deleted).toEqual(["/sources/invites/open"]);
  await page.getByRole("button", { name: "Unpair it?" }).click();
  await expect(page.getByRole("button", { name: "Desk PC", exact: true })).toHaveCount(0);
  expect(deleted).toEqual(["/sources/invites/open", "/sources/desk"]);
  expect(problems).toEqual([]);
});
