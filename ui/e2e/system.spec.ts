import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as object;

const status = {
  running: true,
  id: "node",
  version: "0.0.0",
  role: "controller",
  launch: "foreground",
  mode: "user",
  home: "/srv/folo",
  data: "/srv/folo/data",
  log: "/srv/folo/node.log",
  listen: { address: "127.0.0.1", port: 8778 },
  overrides: [],
  pairing: { sources: 1 },
  workers: { engine: { state: "running", pid: 1, restarts: 2 } },
  providers: [{ id: "hyperion", kind: "hyperion", enabled: true, state: "connected" }],
};

const lines = [
  { time_ms: 1000, level: "info", source: "node", message: "Started" },
  { time_ms: 2000, level: "debug", source: "node", message: "Detail" },
  { time_ms: 3000, level: "error", source: "hue", message: "Bridge unreachable" },
];

/** A node that refuses the first restore it is sent, and takes the next. */
async function node(page: Page, remote = false): Promise<{ restores: () => number; problems: string[] }> {
  let restores = 0;
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  const refuse = (code: string, details = {}) => ({ error: { code, message: code, details } });
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: state });
    if (["/library/items", "/clients", "/auth/requests"].includes(path)) return route.fulfill({ json: [] });
    if (path === "/system/status") {
      if (remote) return route.fulfill({ status: 403, json: refuse("loopback_only") });
      return route.fulfill({ json: status });
    }
    if (path === "/system/reload") {
      return route.fulfill({ json: { applied: ["zones"], restart_required: ["listen.port"] } });
    }
    if (path === "/system/logs") return route.fulfill({ json: { lines } });
    if (path === "/system/backup") return route.fulfill({ body: "PK", contentType: "application/zip" });
    if (path === "/system/restore") {
      // WebKit doesn't show a file's bytes here, so the two are told apart by count
      if (++restores > 1) return route.fulfill({ status: 204 });
      return route.fulfill({
        status: 422,
        json: refuse("structural_error", { path: "zones.json", reason: "not JSON" }),
      });
    }
    return route.fulfill({ status: 404, json: refuse("not_found") });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return { restores: () => restores, problems };
}

test("status, logs, backup and restore", async ({ page }, info) => {
  const server = await node(page);
  await page.goto("/#/system");
  await expect(page.getByText("/srv/folo/node.log")).toBeVisible();
  // On the node's own computer there is no session to end
  await expect(page.getByRole("button", { name: "Sign out" })).toHaveCount(0);
  await page.getByRole("button", { name: "Reload settings from disk" }).click();
  await expect(page.getByText("Restart FOLO to apply: listen.port")).toBeVisible();

  await page.getByRole("button", { name: "Logs", exact: true }).click();
  const log = page.getByRole("list", { name: "Log lines, newest first" });
  await expect(log.getByRole("listitem")).toHaveCount(2);
  await page.getByRole("searchbox").fill("bridge");
  await expect(log.getByRole("listitem")).toHaveCount(1);

  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download backup" }).click();
  expect((await download).suggestedFilename()).toMatch(/^folo-backup-\d{8}T\d{6}Z\.zip$/);

  const picker = page.locator('input[type="file"]');
  const restore = page.getByRole("button", { name: "Restore", exact: true });
  const file = { name: "backup.zip", mimeType: "application/zip", buffer: Buffer.from("PK") };
  await picker.setInputFiles(file);
  await restore.click();
  expect(server.restores()).toBe(0);
  await page.getByRole("button", { name: "Replace all?" }).click();
  await expect(page.getByRole("alert")).toContainText("zones.json: not JSON");
  await restore.click();
  await page.getByRole("button", { name: "Replace all?" }).click();
  await expect(page.getByText("Restored", { exact: true })).toBeVisible();
  await expect(restore).toHaveCount(0);
  await page.screenshot({ path: `screenshots/${info.project.name}-system.png`, fullPage: true });
  expect(server.problems).toEqual([]);
});

test("another computer is told why the folders are missing", async ({ page }) => {
  await node(page, true);
  await page.goto("/#/system");
  await expect(page.getByText(/only in a browser on the computer/)).toBeVisible();
});
