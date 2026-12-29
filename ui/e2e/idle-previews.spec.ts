import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

// Nothing moves at rest, the active effect included
// (docs/specs/visual-design.md#performance-rules, rule 2).

const read = (path: string): unknown => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
const scene = (pack: string, id: string) => ({
  ref: `folo/${pack}:${id}`,
  pack: `folo/${pack}`,
  item: read(`../../packs/folo/${pack}/scenes/${id}.json`) as { scene: { layers_by_role: object } },
});

/** The scene gallery of a node whose zone plays EDM festival. */
async function gallery(page: Page): Promise<void> {
  const edm = scene("genres", "edm");
  const state = read("./fixtures/state.json") as { show: { scenes: { layers_by_role: object }[] } };
  for (const playing of state.show.scenes) playing.layers_by_role = edm.item.scene.layers_by_role;
  await page.route("**/api/v1/**", (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/library/packs/folo%2Fcore") {
      return route.fulfill({ json: read("../../packs/folo/core/folo-pack.json") });
    }
    if (path === "/library/items" && url.searchParams.get("type") === "scenes") {
      return route.fulfill({ json: [edm, scene("genres", "jazz")] });
    }
    return route.fulfill({ json: [] });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/scenes");
  await expect(active(page)).toHaveAttribute("aria-current", "true");
}

const active = (page: Page) => page.getByRole("button", { name: /^Apply EDM festival/ });
const moving = (page: Page) => page.evaluate(() => document.getAnimations().length);

test("the active effect is marked without motion, and its preview moves only while in use", async ({ page }, info) => {
  await gallery(page);
  await expect.poll(() => moving(page)).toBe(0);
  // Its ring says that it is the active one
  const ring = await active(page).evaluate((button) => getComputedStyle(button).boxShadow);
  expect(ring).not.toBe("none");

  const touch = await page.evaluate(() => matchMedia("(pointer: coarse)").matches);
  if (!touch) {
    await active(page).hover();
    await expect.poll(() => moving(page)).toBe(1);
    await page.mouse.move(0, 0);
    await expect.poll(() => moving(page)).toBe(0);
    await page.getByRole("button", { name: "Save current" }).focus();
    await page.keyboard.press("Shift+Tab");
    for (let i = 0; i < 12 && !(await active(page).evaluate((b) => b === document.activeElement)); i++) {
      await page.keyboard.press("Tab");
    }
    await expect(active(page)).toBeFocused();
    await expect.poll(() => moving(page)).toBe(1);
    return;
  }

  if (!info.project.name.endsWith("chromium")) return; // Touches are driven through the Chrome protocol
  await active(page).scrollIntoViewIfNeeded();
  const box = await active(page).boundingBox();
  if (!box) throw new Error("not shown");
  const session = await page.context().newCDPSession(page);
  const send = (type: "touchStart" | "touchEnd", touchPoints: { x: number; y: number }[]) =>
    session.send("Input.dispatchTouchEvent", { type, touchPoints });
  await send("touchStart", [{ x: box.x + box.width / 2, y: box.y + box.height / 2 }]);
  await expect.poll(() => moving(page), { intervals: [50] }).toBeGreaterThan(0);
  await send("touchEnd", []);
  // Neither the tap's leftover :hover nor its being active keeps it going
  await expect.poll(() => moving(page)).toBe(0);
});
