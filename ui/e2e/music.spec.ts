import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

// The state of a node with one zone and a 60-LED strip, captured from the node
// itself; no lights are behind it
const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

interface State {
  show: { revision: number; scenes: { layers_by_role: Record<string, { name: string }[]> }[] };
}

/** A node that keeps the show document it is sent. */
async function node(page: Page): Promise<{ names: () => string[] }> {
  const now = structuredClone(state);
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path === "/show" && route.request().method() === "PUT") {
      const sent = route.request().postDataJSON() as State["show"];
      now.show = { ...sent, revision: now.show.revision + 1 };
      return route.fulfill({ json: now.show });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return { names: () => now.show.scenes[0]?.layers_by_role["strip.main"]?.map((l) => l.name) ?? [] };
}

test("segments are listed, edited, saved and brought back", async ({ page }, info) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const server = await node(page);
  await page.goto("/");
  const rows = page.getByRole("button", { name: /^Select / });
  await expect(rows).toHaveCount(3);

  await page.getByRole("button", { name: "Add segment" }).click();
  await expect(rows).toHaveCount(4);
  await expect.poll(() => server.names().length).toBe(4);
  // The canvases redraw on the next frame, which a busy machine delays
  await page.waitForTimeout(500);
  await page.screenshot({ path: `screenshots/${info.project.name}-music.png`, fullPage: true });

  const clear = page.getByRole("button", { name: "Clear" });
  await clear.click();
  await page.getByRole("button", { name: "Confirm clear" }).click();
  await expect(rows).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows).toHaveCount(4);
  await expect.poll(() => server.names().length).toBe(4);
  expect(problems).toEqual([]);
});

test("a folded card stays folded", async ({ page }) => {
  await node(page);
  await page.goto("/");
  const title = page.getByRole("button", { name: "Segments" });
  await title.click();
  await expect(title).toHaveAttribute("aria-expanded", "false");
  await page.reload();
  await expect(title).toHaveAttribute("aria-expanded", "false");
});
