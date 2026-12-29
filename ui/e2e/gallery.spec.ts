import { expect, type Page, test } from "@playwright/test";

/** Every element's backdrop filter, and whether an ancestor has one too. */
function filters(page: Page): Promise<{ count: number; nested: number }> {
  return page.evaluate(() => {
    const has = (element: Element): boolean => {
      const style = getComputedStyle(element);
      const value = style.backdropFilter || style.getPropertyValue("-webkit-backdrop-filter");
      return Boolean(value) && value !== "none";
    };
    const found = [...document.querySelectorAll("*")].filter(has);
    const nested = found.filter((element) => {
      for (let up = element.parentElement; up; up = up.parentElement) if (has(up)) return true;
      return false;
    });
    return { count: found.length, nested: nested.length };
  });
}

/** Chromium takes prefers-reduced-transparency from the machine; WebKit doesn't know it. */
async function preferTransparency(page: Page, browserName: string, value: "reduce" | "no-preference") {
  if (browserName !== "chromium") return;
  const session = await page.context().newCDPSession(page);
  await session.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-transparency", value }] });
}

test.beforeEach(async ({ page, browserName }) => {
  await preferTransparency(page, browserName, "no-preference");
});

test("the gallery is glass over glow, from this server alone", async ({ page, baseURL }, info) => {
  const problems: string[] = [];
  page.on("console", (message) => message.type() === "error" && problems.push(message.text()));
  page.on("pageerror", (error) => problems.push(error.message));
  page.on("request", (request) => {
    const url = request.url();
    if (!url.startsWith("data:") && !url.startsWith(`${baseURL}/`)) problems.push(`request to ${url}`);
  });

  await page.goto("/gallery.html");
  await expect(page.getByRole("heading", { name: "Component gallery" })).toBeVisible();

  // Panels blur, and nothing inside them does
  expect(await filters(page)).toEqual({ count: 7, nested: 0 });
  // Quiet at rest
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  expect(problems).toEqual([]);

  await page.screenshot({ path: `screenshots/${info.project.name}-glass.png`, fullPage: true });
});

test("Reduce transparency takes the blur away and is remembered", async ({ page }, info) => {
  await page.goto("/gallery.html");
  await page.getByText("Reduce transparency").click();
  expect((await filters(page)).count).toBe(0);
  await page.screenshot({ path: `screenshots/${info.project.name}-reduced.png`, fullPage: true });

  // The app's own page reads the same setting
  await page.goto("/");
  await expect(page.getByRole("switch", { name: "Reduce transparency" })).toBeChecked();
  expect((await filters(page)).count).toBe(0);
  await page.getByText("Reduce transparency").click();
  // The navigation and the one panel
  expect((await filters(page)).count).toBe(2);
});

test("the system's reduced transparency preference takes the blur away", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "only Chromium can be told the preference");
  await preferTransparency(page, browserName, "reduce");
  await page.goto("/gallery.html");
  await expect(page.getByRole("heading", { name: "Component gallery" })).toBeVisible();
  expect((await filters(page)).count).toBe(0);
});

test("keyboard focus shows the accent ring", async ({ page, browserName }) => {
  // WebKit's Tab skips controls unless the system says otherwise
  test.skip(browserName !== "chromium", "Tab order is the system's in WebKit");
  await page.goto("/gallery.html");
  await expect(page.getByRole("switch", { name: "Reduce transparency" })).toBeAttached();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  const ring = await page.evaluate(() => {
    const style = getComputedStyle(document.activeElement ?? document.body);
    return `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`;
  });
  expect(ring).toBe("solid 2px rgb(179, 107, 255)");
});
