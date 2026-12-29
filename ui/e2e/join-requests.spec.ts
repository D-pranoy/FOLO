// Pairing without an invite (ADR-0045), against a mocked node on either side.
import { readFileSync } from "node:fs";

import { expect, type Locator, type Page, test } from "@playwright/test";

interface State {
  info: { role: string };
  sources: { revision: number; sources: { id: string; name: string }[] };
}

const read = (): State => JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

const KEY = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const soon = (): number => Math.floor(Date.now() / 1000) + 600;

interface Asks {
  id: string;
  node: { id: string; name: string; version: string; platform: string };
  verification_code: string;
  expires: number;
  confirmed: boolean;
  approved: boolean;
}

const asks = (id: string, name: string, code: string): Asks => ({
  id,
  node: { id: `${id}2mfaq7tc4pzr`.padEnd(16, "a"), name, version: "1.0.0", platform: "windows-x86_64" },
  verification_code: code,
  expires: soon(),
  confirmed: false,
  approved: false,
});

/** What both sides need, with `serve` answering first. */
async function node(page: Page, role: string, serve: (method: string, path: string, body: unknown) => object | null) {
  const state = read();
  state.info.role = role;
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    const answer = serve(request.method(), path, request.postDataJSON());
    if (answer) return route.fulfill(answer);
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/sources") return route.fulfill({ json: state.sources });
    if (["/library/items", "/sources/invites", "/ingest/tokens"].includes(path)) return route.fulfill({ json: [] });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  return { state, problems };
}

/** Confirms as a person does: the button counts a press only once it has stayed in one place. */
async function press(confirming: Locator): Promise<void> {
  await confirming.scrollIntoViewIfNeeded();
  // As long as it has to stay there, for a slow page that hasn't noticed the move yet
  await confirming.page().waitForTimeout(1100);
  await expect(confirming).toBeEnabled();
  await confirming.click();
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("an admin compares the code and lets a source in", async ({ page }, info) => {
  let requests = [asks("k3xq", "Desk PC", "012345"), asks("b2yz", "Other PC", "777777")];
  const sent: unknown[] = [];
  const { state, problems } = await node(page, "controller", (method, path, body) => {
    if (path === "/sources/join-requests") return { json: { requests, limited_until: soon() } };
    if (method !== "POST" || !path.startsWith("/sources/join-requests/")) return null;
    sent.push([path.slice("/sources/join-requests/".length), body]);
    if (path.endsWith("/reject")) requests = requests.filter((r) => !path.includes(r.id));
    for (const each of requests) if (path === `/sources/join-requests/${each.id}/approve`) each.approved = true;
    return { status: 204 };
  });
  let tell = (): void => undefined;
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    tell = () => ws.send(JSON.stringify({ type: "config_changed", data: { document: "sources", revision: 999 } }));
    ws.onMessage(() => {
      const sources = { k3xq2mfaq7tc4pzr: { state: "pending" } };
      ws.send(JSON.stringify({ type: "status", data: { sources, zones: {}, providers: {} } }));
    });
  });
  await page.goto("/");
  // Told on every page
  await page.getByRole("link", { name: "A source asks to join" }).click();

  const desk = page.getByRole("group", { name: "Request of computer k3xq-2mfa-q7tc-4pzr" });
  const other = page.getByRole("group", { name: "Request of computer b2yz-2mfa-q7tc-4pzr" });
  await expect(desk.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
  await expect(desk).toContainText("k3xq-2mfa-q7tc-4pzr");
  await expect(desk).toContainText("both screens in view");
  await expect(page.getByText(/No more requests are taken until/)).toBeVisible();
  const allow = desk.getByRole("button", { name: "The codes match, let it in" });
  // Neither the default nor the first answer
  await expect(allow).not.toBeFocused();
  await expect(desk.getByRole("button").first()).toHaveText("Reject");
  await page.screenshot({ path: `screenshots/${info.project.name}-join-requests.png`, fullPage: true });

  // One that is rejected keeps its place until it is dismissed
  await other.getByRole("button", { name: "Reject" }).click();
  await expect(other).toContainText("Rejected. Nothing was paired.");

  await press(allow);
  await expect(desk).toContainText("Now confirm the code on the other computer");
  expect(sent).toEqual([
    ["b2yz/reject", null],
    ["k3xq/approve", { verification_code: "012345" }],
  ]);

  // The person at the source confirms: the node pairs it
  const paired = { ...structuredClone(state.sources.sources[0] ?? {}), id: "k3xq2mfaq7tc4pzr", name: "Desk PC" };
  state.sources = { revision: 999, sources: [...state.sources.sources, source(paired)] };
  requests = [];
  tell();
  await expect(desk).toContainText("Paired.");
  await desk.getByRole("button", { name: "Dismiss" }).click();
  await expect(desk).toHaveCount(0);
  await expect(other).toBeVisible();
  expect(problems).toEqual([]);
});

