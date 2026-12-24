import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

import { blake2s256 } from "../src/lib/codes/blake2s";

interface State {
  info: { role: string };
  sources: { sources: object[] };
}
const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

/** An invite whose id fits its key, as the page checks. */
function invite(): string {
  const key = new Uint8Array(32).fill(7);
  const alphabet = "abcdefghijklmnopqrstuvwxyz234567";
  const bits = [...blake2s256(key).slice(0, 10)].map((b) => b.toString(2).padStart(8, "0")).join("");
  const id = (bits.match(/.{5}/g) ?? []).map((five) => alphabet[parseInt(five, 2)]).join("");
  const text = (bytes: Uint8Array): string => Buffer.from(bytes).toString("base64url");
  const secret = text(new Uint8Array(16).fill(9));
  return `folo://join?v=1&c=${id}&pk=${text(key)}&a=192.168.1.20:8777&s=${secret}&e=4000000000&n=Studio`;
}

async function node(page: Page, role: string): Promise<{ path: string; body: unknown }[]> {
  const sent: { path: string; body: unknown }[] = [];
  const attic = { id: "attic", name: "Attic", role: "owner", public_key: "key", surfaces: [], inputs: {} };
  const own = { ...state, info: { ...state.info, role }, sources: { ...state.sources, sources: [attic] } };
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (request.method() === "POST") sent.push({ path, body: request.postDataJSON() });
    if (path === "/state") return route.fulfill({ json: own });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path === "/sources/handover") {
      return route.fulfill({ json: { sources: [{ id: "attic", name: "Attic", state: "offline" }] } });
    }
    if (path === "/system/join") {
      return route.fulfill({ json: { controller: { id: "x", name: "Studio" }, state: "connected" } });
    }
    if (path === "/system/leave") return route.fulfill({ status: 204 });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "", details: {} } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return sent;
}

test("a controller hands its sources over, then becomes a source", async ({ page }) => {
  const sent = await node(page, "controller");
  await page.goto("/#/system");
  await page.getByRole("button", { name: "Join another controller", exact: true }).click();
  const code = invite();
  await page.getByLabel("Invite link").fill(code);
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Move them to Studio" }).click();
  await expect(page.getByText("Attic: offline, so it stays here")).toBeVisible();

  // One click isn't enough
  await page.getByRole("button", { name: "Become a source of Studio" }).click();
  expect(sent.map((s) => s.path)).toEqual(["/sources/handover"]);
  await page.getByRole("button", { name: "Stop driving the lights?" }).click();
  await expect(page.getByText("Joined Studio.")).toBeVisible();
  expect(sent.at(-1)).toEqual({ path: "/system/join", body: { code, become_source: true } });
});

test("a source leaves its controller", async ({ page }) => {
  const sent = await node(page, "source");
  await page.goto("/#/system");
  // The card's own title comes first
  await page.getByRole("button", { name: "Leave controller", exact: true }).first().click();
  await page.getByRole("button", { name: "Leave controller", exact: true }).last().click();
  await page.getByRole("button", { name: "Leave now?" }).click();
  await expect(page.getByText("starts over as a controller")).toBeVisible();
  expect(sent.map((s) => s.path)).toEqual(["/system/leave"]);
});
