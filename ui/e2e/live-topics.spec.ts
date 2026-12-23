import { readFileSync } from "node:fs";

import { expect, test } from "@playwright/test";

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as {
  zones: { zones: { surfaces: { sources?: string[] }[] }[] };
};
const played = state.zones.zones[0]?.surfaces[0]?.sources?.[0] ?? "local";

const parts = {
  input: {
    state: "ok",
    label: "Speakers",
    rate: 48000,
    channels: 2,
    packets_per_s: 100,
    delay_ms: 10,
    glitches: 0,
    peaks_db: [-6, -9],
    clip: false,
    gain_db: 0,
    auto_gain_db: 0,
  },
  beat: { bpm: 124, confidence: 1, locked: true, phase: 0, bar_beat: 1 },
  media: { state: "playing", app: "Player", title: "A song", artist: "A band", album: "", art: 0, colors: [] },
};

test("the meters, tempo and now playing are asked for, as the node sends only that", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const path = new URL(route.request().url()).pathname.replace("/api/v1", "");
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path === `/sources/${played}`) {
      const audio = { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false };
      const inputs = { audio, media: { enabled: true }, screens: [] };
      return route.fulfill({ json: { id: played, inputs } });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  // Like the node: a status holds what its client subscribed to, and no more
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    const topics = new Set<string>();
    ws.onMessage((message) => {
      const sent = JSON.parse(String(message)) as { subscribe?: string[]; unsubscribe?: string[] };
      for (const topic of sent.subscribe ?? []) topics.add(topic);
      for (const topic of sent.unsubscribe ?? []) topics.delete(topic);
      const asked = Object.entries(parts).filter(([name]) => topics.has(`${name}:${played}`));
      if (!topics.has("status") && !asked.length) return;
      const source = { state: "connected", ...Object.fromEntries(asked) };
      const data = { sources: { [played]: source }, zones: {}, providers: {} };
      ws.send(JSON.stringify({ type: "status", data }));
    });
  });
  await page.goto("/");

  // The zone bar
  await expect(page.getByText("Speakers", { exact: true }).first()).toBeVisible();
  await expect(page.getByRole("button", { name: /A song · A band/ })).toBeVisible();
  await expect(page.getByText("124").first()).toBeVisible();
  // The audio input panel, which is under Sources
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Sources" }).click();
  await expect(page.getByText(/48 kHz · 2 ch/)).toBeVisible();
  await expect(page.getByText("-6 dB")).toBeVisible();
  expect(problems).toEqual([]);
});
