import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

interface State {
  info: { role: string };
  zones: { revision: number; zones: { surfaces: { sources: string[] }[] }[] };
  sources: { revision: number; sources: Saved[] };
}

interface Saved {
  id: string;
  name: string;
  role: string;
  public_key: string;
  surfaces: string[];
  inputs: {
    audio: object;
    media: { enabled: boolean };
    screens: { id: string; enabled: boolean }[];
  };
}

const fixture = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

const source = (id: string, name: string): Saved => ({
  id,
  name,
  role: "owner",
  public_key: "",
  surfaces: [],
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
});

// An invite in the right form; its key and secret are made up
const INVITE =
  "folo://join?v=1&c=awbfmb6x7xznqlxu&pk=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8" +
  "&a=controller.local:8777&s=q6urq6urq6urq6urq6urqw&e=4000000000&n=Living%20room";

/** A node with its own engine and one paired source that is offline. */
async function node(page: Page, role = "controller") {
  const state = structuredClone(fixture);
  state.info.role = role;
  const surface = state.zones.zones[0]?.surfaces[0];
  if (surface) surface.sources = ["local", "desk"];
  state.sources.sources = [source("desk", "Desk PC")];
  const local = source("local", "Source");
  const joins: unknown[] = [];
  const topics: string[] = [];
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));

  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    const put = request.method() === "PUT";
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path.endsWith("/inputs")) {
      return route.fulfill({
        json: {
          default_output: "Speakers",
          outputs: [{ name: "Speakers" }],
          inputs: [],
          apps: [],
          screens: [{ id: "one", name: "Display", width: 2560, height: 1440, primary: true }],
          media: true,
        },
      });
    }
    if (path.startsWith("/sources/") && put) {
      const item = request.postDataJSON() as Saved;
      state.sources.sources = [...state.sources.sources.filter((s) => s.id !== item.id), item];
      state.sources.revision++;
      return route.fulfill({ json: item });
    }
    if (path === "/sources/invites") {
      const expires = Math.floor(Date.now() / 1000) + 600;
      return route.fulfill({ status: 201, json: { id: "one", code: "made-up-invite-code", expires } });
    }
    if (path === "/sources/local") return route.fulfill({ json: local });
    if (path === "/sources") return route.fulfill({ json: state.sources });
    if (path.startsWith("/zones/") && put) {
      // What the page leaves out stays: the flash limiter (ADR-0049 D21)
      Object.assign(state.zones.zones[0] ?? {}, request.postDataJSON());
      state.zones.revision++;
      return route.fulfill({ json: state.zones.zones[0] });
    }
    if (path === "/zones") return route.fulfill({ json: state.zones });
    if (path === "/system/join") {
      joins.push(request.postDataJSON());
      return route.fulfill({ json: { controller: { id: "c", name: "Living room" }, state: "connected" } });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  // Like the node, it sends a status only to who asked for one
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    ws.onMessage((message) => {
      const wanted = (JSON.parse(String(message)) as { subscribe?: string[] }).subscribe ?? [];
      topics.push(...wanted);
      if (!wanted.includes("status")) return;
      const sources = { local: { state: "connected" }, desk: { state: "offline" } };
      ws.send(JSON.stringify({ type: "status", data: { sources, zones: {}, providers: {} } }));
    });
  });
  return {
    order: () => state.zones.zones[0]?.surfaces[0]?.sources,
    saved: (id: string) => state.sources.sources.find((s) => s.id === id),
    joins,
    topics,
    problems,
  };
}

test("sources are listed, ordered, renamed and invited", async ({ page }, info) => {
  const server = await node(page);
  await page.goto("/#/sources");
  await expect(page.getByText("Connected", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: /^Move Desk PC up/ }).click();
  await expect.poll(server.order).toEqual(["desk", "local"]);
  await page.getByRole("button", { name: /^Remove Desk PC/ }).click();
  await page.getByRole("combobox", { name: /^Add a source to/ }).selectOption("desk");
  await expect.poll(server.order).toEqual(["local", "desk"]);

  await page.getByRole("switch", { name: /^Display/ }).check({ force: true });
  await expect.poll(() => server.saved("local")?.inputs.screens[0]?.enabled).toBe(true);

  await page.getByRole("button", { name: "Desk PC", exact: true }).click();
  const name = page.getByRole("textbox", { name: "Name" });
  await name.fill("Office PC");
  await name.blur();
  await expect.poll(() => server.saved("desk")?.name).toBe("Office PC");

  await page.getByRole("button", { name: "Create invite" }).click();
  const code = page.getByRole("textbox", { name: "Invite code" });
  await expect(code).toHaveValue("made-up-invite-code");
  await page.screenshot({ path: `screenshots/${info.project.name}-sources.png`, fullPage: true });
  await page.getByRole("button", { name: "Hide" }).click();
  await expect(code).toHaveCount(0);
  expect(server.problems).toEqual([]);
});

test("a source joins a controller with its invite", async ({ page }) => {
  const server = await node(page, "source");
  await page.goto("/#/sources");
  const field = page.getByRole("textbox", { name: "Invite link" });
  const join = page.getByRole("button", { name: "Join", exact: true });
  await field.fill("made-up-code");
  await expect(join).toBeDisabled();
  await field.fill(`  ${INVITE}  `);
  await join.click();
  await expect(page.getByText("Connected to Living room")).toBeVisible();
  await expect(field).toHaveValue("");
  expect(server.joins).toEqual([{ code: INVITE }]);
  await expect(page.getByRole("button", { name: "Create invite" })).toHaveCount(0);
  expect(server.problems).toEqual([]);
});
