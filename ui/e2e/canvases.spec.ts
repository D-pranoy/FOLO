import { expect, type Locator, type Page, test } from "@playwright/test";

/** A drag from one point of an element to another, as fractions of its box. */
async function drag(page: Page, canvas: Locator, from: [number, number], to: [number, number]): Promise<void> {
  await canvas.scrollIntoViewIfNeeded();
  const box = await canvas.boundingBox();
  if (!box) throw new Error("not shown");
  await page.mouse.move(box.x + from[0] * box.width, box.y + from[1] * box.height);
  await page.mouse.down();
  await page.mouse.move(box.x + to[0] * box.width, box.y + to[1] * box.height, { steps: 6 });
  await page.mouse.up();
}

test("the canvases draw, and ask for no frame at rest", async ({ page }, info) => {
  await page.addInitScript(() => {
    const request = window.requestAnimationFrame.bind(window);
    Object.assign(window, { frameRequests: 0 });
    window.requestAnimationFrame = (callback) => {
      (window as unknown as { frameRequests: number }).frameRequests++;
      return request(callback);
    };
  });
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.goto("/gallery.html");
  const spectrum = page.getByLabel("Spectrum with the segments' frequency and level boxes");
  await spectrum.scrollIntoViewIfNeeded();
  const painted = () =>
    spectrum.evaluate((canvas: HTMLCanvasElement) =>
      canvas
        .getContext("2d")
        ?.getImageData(0, 0, canvas.width, canvas.height)
        .data.some((v) => v > 0),
    );
  await expect.poll(painted).toBe(true);

  const requests = () => page.evaluate(() => (window as unknown as { frameRequests: number }).frameRequests);
  await page.waitForTimeout(500);
  const settled = await requests();
  await page.waitForTimeout(1000);
  expect(await requests()).toBe(settled);
  expect(problems).toEqual([]);

  for (const [name, label] of [
    ["spectrum", "Spectrum with the segments' frequency and level boxes"],
    ["track", "Segment track"],
    ["room", "Map of the zone's lights, seen from above"],
  ] as const) {
    await page
      .getByLabel(label)
      .locator("..")
      .screenshot({ path: `screenshots/${info.project.name}-${name}.png` });
  }
});

test("a drag draws a segment on the track and in the spectrum", async ({ page }) => {
  await page.goto("/gallery.html");
  const count = page.getByTestId("count");
  await expect(count).toHaveText("3 segments");
  const track = page.getByLabel("Segment track");
  // The empty row is the lowest
  const box = await track.boundingBox();
  if (!box) throw new Error("not shown");
  const row = (box.height - 16) / box.height;
  await drag(page, track, [0.1, row], [0.4, row]);
  await expect(count).toHaveText("4 segments");
  await drag(page, page.getByLabel("Spectrum with the segments' frequency and level boxes"), [0.55, 0.1], [0.65, 0.3]);
  await expect(count).toHaveText("5 segments");
});
