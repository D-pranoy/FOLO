import { readFileSync } from "node:fs";

import { expect, test, type Page } from "@playwright/test";

interface Zone {
  id: string;
  name: string;
  hue_sync: { mode: string; configuration_id: string };
}
interface Stored {
  info: { role: string };
  zones: { revision: number; zones: Zone[] };
  providers: { revision: number; providers: object[] };
}

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as Stored;
const PRINT = "ab".repeat(32);

const bridge = {
  id: "h1",
  kind: "hue",
  name: "Living room bridge",
  enabled: true,
  rate_hz: 40,
  output: "element",
  settings: { kind: "hue", bridge_id: "001788fffe000001", address: "bridge.test", streaming_mode: "managed" },
};

/** A node with the given answers; anything else is an empty list. Records what was sent. */
async function serve(page: Page, now: Stored, routes: Record<string, (body: Record<string, unknown>) => unknown>) {
  const sent: { route: string; body: unknown }[] = [];
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = `${request.method()} ${new URL(request.url()).pathname.replace("/api/v1", "")}`;
    if (path === "GET /state") return route.fulfill({ json: now });
    if (path === "GET /zones") return route.fulfill({ json: now.zones });
    const body = (request.postDataJSON() ?? {}) as Record<string, unknown>;
    if (request.method() !== "GET") sent.push({ route: path, body });
    return route.fulfill({ json: routes[path]?.(body) ?? [] });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return sent;
}

