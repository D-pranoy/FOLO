import { readFileSync } from "node:fs";

import { expect, test } from "@playwright/test";

interface State {
  zones: { zones: { id: string; surfaces: { id: string }[] }[] };
}

const fixture = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;
const TOKEN = `folo_i_${"made-up".repeat(6)}x`;

test("a program's token is shown once, apart from the card that made it", async ({ page }, info) => {
  const zone = fixture.zones.zones[0];
  const place = { zone: zone?.id, surface: zone?.surfaces[0]?.id };
  let tokens: object[] = [];
  const asked: unknown[] = [];
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: fixture });
    if (path === "/library/items" || path === "/sources/invites") return route.fulfill({ json: [] });
    if (path === "/ingest/tokens" && request.method() === "POST") {
      const body = request.postDataJSON() as { name: string; surfaces: object[] };
      asked.push(body);
      const made = { id: "ingest-1", kind: "surfaces", created: 1, last_used: 0, connected: false, ...body };
      made.surfaces = body.surfaces.map((at) => ({ ...at, exists: true }));
      tokens = [made];
      return route.fulfill({ status: 201, json: { info: made, token: TOKEN } });
    }
    if (path === "/ingest/tokens") return route.fulfill({ json: tokens });
    if (path === "/ingest/tokens/ingest-1" && request.method() === "DELETE") {
      tokens = [];
      return route.fulfill({ status: 204 });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");

  const create = page.getByRole("button", { name: "Create token" });
  await expect(create).toBeDisabled();
  await page.getByRole("textbox", { name: "Program" }).fill("Light script");
  await expect(create).toBeDisabled();
  await page.getByRole("checkbox").first().check();
  // A program may strobe, so it says whether the zone holds that back
  await expect(page.getByText(/The flash limiter is off in/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Turn on the flash limiter there" })).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-ingest.png`, fullPage: true });
  await create.click();
  expect(asked).toEqual([{ name: "Light script", surfaces: [place] }]);

  const token = page.getByRole("textbox", { name: "Ingest token" });
  await expect(token).toHaveValue(TOKEN);
  await expect(token).toBeInViewport();
  // Another can't be made over it, and folding the card leaves it
  await expect(create).toHaveCount(0);
  await page.screenshot({ path: `screenshots/${info.project.name}-ingest-token.png`, fullPage: true });
  await page.getByRole("button", { name: "External ingest tokens" }).click();
  await expect(page.getByRole("button", { name: /^Revoke/ })).toHaveCount(0);
  await expect(token).toHaveValue(TOKEN);
  await page.getByRole("button", { name: "External ingest tokens" }).click();

  await page.getByRole("button", { name: "Done, hide the token" }).click();
  await expect(token).toHaveCount(0);
  await expect(page.getByText("Never used")).toBeVisible();
  // It takes two clicks
  const revoke = page.getByRole("button", { name: /^Revoke/ });
  await revoke.click();
  await revoke.click();
  await expect(revoke).toHaveCount(0);
  expect(problems).toEqual([]);
});