test("the last answer pairs it, whichever side gives it, also after a reload", async ({ page }) => {
  let requests: Asks[] = [{ ...asks("k3xq", "Desk PC", "012345"), confirmed: true }];
  const { state, problems } = await node(page, "controller", (method, path) => {
    if (path === "/sources/join-requests") return { json: { requests } };
    if (method !== "POST" || !path.endsWith("/approve")) return null;
    if (requests[0]?.confirmed) requests = [];
    for (const each of requests) each.approved = true;
    return { status: 204 };
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  const pair = (id: string, name: string): void => {
    state.sources = { ...state.sources, sources: [...state.sources.sources, source({ id, name })] };
  };
  await page.goto("/#/sources");
  const desk = page.getByRole("group", { name: /k3xq-2mfa-q7tc-4pzr/ });
  // Confirmed there first: the approval ends the request before the source is listed
  await press(desk.getByRole("button", { name: "The codes match, let it in" }));
  await expect(desk).toContainText("Looking for the result");
  pair("k3xq2mfaq7tc4pzr", "Desk PC");
  await expect(desk).toContainText("Paired.");

  // Approved here first, and the page opened anew before the other side confirms
  requests = [asks("b2yz", "Other PC", "777777")];
  const other = page.getByRole("group", { name: /b2yz-2mfa-q7tc-4pzr/ });
  await press(other.getByRole("button", { name: "The codes match, let it in" }));
  await expect(other).toContainText("Now confirm the code on the other computer");
  await page.reload();
  await expect(other).toContainText("Now confirm the code on the other computer");
  requests = [];
  pair("b2yz2mfaq7tc4pzr", "Other PC");
  await expect(other).toContainText("Paired.");
  expect(problems).toEqual([]);
});

test("a request keeps its place when others end, and nothing that moves can approve it", async ({ page }) => {
  let requests = [asks("a2aa", "First", "111111"), asks("b2yz", "Second", "222222")];
  const sent: string[] = [];
  const { state } = await node(page, "controller", (method, path) => {
    if (path === "/sources/join-requests") return { json: { requests } };
    if (method === "POST") sent.push(path);
    return method === "POST" ? { status: 204 } : null;
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");
  // Rows that aren't a whole number of pixels high, as some fonts make them
  await page.addStyleTag({ content: ".steady { padding-bottom: 10.40625px !important; }" });
  const allow = page.getByRole("button", { name: "The codes match, let it in" });
  await expect(allow).toHaveCount(2);
  await expect(allow.last()).toBeEnabled();
  const before = await allow.last().boundingBox();
  // The one above ends, and a source above in the page's list appears
  state.sources = { ...state.sources, revision: 999, sources: [source({ id: "desk", name: "Desk PC" })] };
  requests = requests.slice(1);
  await expect(allow).toHaveCount(1);
  expect(await allow.boundingBox()).toEqual(before);

  // Something else pushes it: the press that lands in the same moment doesn't count
  await expect(allow).toBeEnabled();
  await allow.evaluate((button: HTMLButtonElement) => {
    const above = document.createElement("div");
    above.style.height = "60px";
    document.querySelector("main")?.prepend(above);
    button.click();
  });
  await expect(allow).toBeDisabled();
  expect(sent).toEqual([]);
  // Once it has stayed, it does
  await press(allow);
  await expect.poll(() => sent).toEqual(["/sources/join-requests/b2yz/approve"]);
});

test("a name can't pass for the code", async ({ page }) => {
  const forged = asks("k3xq", "Desk PC\u202E\n\n482 913\u2066 The code is 482 913", "012345");
  forged.node.platform = "482 913";
  await node(page, "controller", (_, path) =>
    path === "/sources/join-requests" ? { json: { requests: [forged] } } : null,
  );
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");
  const row = page.getByRole("group", { name: "Request of computer k3xq-2mfa-q7tc-4pzr" });
  await expect(row).toContainText("It calls itself");
  // The only digits in the row that could be a code are the code's own
  const text = (await row.innerText()).replace("k3xq-2mfa-q7tc-4pzr", "").replace(/10 minutes/, "");
  expect(text.replace(/\D/g, "")).toBe("012345");
  // Below the code and the answers, and smaller
  const code = await row.getByRole("img", { name: "Code 0 1 2 3 4 5" }).boundingBox();
  const allow = await row.getByRole("button", { name: "The codes match, let it in" }).boundingBox();
  const said = await row.getByText(/It calls itself/).boundingBox();
  expect(said?.y).toBeGreaterThanOrEqual((allow?.y ?? Infinity) + (allow?.height ?? 0));
  expect(said?.height).toBeLessThan((code?.height ?? 0) * 1.5);
});

test("an answer the controller didn't take says so until the next one", async ({ page }) => {
  let refuse = true;
  await node(page, "controller", (method, path) => {
    if (path === "/sources/join-requests") return { json: { requests: [asks("k3xq", "Desk PC", "012345")] } };
    if (method !== "POST") return null;
    if (!refuse) return { status: 204 };
    return { status: 500, json: { error: { code: "internal", message: "the disk is full" } } };
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");
  const desk = page.getByRole("group", { name: "Request of computer k3xq-2mfa-q7tc-4pzr" });
  const said = desk.getByRole("alert");
  for (const [name, what] of [
    ["Reject", "Couldn't reject it: the disk is full. The request is still open."],
    ["The codes match, let it in", "Couldn't approve it: the disk is full. The request is still open."],
  ] as const) {
    await desk.getByRole("button", { name, exact: true }).click();
    await expect(said).toHaveText(what);
    // Longer than it takes to read the list again
    await page.waitForTimeout(2500);
    await expect(said).toHaveText(what);
  }
  refuse = false;
  await desk.getByRole("button", { name: "Reject", exact: true }).click();
  await expect(said).toHaveCount(0);
});

/** A source as the document holds it, whatever the fixture has. */
const source = (item: { id: string; name: string }) => ({
  role: "owner",
  public_key: KEY,
  surfaces: [],
  inputs: {
    audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
    media: { enabled: true },
    screens: [],
  },
  ...item,
});

/** What a search finds; each entry with a key of its own. */
const found = (id: string, name: string, addresses: string[], key = "A") => ({
  id,
  fingerprint: id.replace(/(.{4})(?=.)/g, "$1-"),
  public_key: key + KEY.slice(1),
  name,
  addresses,
  more: false,
  last_seen: 0,
});

test("with nobody asking the page rests, and the live channel names who asks", async ({ page }) => {
  await page.clock.install();
  let requests: Asks[] = [];
  let reads = 0;
  const { problems } = await node(page, "controller", (_method, path) => {
    if (path !== "/sources/join-requests") return null;
    reads++;
    return { json: { requests } };
  });
  let tell: (sources: object) => void = () => undefined;
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    tell = (sources) => ws.send(JSON.stringify({ type: "status", data: { sources, zones: {}, providers: {} } }));
    ws.onMessage(() => tell({}));
  });
  await page.goto("/#/sources");
  await expect.poll(() => reads).toBeGreaterThan(0);
  /** Half a minute of the page's time, with real time for its requests to get here. */
  const quiet = async (): Promise<void> => {
    const before = reads;
    for (let i = 0; i < 6; i++) {
      await page.clock.runFor(5000);
      await page.waitForTimeout(100);
    }
    expect(reads).toBe(before);
  };
  // It rests once the node's first status is here, which a slow machine brings later
  await expect(quiet).toPass({ timeout: 15_000 });
  await quiet();

  requests = [asks("k3xq", "Desk PC", "012345")];
  tell({ k3xq2mfaq7tc4pzr: { state: "pending" } });
  await expect(page.getByRole("group", { name: "Request of computer k3xq-2mfa-q7tc-4pzr" })).toBeVisible();
  expect(problems).toEqual([]);
});

/** A source whose controller answers with `012345`. */
async function asking(page: Page) {
  let asked: Record<string, unknown> | null = null;
  let late = false;
  let codes = true;
  const sent: [string, string, unknown][] = [];
  const own = (): void => {
    asked = { ...asked, state: "connected", verification_code: undefined, expires: undefined };
  };
  const { problems } = await node(page, "source", (method, path, body) => {
    if (!path.startsWith("/system/join-request")) return null;
    if (method !== "GET") sent.push([method, path.slice("/system/join-request".length), body]);
    if (method === "POST" && path === "/system/join-request") {
      asked = {
        controller: { id: "awbfmb6x7xznqlxu", name: "Living room" },
        state: "pending",
        ...(codes ? { verification_code: "012345", expires: soon() } : {}),
      };
    } else if (method === "POST" && asked) {
      asked = { ...asked, state: "confirmed" };
      return { status: 204 };
    } else if (method === "DELETE" && late) {
      own();
      return { status: 409, json: { error: { code: "already_paired", message: "too late to cancel" } } };
    } else if (method === "DELETE") {
      asked = null;
      return { status: 204 };
    }
    return asked ? { json: asked } : { status: 404, json: { error: { code: "not_found", message: "none" } } };
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");
  return {
    sent,
    problems,
    set: (change: Record<string, unknown>) => (asked = { ...asked, ...change }),
    /** No address has answered yet, so there is no code. */
    silent: () => (codes = false),
    /** The controller is this source's owner now. */
    own,
    /** It is by the time the next cancel arrives; until then the page can't have read it. */
    ownFirst: () => (late = true),
    async ask() {
      await page.getByRole("textbox", { name: "Controller's address" }).fill("folo.local:8777");
      await page.getByRole("textbox", { name: "Controller's public key" }).fill(KEY);
      await button(page, "Ask to join").click();
      await expect(page.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
    },
  };
}

test("a person at the source confirms the code, once", async ({ page }, info) => {
  const server = await asking(page);
  await expect(page.getByRole("link", { name: /step by step/ })).toHaveCount(0);
  // Opening the page asks nobody
  await expect(page.getByRole("textbox", { name: "Controller's address" })).toBeVisible();
  expect(server.sent).toEqual([]);
  await server.ask();
  await expect(button(page, "The codes match")).not.toBeFocused();
  await page.screenshot({ path: `screenshots/${info.project.name}-ask-to-join.png`, fullPage: true });
  // A reload shows the same request, and asks no second time
  await page.reload();
  await press(button(page, "The codes match"));
  await expect(page.getByText(/confirmed here\. Now approve it on the controller/)).toBeVisible();
  server.set({ state: "connected", verification_code: undefined, expires: undefined });
  await expect(page.getByText(/^Paired\./)).toBeVisible();
  expect(server.sent).toEqual([
    ["POST", "", { address: "folo.local:8777", public_key: KEY }],
    ["POST", "/confirm", { verification_code: "012345" }],
  ]);
  expect(server.problems).toEqual([]);
});

test("different codes end the request, and a code on screen is never swapped", async ({ page }) => {
  const server = await asking(page);
  await server.ask();
  await button(page, "The codes differ").click();
  await expect(page.getByText(/Someone may be between the two computers/)).toBeVisible();
  expect(server.sent.at(-1)).toEqual(["DELETE", "", null]);

  await server.ask();
  // Another window cancels it and asks again: first without a code, then with another
  server.set({ state: "connecting", verification_code: undefined, expires: undefined });
  await expect(page.getByText(/The request ended: another one was made/)).toBeVisible();
  server.set({ state: "pending", verification_code: "999999", expires: soon() });
  await page.waitForTimeout(1500);
  await expect(button(page, "The codes match")).toHaveCount(0);
  await expect(page.getByRole("img", { name: /^Code/ })).toHaveCount(0);
  // Only a press brings the other one up
  await button(page, "Ask again").click();
  await expect(page.getByRole("img", { name: "Code 9 9 9 9 9 9" })).toBeVisible();
});

test("a person at the source picks a found controller by its fingerprint", async ({ page }, info) => {
  const server = await asking(page);
  let searches = 0;
  const real = "awbf-mb6x-7xzn-qlxu";
  await page.route("**/api/v1/system/controllers/discover", (route) => {
    searches += 1;
    const controllers = [
      // A copied name, and the real fingerprint as a name
      found("aaaabbbbccccdddd", "<b>Living room</b>", ["10.0.0.66:8777"], "B"),
      found("eeeeffffgggghhhh", real, ["10.0.0.67:8777"], "C"),
      found("awbfmb6x7xznqlxu", "<b>Living room</b>", ["folo.local:8777", "10.0.0.5:8777"]),
    ];
    return route.fulfill({ json: { controllers, more: true } });
  });
  await expect(button(page, "Look for controllers")).toBeVisible();
  // Never by itself
  expect(searches).toBe(0);
  await button(page, "Look for controllers").click();
  // Markup is only text
  await expect(page.getByText("<b>Living room</b>")).toHaveCount(2);
  await expect(page.getByText(/Anyone on the network can\s+use any name/)).toBeVisible();
  await expect(page.getByText(/one may be missing/)).toBeVisible();
  // The fingerprint stands first in each entry, and only its own key can give it one
  await expect(page.getByText(real)).toHaveCount(1);
  await expect(page.getByRole("group", { name: "Computer eeee-ffff-gggg-hhhh" })).toContainText(
    "It gives no usable name",
  );
  const entry = page.getByRole("group", { name: `Computer ${real}` });
  await expect(entry).toHaveText(/^\s*Computer awbf-mb6x-7xzn-qlxu\s*It calls itself/);
  await page.screenshot({ path: `screenshots/${info.project.name}-found-controllers.png`, fullPage: true });
  await button(page, `Ask ${real} to join`).click();
  // Picking pairs nothing: the code is still to be compared
  await expect(page.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
  expect(searches).toBe(1);
  expect(server.sent).toEqual([
    [
      "POST",
      "",
      { address: "folo.local:8777", addresses: ["10.0.0.5:8777"], public_key: KEY, name: "<b>Living room</b>" },
    ],
  ]);
  expect(server.problems).toEqual([]);
});

test("a search that fails, and an entry that can't be reached, say why", async ({ page }) => {
  const server = await asking(page);
  let answer: (() => void) | undefined;
  let fails = true;
  await page.route("**/api/v1/system/controllers/discover", async (route) => {
    await new Promise<void>((resolve) => (answer = resolve));
    if (fails) {
      return route.fulfill({ status: 409, json: { error: { code: "discovery_off", message: "off" } } });
    }
    const crowded = { ...found("awbfmb6x7xznqlxu", "", ["10.0.0.5:8777"]), more: true };
    return route.fulfill({
      json: { controllers: [crowded, found("aaaabbbbccccdddd", "TV", ["10.0.0.6:1"], "B")], more: false },
    });
  });
  const say = async (): Promise<void> => {
    await expect(button(page, "Looking…")).toBeDisabled();
    await expect.poll(() => !!answer).toBe(true);
    answer?.();
    answer = undefined;
  };
  await button(page, "Look for controllers").click();
  await say();
  await expect(page.getByRole("alert")).toContainText("turned off on this computer");
  fails = false;
  await button(page, "Look for controllers").click();
  await say();
  const rows = page.getByRole("group", { name: /^Computer/ });
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("Too many addresses were claimed for it");
  await expect(rows.last()).not.toContainText("Too many addresses");
  // While it looks again no old row is left to press
  await button(page, "Look again").click();
  await expect(rows).toHaveCount(0);
  await say();
  server.silent();
  await button(page, "Ask awbf-mb6x-7xzn-qlxu to join").click();
  await expect.poll(() => server.sent.length).toBe(1);
  server.set({ state: "failed", verification_code: undefined, expires: undefined, message: "it answers nowhere" });
  await expect(page.getByText(/The request ended: it answers nowhere/)).toBeVisible();
  await expect(page.getByText(/the right one may be missing/)).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("only an address that a person typed is sent without the found ones", async ({ page }) => {
  const server = await asking(page);
  await page.route("**/api/v1/system/controllers/discover", (route) =>
    route.fulfill({ json: { controllers: [found("awbfmb6x7xznqlxu", "TV", ["10.0.0.5:8777"])], more: false } }),
  );
  await button(page, "Look for controllers").click();
  await expect(page.getByText(/one may be missing/)).toHaveCount(0);
  await button(page, "Ask awbf-mb6x-7xzn-qlxu to join").click();
  await expect(page.getByRole("img", { name: "Code 0 1 2 3 4 5" })).toBeVisible();
  // Its only address: the empty list still tells the node that nobody typed it, so it stays inside the LAN
  expect(server.sent).toEqual([["POST", "", { address: "10.0.0.5:8777", addresses: [], public_key: KEY, name: "TV" }]]);
  await button(page, "Cancel the request").click();
  await server.ask();
  expect(server.sent.at(-1)).toEqual(["POST", "", { address: "folo.local:8777", public_key: KEY }]);
  expect(server.problems).toEqual([]);
});

test("a cancel that comes too late says so, and how to release the controller", async ({ page }) => {
  const server = await asking(page);
  await server.ask();
  // Confirmed in another window and approved, just before the press here
  server.ownFirst();
  await button(page, "The codes differ").click();
  const said = page.getByRole("alert");
  await expect(said).toContainText("Too late to cancel: that controller owns this computer now.");
  await expect(said).toContainText("someone may be between the two computers");
  await expect(page.getByText("folo pair reset")).toBeVisible();
  await expect(page.getByText(/^Paired\./)).toHaveCount(0);
  await expect(page.getByText(/Couldn't cancel|nothing was paired/)).toHaveCount(0);
});

test("asking again shows what another window's request came to", async ({ page }) => {
  const server = await asking(page);
  await server.ask();
  server.set({ state: "connecting", verification_code: undefined, expires: undefined });
  await expect(page.getByText(/another one was made/)).toBeVisible();
  server.own();
  await button(page, "Ask again").click();
  await expect(page.getByText(/^Paired\./)).toBeVisible();
  await expect(page.getByText("folo pair reset")).toBeVisible();
  expect(server.sent.filter(([method]) => method === "DELETE")).toEqual([]);
});

test("a controller shows what a source needs to ask it", async ({ page }, info) => {
  const { problems } = await node(page, "controller", (_method, path) => {
    if (path === "/sources/join-requests") return { json: { requests: [] } };
    if (path !== "/system/identity") return null;
    const identity = {
      id: "awbfmb6x7xznqlxu",
      fingerprint: "awbf-mb6x-7xzn-qlxu",
      public_key: KEY,
      name: "Living room",
      addresses: ["folo.local:8777"],
    };
    return { json: identity };
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  await page.goto("/#/sources");
  await expect(page.getByText("awbf-mb6x-7xzn-qlxu")).toBeVisible();
  await expect(page.getByText(KEY)).toBeVisible();
  await expect(page.getByText("folo.local:8777")).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-identity.png`, fullPage: true });
  expect(problems).toEqual([]);
});