test("pairs a bridge, and takes it over only after the confirmation", async ({ page }) => {
  const now = structuredClone(state);
  now.info.role = "controller";
  let taken = true;
  let asked = 0;
  const sent = await serve(page, now, {
    "POST /providers/discover": () => [
      { kind: "hue", id: "001788fffe000001", name: "Living room bridge", address: "bridge.test" },
    ],
    "POST /providers": () => {
      now.providers = { ...now.providers, revision: now.providers.revision + 1, providers: [bridge] };
      return bridge;
    },
    "POST /providers/h1/hue/pair": (body) => {
      if (!asked && !body.certificate_sha256) {
        return { state: "failed", message: "not signed by Signify", certificate_sha256: PRINT };
      }
      return ++asked < 3
        ? { state: "waiting", message: "Press the link button on the bridge", seconds_left: 31 - asked }
        : { state: "paired", message: "Paired" };
    },
    "GET /providers/h1/admin/entertainment": () => ({
      areas: [{ id: "a1", name: "TV", lights: ["Lamp"], in_use_by_another_app: taken }],
    }),
    "GET /providers/h1/admin/entertainment_take_over": () => ({ would: "Stops the stream of another app" }),
    "POST /providers/h1/admin/entertainment_take_over": () => {
      taken = false;
      return { stopped: [] };
    },
  });

  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Pair a Hue bridge" }).click();
  const wizard = page.locator(".wizard");
  await wizard.getByRole("button", { name: "Search the network" }).click();
  await wizard.getByRole("button", { name: /Living room bridge/ }).click();
  await wizard.getByRole("button", { name: "Start" }).click();

  await expect(page.getByRole("heading", { name: "Trust its certificate?" })).toBeFocused();
  await expect(wizard.getByText("bridge.test", { exact: true })).toBeVisible();
  const accept = wizard.getByRole("button", { name: "Pair with this certificate" });
  await expect(accept).toBeDisabled();
  await wizard.getByLabel(/type the last 4 characters/).fill("abab");
  await accept.click();
  await expect(wizard.getByRole("timer")).toHaveText("30 s left");
  await expect(page.getByRole("heading", { name: "In use by another app" })).toBeVisible();
  const pairings = sent.filter((s) => s.route.endsWith("/hue/pair")).map((s) => s.body);
  expect(pairings).toEqual([{}, { certificate_sha256: PRINT }, {}, {}]);

  const takeOvers = () => sent.filter((s) => s.route.endsWith("/entertainment_take_over")).length;
  await wizard.getByRole("button", { name: "Take over…" }).click();
  await expect(wizard.getByRole("alertdialog")).toContainText("Stops the stream of another app");
  expect(takeOvers()).toBe(0);
  await wizard.getByRole("button", { name: "Take over", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Your bridge is paired" })).toBeVisible();
  expect(takeOvers()).toBe(1);
  await wizard.getByRole("button", { name: "Finish" }).click();
  await expect(wizard).toHaveCount(0);
});

test("a typed address is added only once the person says it is their bridge", async ({ page }) => {
  const now = structuredClone(state);
  const claim = { bridge_id: "001788fffe000001", name: "Hue", model: "BSB002", address: "192.0.2.4", signed: false };
  const sent = await serve(page, now, {
    "POST /providers/hue/probe": () => claim,
    "POST /providers": () => {
      now.providers = { ...now.providers, revision: now.providers.revision + 1, providers: [bridge] };
      return bridge;
    },
  });
  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Pair a Hue bridge" }).click();
  const wizard = page.locator(".wizard");
  await wizard.getByLabel("Or type its address").fill("192.0.2.4");
  await wizard.getByRole("button", { name: "Ask this address" }).click();
  await expect(page.getByRole("heading", { name: "Is this your bridge?" })).toBeFocused();
  await expect(wizard.getByText("0017 88ff fe00 0001")).toBeVisible();
  expect(sent).toEqual([{ route: "POST /providers/hue/probe", body: { address: "192.0.2.4" } }]);
  await wizard.getByRole("button", { name: "Yes, use this bridge" }).click();
  await expect(page.getByRole("heading", { name: "Press the button on the bridge" })).toBeVisible();
  expect(sent.at(-1)?.body).toMatchObject({ settings: { bridge_id: claim.bridge_id, address: claim.address } });
});

test("a known bridge at another address keeps its own one when the person doesn't pair", async ({ page }) => {
  const now = structuredClone(state);
  now.providers.providers = [bridge];
  const claim = { bridge_id: "001788fffe000001", name: "Hue", model: "BSB002", address: "192.0.2.4", signed: false };
  const sent = await serve(page, now, {
    "POST /providers/hue/probe": () => claim,
    "POST /providers/h1/hue/pair": () => ({
      state: "failed",
      message: "not signed by Signify",
      certificate_sha256: PRINT,
      certificate_changed: true,
    }),
  });
  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Pair a Hue bridge" }).click();
  const wizard = page.locator(".wizard");
  await wizard.getByLabel("Or type its address").fill("192.0.2.4");
  await wizard.getByRole("button", { name: "Ask this address" }).click();
  await expect(wizard.getByText(/keeps that address/)).toBeVisible();
  await wizard.getByRole("button", { name: "Yes, use this bridge" }).click();
  await wizard.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("heading", { name: "This bridge's certificate has changed" })).toBeVisible();
  await wizard.getByRole("button", { name: "Don't pair" }).click();
  expect(sent.map((s) => s.route)).toEqual(["POST /providers/hue/probe", "POST /providers/h1/hue/pair"]);
  expect(sent[1]?.body).toEqual({ address: "192.0.2.4" });
});

test("a bridge from an earlier build says to pair it again, next to the button for it", async ({ page }) => {
  const now = structuredClone(state);
  now.providers.providers = [bridge];
  await serve(page, now, {});
  const message = "Pair this bridge again: press Pair, then the button on the bridge";
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    const status = { sources: {}, zones: {}, providers: { h1: { state: "error", message } } };
    ws.onMessage(() => ws.send(JSON.stringify({ type: "status", data: status })));
  });
  await page.goto("/#/devices");
  await expect(page.getByText(message)).toBeVisible();
  await page.getByRole("button", { name: "Pair", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Press the button on the bridge" })).toBeVisible();
});

test("a changed certificate is a warning, and a second tap on Start doesn't accept it", async ({ page }) => {
  const now = structuredClone(state);
  now.providers.providers = [bridge];
  const sent = await serve(page, now, {
    "POST /providers/h1/hue/pair": () => ({
      state: "failed",
      message: "not signed by Signify",
      certificate_sha256: PRINT,
      certificate_changed: true,
    }),
  });
  await page.goto("/#/devices");
  await page.getByRole("button", { name: "Pair", exact: true }).click();
  const primary = page.locator(".wizard .answers button").first();
  await expect(primary).toHaveText("Start");
  await primary.click();
  await expect(page.getByRole("heading", { name: "This bridge's certificate has changed" })).toBeVisible();
  await expect(page.getByRole("alert")).toContainText("another device pretended to be your bridge");
  await primary.click();
  await expect(page.getByRole("heading", { name: "Find your Hue bridge" })).toBeVisible();
  expect(sent.map((s) => s.body)).toEqual([{}]);
});

test("a zone's sync is previewed, its conflicts settled, and only then turned on", async ({ page }) => {
  const now = structuredClone(state);
  now.info.role = "controller";
  now.providers.providers = [bridge];
  const zone = now.zones.zones[0] as Zone;
  const save = (change: Partial<Zone>): Zone => {
    now.zones = { ...now.zones, revision: now.zones.revision + 1, zones: [{ ...zone, ...change }] };
    return now.zones.zones[0] as Zone;
  };
  const conflicts = [{ key: "name", folo: zone.name, hue: "Party" }];
  const link = { mode: "two_way", configuration_id: "a1" };
  const sent = await serve(page, now, {
    "GET /providers/h1/admin/entertainment": () => ({ areas: [{ id: "a1", name: "Party", lights: ["Lamp"] }] }),
    [`PUT /zones/${zone.id}`]: (body) => save(body as unknown as Zone),
    "POST /providers/h1/admin/zone_sync": (body) => {
      const base = {
        changes_bridge: false,
        configuration_id: "a1",
        base: null,
        zone,
        conflicts: [] as object[],
        seen: "s1",
      };
      if (!body.resolutions) return { ...base, applied: false, conflicts };
      const synced = { ...zone, name: "Party", hue_sync: { mode: "two_way", configuration_id: "a1" } };
      if (!body.dry_run) save(synced);
      return { ...base, applied: !body.dry_run, zone: synced };
    },
  });
  const writes = () => sent.filter((s) => (s.body as { dry_run?: boolean }).dry_run !== true).map((s) => s.route);

  await page.goto(`/#/zones/${zone.id}`);
  await page.getByRole("group", { name: "Hue sync" }).getByRole("button", { name: "Two-way" }).click();
  const wizard = page.locator(".wizard");
  await wizard.getByRole("radio", { name: /Party/ }).check();
  await wizard.getByRole("button", { name: "Show what changes" }).click();

  await expect(page.getByRole("heading", { name: "Both sides changed" })).toBeVisible();
  await expect(wizard.getByRole("button", { name: "Show what changes" })).toBeDisabled();
  await wizard.getByRole("radio", { name: /^Hue/ }).check();
  await wizard.getByRole("button", { name: "Show what changes" }).click();
  await expect(wizard.getByText("Its name becomes “Party”.")).toBeVisible();
  expect(writes()).toEqual([]);

  await wizard.getByRole("button", { name: "Turn sync on" }).click();
  await expect(page.getByText("In step with “Party”.")).toBeVisible();
  // Turned on and synced in one request, which names the preview it is of
  expect(writes()).toEqual(["POST /providers/h1/admin/zone_sync"]);
  const resolutions = { name: "hue" };
  expect(sent.at(-1)?.body).toEqual({ zone_id: zone.id, link, resolutions, if_seen: "s1", dry_run: false });
});
