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

/** The node of fixtures/state.json. */
const OWN = "demo";
const RELEASES = "https://github.com/D-pranoy/FOLO/releases/tag";

/** A row of the update table, with the update 1.2.0 unless `change` says otherwise. */
const update = (id: string, change: object = {}) => ({
  node: id,
  role: "source",
  current: "1.1.0",
  available: "1.2.0",
  state: "available",
  approved: false,
  skipped: false,
  waiting: "",
  progress: 0,
  release_url: `${RELEASES}/v1.2.0`,
  install_type: "windows-headless",
  installs: true,
  message: "",
  checked: 1_766_600_000,
  ...change,
});

const upToDate = { available: "", state: "idle", release_url: "" };

const policy = {
  channel: "stable",
  mode: "approve",
  window: { enabled: false, start: "03:00", end: "05:00", time_zone: "" },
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
    if (path === "/updates") return route.fulfill({ json: { nodes: [update(OWN, upToDate)] } });
    if (path === "/updates/policy") return route.fulfill({ json: policy });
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

/** A controller whose table changes as the page approves and skips. */
async function updating(page: Page): Promise<{ approvals: unknown[]; policies: unknown[]; problems: string[] }> {
  const { problems } = await node(page);
  const approvals: unknown[] = [];
  const policies: unknown[] = [];
  const how = "FOLO can't update itself here. Download the new version from the release page.";
  let rows = [
    update(OWN, { role: "controller" }),
    update("desk"),
    update("tv"),
    update("broken", { state: "failed", message: "FOLO 1.2.0 didn't work, so the version before it runs again." }),
    update("nas", { install_type: "linux-headless", installs: false, message: how }),
  ];
  // Later routes are asked first
  await page.route("**/api/v1/updates**", async (route) => {
    const request = route.request();
    if (request.method() !== "GET") return route.fallback();
    return route.fulfill({ json: { nodes: rows } });
  });
  await page.route("**/api/v1/updates/approve", async (route) => {
    approvals.push(route.request().postDataJSON());
    // Another version has come out for the TV since the page showed it
    rows = rows.map((row) => {
      if (row.node === "tv") return { ...row, available: "1.3.0", release_url: `${RELEASES}/v1.3.0` };
      if (row.node === "desk") return { ...row, approved: true, waiting: "controller" };
      return row.node === OWN ? { ...row, approved: true, state: "downloading", progress: 0.42 } : row;
    });
    const refused = [{ node: "tv", code: "other_version" }];
    return route.fulfill({ status: 202, json: { approved: [OWN, "desk"], refused } });
  });
  await page.route("**/api/v1/updates/policy", async (route) => {
    if (route.request().method() === "GET") return route.fulfill({ json: policies.at(-1) ?? policy });
    policies.push(route.request().postDataJSON());
    return route.fulfill({ json: policies.at(-1) });
  });
  return { approvals, policies, problems };
}

test("updating all sends the versions on the screen, and leaves out what failed", async ({ page }, info) => {
  const server = await updating(page);
  await page.goto("/#/system");
  const all = page.getByRole("button", { name: "Update all 3" });
  await expect(all).toBeVisible();
  await expect(page.getByText("Download the new version from the release page.")).toBeVisible();
  // On a phone the buttons go below the text instead of squeezing it
  const failure = await page.getByText("so the version before it runs again.").boundingBox();
  expect(failure?.width).toBeGreaterThan(200);
  // One each for this node, the desk, the TV and the one that failed; none for the one updated by hand
  await expect(page.getByRole("button", { name: /^Update (This node|desk|tv|broken|nas)$/ })).toHaveCount(4);
  await page.screenshot({ path: `screenshots/${info.project.name}-updates.png`, fullPage: true });

  await all.click();
  expect(server.approvals).toEqual([]);
  await page.getByRole("button", { name: "Lights stop briefly. Update all?" }).click();
  await expect(page.getByText("One update has changed and wasn't approved.")).toBeVisible();
  const shown = [OWN, "desk", "tv"].map((id) => ({ node: id, version: "1.2.0" }));
  expect(server.approvals).toEqual([{ updates: shown }]);
  await expect(page.getByText("Downloading 42%")).toBeVisible();
  await expect(page.getByText("Approved, after the controller's own update")).toBeVisible();
  await expect(page.getByText("→ 1.3.0")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("the update policy and its window are saved, and the page fits", async ({ page }, info) => {
  const server = await updating(page);
  await page.goto("/#/system");
  await page.getByLabel("When an update is found").selectOption("automatic");
  await expect.poll(() => server.policies).toEqual([{ ...policy, mode: "automatic" }]);
  await page.getByText("Install only at a set time of day").click();
  await page.getByLabel("From", { exact: true }).fill("23:30");
  await page.getByLabel("From", { exact: true }).blur();
  const window = { ...policy.window, enabled: true, start: "23:30" };
  await expect.poll(() => server.policies.at(-1)).toEqual({ ...policy, mode: "automatic", window });
  await page.screenshot({ path: `screenshots/${info.project.name}-update-policy.png`, fullPage: true });
  const wider = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(wider).toBeLessThanOrEqual(0);
  expect(server.problems).toEqual([]);
});
