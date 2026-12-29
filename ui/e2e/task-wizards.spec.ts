// The task wizards (docs/architecture/ui.md#wizards) against a mocked controller.
import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

interface Zone {
  id: string;
  name: string;
  active: boolean;
  surfaces: { sources: string[] }[];
}

interface State {
  info: { role: string };
  zones: { revision: number; zones: Zone[] };
  providers: { revision: number; providers: object[] };
  sources: { revision: number; sources: { id: string; name: string }[] };
  show: { revision: number; active: Record<string, string>; scenes: { id: string; name: string }[] };
}

const read = (): State => JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

const desk = {
  id: "k3xq2mfaq7tc4pzr",
  name: "Desk PC",
  role: "owner",
  public_key: "",
  surfaces: [],
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
};

async function controller(page: Page) {
  const state = read();
  const made = state.zones.zones[0] as Zone;
  const sent: [string, unknown][] = [];
  let invites: { id: string; uses: number; expires: number }[] = [];
  let count = 0;
  let frozen = false;
  const problems: string[] = [];
  let tell: (document: string, revision: number) => void = () => undefined;
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const method = request.method();
    const path = decodeURIComponent(new URL(request.url()).pathname.replace("/api/v1", ""));
    const body: unknown = request.postDataJSON();
    if (method !== "GET") sent.push([`${method} ${path}`, body]);
    if (path === "/state" && frozen) return route.abort();
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/zones" && method === "POST") {
      const zone = { ...structuredClone(made), ...(body as object), id: "shelf" };
      state.zones = { ...state.zones, revision: state.zones.revision + 1, zones: [...state.zones.zones, zone] };
      return route.fulfill({ status: 201, json: zone });
    }
    if (path === "/zones") return route.fulfill({ json: state.zones });
    if (path === "/zones/shelf/activate") {
      const takeOver = (body as { take_over: boolean }).take_over;
      if (!takeOver) return route.fulfill({ json: { active: false, conflicts: [made.id] } });
      for (const zone of state.zones.zones) zone.active = zone.id === "shelf";
      state.zones.revision++;
      return route.fulfill({ json: { active: true, conflicts: [] } });
    }
    if (path.startsWith("/zones/") && method === "PUT") {
      // What the page leaves out stays: the flash limiter (ADR-0049 D21)
      state.zones.zones = state.zones.zones.map((z) => (path === `/zones/${z.id}` ? { ...z, ...(body as Zone) } : z));
      state.zones.revision++;
      return route.fulfill({ json: body as object });
    }
    if (path === "/providers/discover") {
      return route.fulfill({ json: [{ kind: "wled", id: "aabbcc", name: "Shelf strip", address: "wled.test" }] });
    }
    if (path === "/providers" && method === "POST") {
      const provider = { id: "w1", enabled: true, rate_hz: 60, output: "element", ...(body as object) };
      state.providers.providers = [provider];
      state.providers.revision++;
      return route.fulfill({ status: 201, json: provider });
    }
    if (path === "/providers") return route.fulfill({ json: state.providers });
    if (path === "/providers/w1/admin/info") {
      return route.fulfill({ json: { name: "Shelf strip", leds: { count: 60, lc: 1 }, targets: ["strip"] } });
    }
    if (path === "/sources") return route.fulfill({ json: state.sources });
    if (path === "/sources/invites" && method === "POST") {
      const expires = Math.floor(Date.now() / 1000) + 600;
      const id = `invite-${++count}`;
      invites.push({ id, uses: 1, expires });
      return route.fulfill({ status: 201, json: { id, code: `made-up-${id}`, expires } });
    }
    if (path === "/sources/invites") return route.fulfill({ json: invites });
    if (path.startsWith("/sources/invites/")) {
      invites = invites.filter((each) => !path.endsWith(each.id));
      return route.fulfill({ status: 204 });
    }
    if (path === "/sources/join-requests") return route.fulfill({ json: { requests: [] } });
    if (path.startsWith("/scenes/")) {
      const zone = (body as { zone: string }).zone;
      state.show.scenes.push({
        ...structuredClone(state.show.scenes[0] ?? { id: "", name: "" }),
        id: "s9",
        name: "Ocean",
      });
      state.show.active[zone] = "s9";
      state.show.revision++;
      return route.fulfill({ json: {} });
    }
    if (path === "/library/items" && request.url().includes("scenes")) {
      const scene = { ...structuredClone(read().show.scenes[0] ?? {}), id: "ocean", name: "Ocean" };
      return route.fulfill({
        json: [{ ref: "folo/core:ocean", pack: "folo/core", item: { id: "ocean", description: "Slow blue", scene } }],
      });
    }
    if (path === "/library/packs/folo/core") return route.fulfill({ json: { categories: [] } });
    return route.fulfill({ json: [] });
  });
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    tell = (document, revision) => ws.send(JSON.stringify({ type: "config_changed", data: { document, revision } }));
    ws.onMessage(() => {
      const providers = { w1: { state: "connected" } };
      ws.send(JSON.stringify({ type: "status", data: { sources: {}, zones: {}, providers } }));
    });
  });
  return {
    state,
    sent,
    problems,
    /** The node lists another source; `invite` is the one it used, if it is ours. */
    join(source: { id: string; name: string } = desk, invite = "", quiet = false) {
      invites = invites.filter((each) => each.id !== invite);
      const list = [...state.sources.sources, { ...desk, ...source }];
      state.sources = { ...state.sources, revision: state.sources.revision + 1, sources: list };
      if (!quiet) tell("sources", state.sources.revision);
    },
    /** Whether the page can't read the documents anew. */
    freeze: (is: boolean) => (frozen = is),
    /** The node takes an invite back in. */
    giveBack: (id: string) => invites.push({ id, uses: 1, expires: Math.floor(Date.now() / 1000) + 600 }),
    /** An invite's time is over. */
    expire: () => (invites = []),
  };
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const step = (page: Page, title: string) => page.getByRole("heading", { name: title });

test("WLED is found and added, and goes into a new zone", async ({ page }, info) => {
  const server = await controller(page);
  await page.goto("/#/devices");
  await page.getByRole("link", { name: "Add WLED, step by step" }).click();
  await expect(step(page, "Find the WLED light")).toBeFocused();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();
  // Nothing searches the network by itself
  expect(server.sent).toEqual([]);
  await button(page, "Search the network").click();
  expect(server.sent).toEqual([["POST /providers/discover", { kinds: ["wled"] }]]);
  await button(page, "Add Shelf strip").click();
  await expect(step(page, "Check the connection")).toBeVisible();
  await expect(page.getByText(/It answers, with one light:\s+Shelf strip \(RGB, 60 LEDs\)/)).toBeVisible();

  // Left half way, it resumes where it was
  await button(page, "Finish later").click();
  await page.getByRole("link", { name: "Continue: Add WLED" }).click();
  await expect(step(page, "Check the connection")).toBeVisible();
  await button(page, "Continue").click();
  await button(page, "Create a zone").click();

  await page.getByRole("button", { name: /^Room/ }).click();
  await button(page, "Continue").click();
  await expect(button(page, "Continue")).toBeDisabled();
  await page.getByLabel("Zone name").fill("Shelf");
  await page.reload();
  await expect(page.getByLabel("Zone name")).toHaveValue("Shelf");
  await button(page, "Continue").click();
  await button(page, "Show lights").click();
  await page.getByRole("checkbox", { name: /Shelf strip/ }).click();
  await button(page, "Create the zone").click();
  await expect(page.getByLabel("Map of the zone's lights, seen from above")).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-create-zone.png`, fullPage: true });
  // The zone is made: there is no way back to before it
  await expect(button(page, "Back")).toHaveCount(0);
  expect(server.sent.find(([what]) => what === "POST /zones")?.[1]).toMatchObject({
    name: "Shelf",
    type: "room",
    active: false,
  });
  await button(page, "Continue").click();
  await button(page, "Skip this step").click();
  await button(page, "Turn it on").click();
  // Another zone has its lights: that needs its own answer
  await expect(page.getByRole("alertdialog")).toContainText("drives some of these lights");
  await button(page, "Take over").click();
  await page.getByRole("button", { name: /^Ocean/ }).click();
  await expect(page.getByText("Shelf plays Ocean.")).toBeVisible();
  await button(page, "Finish").click();
  await expect(page.getByRole("link", { name: "Create a zone, step by step" })).toBeVisible();
  expect(server.sent.some(([what]) => what === "POST /zones/shelf/test")).toBe(false);
  expect(server.problems).toEqual([]);
});

test("a source is added with an invite", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  const code = page.getByRole("textbox", { name: "Invite for a source, as a link" });
  await expect(code).toHaveValue("made-up-invite-1");
  // It is as good as a password: it stays out of the browser's storage
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("made-up-invite-1");
  // The node's own engine is listed, once something of it was saved
  server.join({ id: "local", name: "Source" });
  await page.waitForTimeout(2500);
  await expect(code).toBeVisible();
  server.join(desk, "invite-1");
  await expect(page.getByText("Desk PC joined.")).toBeVisible();
  await expect(page.getByText("k3xq-2mfa-q7tc-4pzr")).toBeVisible();
  await expect(page.getByText(/Check that the other computer shows this fingerprint/)).toBeVisible();
  await expect(code).toHaveCount(0);
  await button(page, "Continue").click();
  await expect(page.getByLabel("Source name")).toHaveValue("Desk PC");
  await button(page, "Continue").click();
  await page.getByRole("switch").first().check({ force: true });
  await expect.poll(() => server.state.zones.zones[0]?.surfaces[0]?.sources).toContain(desk.id);
  await button(page, "Finish").click();
  await expect(page).toHaveURL(/#\/sources$/);
  expect(server.problems).toEqual([]);
});

test("a source that joined some other way is never taken for the invited one", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  const code = page.getByRole("textbox", { name: "Invite for a source, as a link" });
  await expect(code).toBeVisible();
  // By another invite: this one is still open
  server.join({ id: "b2yz2mfaq7tc4pzr", name: "Other PC" });
  await page.waitForTimeout(2500);
  await expect(code).toBeVisible();
  await expect(page.getByText(/joined\./)).toHaveCount(0);
  // Now this one is used: it could be either, so a person says which
  server.join(desk, "invite-1");
  await expect(page.getByText(/Which computer did you add/)).toBeVisible();
  await page.getByRole("button", { name: /k3xq-2mfa-q7tc-4pzr/ }).click();
  await expect(page.getByText("Desk PC joined.")).toBeVisible();
  await page.reload();
  await expect(page.getByText("Desk PC joined.")).toBeVisible();
});

test("an invite that is over goes, and one left open is told and replaced", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  const code = page.getByRole("textbox", { name: "Invite for a source, as a link" });
  await expect(code).toHaveValue("made-up-invite-1");
  // The node has it no more
  server.expire();
  await expect(code).toHaveCount(0);
  await expect(page.getByText(/invite was used or cancelled/)).toBeVisible();
  await button(page, "Create a new invite").click();
  await expect(code).toHaveValue("made-up-invite-2");

  // Left open: the page says that it still works, and a new one ends it
  await button(page, "Finish later").click();
  await page.getByRole("link", { name: "Continue: Add a source" }).click();
  await expect(page.getByText(/The invite you made works until/)).toBeVisible();
  await expect(code).toHaveCount(0);
  await button(page, "Create a new invite").click();
  await expect(code).toHaveValue("made-up-invite-3");
  expect(server.sent.map(([what]) => what)).toEqual([
    "POST /sources/invites",
    "POST /sources/invites",
    "DELETE /sources/invites/invite-2",
    "POST /sources/invites",
  ]);

  // Its time is over, also when the node doesn't answer
  await page.clock.install();
  await page.reload();
  await expect(page.getByText(/The invite you made works until/)).toBeVisible();
  await page.route("**/api/v1/sources/invites", (route) => route.abort());
  await page.clock.fastForward("11:00");
  await expect(page.getByText("The invite's time is over.")).toBeVisible();
});

test("a source the page's documents don't have yet is waited for", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  const code = page.getByRole("textbox", { name: "Invite for a source, as a link" });
  await expect(code).toBeVisible();
  // The live channel says nothing, and the documents can't be read
  server.freeze(true);
  server.join(desk, "invite-1", true);
  await expect(page.getByText(/invite was used or cancelled/)).toBeVisible();
  await page.waitForTimeout(3000);
  expect(server.problems).toEqual([]);
  server.freeze(false);
  await page.reload();
  await expect(page.getByText("Desk PC joined.")).toBeVisible();

  // With the documents there to read, it needs no live channel at all
  await button(page, "It is another computer").click();
  await button(page, "Create an invite").click();
  await expect(code).toHaveValue("made-up-invite-2");
  server.join({ id: "b2yz2mfaq7tc4pzr", name: "Other PC" }, "invite-2", true);
  await expect(page.getByText("Other PC joined.")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("an invite the node takes back in is open again", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  await expect(page.getByRole("textbox", { name: "Invite for a source, as a link" })).toBeVisible();
  server.expire();
  await expect(page.getByText(/invite was used or cancelled/)).toBeVisible();
  server.giveBack("invite-1");
  await expect(page.getByText(/The invite you made works until/)).toBeVisible();
});

test("a source that was named is never swapped for another", async ({ page }) => {
  const server = await controller(page);
  await page.goto("/#/setup/add-source");
  await button(page, "Continue").click();
  await button(page, "Create an invite").click();
  await expect(page.getByRole("textbox", { name: "Invite for a source, as a link" })).toBeVisible();
  server.join(desk, "invite-1");
  await expect(page.getByText("Desk PC joined.")).toBeVisible();
  await button(page, "Continue").click();
  await expect(page.getByLabel("Source name")).toHaveValue("Desk PC");
  // Unpaired elsewhere, while one that joined some other way is there
  server.state.sources.sources = [];
  server.join({ id: "b2yz2mfaq7tc4pzr", name: "Other PC" });
  await expect(page.getByText("That source isn't there any more.")).toBeVisible();
  // Longer than it takes to look at the invites and the sources again
  await page.waitForTimeout(6000);
  await expect(page.getByText("That source isn't there any more.")).toBeVisible();
  await expect(page.getByLabel("Source name")).toHaveCount(0);
});
