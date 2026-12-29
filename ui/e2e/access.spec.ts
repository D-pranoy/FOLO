import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

const state = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as object;

// Made up, in the right form
const secret = (letter: string): string => `folo_c_${letter.repeat(42)}A`;
const ADMIN = secret("a");
const CONTROL = secret("c");
const WRONG = secret("w");

/** A node on another computer: it wants a key, and holds one session. */
async function node(page: Page) {
  const told = { logins: 0, session: "" as "" | "admin" | "control", wait: 0, states: 0, problems: [] as string[] };
  page.on("pageerror", (error) => told.problems.push(error.message));
  const refuse = (code: string) => ({ error: { code, message: code } });
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    if (path === "/auth/login") {
      told.logins++;
      if (told.wait) {
        const headers = { "Retry-After": String(told.wait) };
        return route.fulfill({ status: 429, headers, json: refuse("too_many_attempts") });
      }
      const { key } = request.postDataJSON() as { key: string };
      if (key !== ADMIN && key !== CONTROL) return route.fulfill({ status: 401, json: refuse("unauthorized") });
      told.session = key === ADMIN ? "admin" : "control";
      return route.fulfill({ status: 204 });
    }
    if (path === "/state") told.states++;
    if (!told.session) return route.fulfill({ status: 401, json: refuse("unauthorized") });
    if (path === "/auth/logout") {
      told.session = "";
      return route.fulfill({ status: 204 });
    }
    if (path === "/state") return route.fulfill({ json: state });
    if (path === "/library/items") return route.fulfill({ json: [] });
    const admin = ["/auth/requests", "/clients", "/system/logs"].includes(path);
    if (admin && told.session !== "admin") {
      return route.fulfill({ status: 403, json: refuse("insufficient_scope") });
    }
    if (admin) return route.fulfill({ json: path === "/system/logs" ? { lines: [] } : [] });
    if (path === "/system/status") return route.fulfill({ status: 403, json: refuse("loopback_only") });
    return route.fulfill({ status: 404, json: refuse("not_found") });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return told;
}

interface Client {
  id: string;
  name: string;
  scope: string;
  created: number;
  last_used: number;
}

/** A node on this computer with one client, one waiting request, and remote access off. */
async function admin(page: Page) {
  const now = Math.floor(Date.now() / 1000);
  const own = structuredClone(state) as { system: Record<string, unknown> & { remote_access: object } };
  const client = (id: string, name: string, scope: string): Client => ({ id, name, scope, created: now, last_used: 0 });
  const told = {
    clients: [client("tab", "Kitchen tablet", "control")],
    requests: [
      { id: "constructor", name: "Home Assistant", address: "192.168.1.9", expires: now + 170, instance: "1-a" },
      { id: "Zz19-other", name: "Stranger", address: "192.168.1.66", expires: now + 100, instance: "2-b" },
    ],
    decided: [] as unknown[],
    saved: [] as unknown[],
    fixed: false,
    /** Somebody else's change, made after the page read the state. */
    elsewhere: null as null | { enabled: boolean; allowed_hosts: string[] },
    problems: [] as string[],
  };
  let revision = 1;
  own.system = { ...own.system, revision };
  page.on("pageerror", (error) => told.problems.push(error.message));
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const method = request.method();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    const body = request.postData() && path !== "/system/restore" ? (request.postDataJSON() as object) : {};
    if (path === "/state") return route.fulfill({ json: own });
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (path === "/system/status") return route.fulfill({ status: 403, json: { error: { code: "loopback_only" } } });
    if (path === "/clients" && method === "POST") {
      const { name, scope } = body as Client;
      const made = client("new", name, scope);
      told.clients.push(made);
      const code = `folo://connect?v=1&n=Den&a=den.local:8777,DEN.local:8777,192.168.1.5:8777&k=${CONTROL}&f=awbfmb6x7xznqlxu`;
      return route.fulfill({ status: 201, json: { client: made, key: CONTROL, connect_code: code } });
    }
    if (path === "/clients") return route.fulfill({ json: told.clients });
    if (path.startsWith("/clients/") && method === "DELETE") {
      told.clients = told.clients.filter((c) => !path.endsWith(`/${c.id}`));
      return route.fulfill({ status: 204 });
    }
    if (path === "/auth/requests") return route.fulfill({ json: told.requests });
    const [, id, verb] = /^\/auth\/requests\/([^/]+)\/(approve|reject)$/.exec(path) ?? [];
    if (id) {
      const { instance } = body as { instance?: string };
      if (!told.requests.some((r) => r.id === id && r.instance === instance)) {
        return route.fulfill({ status: 409, json: { error: { code: "request_replaced", message: "another" } } });
      }
      told.decided.push({ id, verb, ...body });
      told.requests = told.requests.filter((r) => r.id !== id);
      return route.fulfill({ status: 204 });
    }
    if (path === "/system" && told.elsewhere) {
      own.system = { ...own.system, remote_access: told.elsewhere, revision: ++revision };
      told.elsewhere = null;
    }
    if (path === "/system" && method === "GET") return route.fulfill({ json: own.system });
    if (path === "/system" && method === "PUT") {
      if (request.headers()["if-match"] !== String(revision)) {
        const error = { code: "revision_mismatch", message: "changed", details: { revision } };
        return route.fulfill({ status: 412, json: { error } });
      }
      if (told.fixed) {
        const details = { setting: "remote_access.enabled", by: "FOLO_REMOTE_ACCESS" };
        return route.fulfill({ status: 409, json: { error: { code: "overridden", message: "fixed", details } } });
      }
      told.saved.push(body);
      own.system = { ...own.system, ...body, restart_required: ["remote_access.enabled"], revision: ++revision };
      return route.fulfill({ json: own.system });
    }
    if (path === "/updates") return route.fulfill({ json: { nodes: [] } });
    if (path === "/updates/policy") {
      const window = { enabled: false, start: "03:00", end: "05:00", time_zone: "" };
      return route.fulfill({ json: { channel: "stable", mode: "approve", window } });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not found" } } });
  });
  await page.routeWebSocket("**/api/v1/live", () => undefined);
  return told;
}

const field = (page: Page) => page.getByLabel("Key or connect code");
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("signs in with a key, after a wrong one and a wait", async ({ page }, info) => {
  const server = await node(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeHidden();

  // Nothing that isn't a key is sent
  await field(page).fill("hunter2");
  await expect(button(page, "Sign in")).toBeDisabled();
  await field(page).fill(WRONG);
  await button(page, "Sign in").click();
  await expect(page.getByRole("alert")).toContainText("doesn't know this key");
  server.wait = 2;
  await button(page, "Sign in").click();
  await expect(page.getByRole("alert")).toContainText("Too many wrong keys");
  await expect(page.getByRole("button", { name: /^Wait \d s$/ })).toBeDisabled();
  await page.screenshot({ path: `screenshots/${info.project.name}-sign-in.png` });
  server.wait = 0;
  await expect(button(page, "Sign in")).toBeEnabled();
  await field(page).fill(ADMIN);
  await button(page, "Sign in").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
  expect(server.logins).toBe(3);

  // The key is nowhere a script could find it later
  const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }, location.href]));
  expect(kept).not.toContain("folo_c_");
  expect(server.problems).toEqual([]);
});

test("a code for another controller isn't sent without asking", async ({ page }) => {
  const server = await node(page);
  await page.goto("/");
  await field(page).fill(`folo://connect?v=1&n=Den&a=den.local:8777,8.8.8.8:80&k=${ADMIN}&f=awbfmb6x7xznqlxu`);
  await expect(page.getByText("This code is for Den at other addresses")).toBeVisible();
  await expect(page.getByRole("link", { name: "http://den.local:8777" })).toBeVisible();
  await expect(page.getByRole("link", { name: /8\.8\.8\.8/ })).toHaveCount(0);
  expect(server.logins).toBe(0);
  await button(page, "Sign in here anyway").click();
  await expect(page.getByRole("navigation", { name: "Sections" })).toBeVisible();
});

test("a session that ends brings the form back, and a control key is told its limits", async ({ page }) => {
  const server = await node(page);
  // Nothing to set up for this browser
  await page.addInitScript(() => {
    localStorage.setItem(
      "folo.wizards",
      JSON.stringify({ controller: { done: ["warning"], closed: true }, client: { done: ["warning"], closed: true } }),
    );
  });
  await page.goto("/#/devices");
  await field(page).fill(CONTROL);
  await button(page, "Sign in").click();
  await expect(page.getByRole("note")).toContainText("everyday access");
  await button(page, "Use another key").click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  expect(server.session).toBe("");
  const asked = server.states;
  await field(page).fill(ADMIN);
  await button(page, "Sign in").click();
  await expect(page.getByRole("heading", { name: "Devices", exact: true })).toBeVisible();
  await expect(page.getByRole("note")).toHaveCount(0);
  expect(server.states).toBeGreaterThan(asked);
});

test("adds a device, shows its code once, and removes one", async ({ page }, info) => {
  const server = await admin(page);
  await page.goto("/#/system");
  await expect(page.getByText("Kitchen tablet")).toBeVisible();
  await expect(page.getByText("remote access is off. Turn it on first.")).toBeVisible();
  await expect(button(page, "Add a device")).toBeDisabled();
  await page.getByLabel("Name of the device").fill("Phone");
  await button(page, "Add a device").click();
  const link = page.getByLabel("Connect code, as a link");
  await expect(link).toHaveValue(/^folo:\/\/connect\?/);
  await expect(page.getByText("http://192.168.1.5:8777")).toBeVisible();
  // Two spellings of one address are one page, and folding the card keeps the code
  await expect(page.getByText("http://den.local:8777")).toHaveCount(1);
  await button(page, "Devices with access").click();
  await expect(link).toBeVisible();
  await button(page, "Devices with access").click();
  expect(server.clients.at(-1)).toMatchObject({ name: "Phone", scope: "control" });
  await page.screenshot({ path: `screenshots/${info.project.name}-clients.png`, fullPage: true });
  await button(page, "Done, hide the code").click();
  await expect(link).toHaveCount(0);
  expect(await page.content()).not.toContain("folo_c_");

  await button(page, "Remove Kitchen tablet").click();
  expect(server.clients).toHaveLength(2);
  await button(page, "Remove access? Kitchen tablet").click();
  await expect(page.getByText("Kitchen tablet has no access any more")).toBeVisible();
  expect(server.clients.map((c) => c.name)).toEqual(["Phone"]);
  expect(server.problems).toEqual([]);
});

test("approves and rejects devices that ask", async ({ page }) => {
  const server = await admin(page);
  await page.goto("/#/system");
  const first = page.getByRole("group", { name: "Request constructor" });
  await expect(first).toContainText("Home Assistant");
  await expect(first.getByRole("button", { name: "Everyday use" })).toHaveAttribute("aria-pressed", "true");
  await button(page, "Approve constructor").dblclick();
  expect(server.decided).toEqual([]);
  await page.waitForTimeout(700);
  await button(page, "Same id there? constructor").click();
  await expect(first).toHaveCount(0);
  await button(page, "Reject Zz19-other").click();
  await expect(page.getByText("No device is asking.")).toBeVisible();
  expect(server.decided).toEqual([
    { id: "constructor", verb: "approve", scope: "control", instance: "1-a" },
    { id: "Zz19-other", verb: "reject", instance: "2-b" },
  ]);
});

test("remote access waits for a restart, and says what fixes it", async ({ page }) => {
  const server = await admin(page);
  await page.goto("/#/system");
  await expect(button(page, "Apply")).toBeDisabled();
  await page.getByText("Other devices on this network may use FOLO").click();
  const names = page.getByLabel("Other names for this computer");
  await names.fill("http://lights");
  await expect(page.getByText("Not a name or an address: http://lights")).toBeVisible();
  await expect(button(page, "Apply")).toBeDisabled();
  await names.fill("lights.example");
  await button(page, "Apply").click();
  await expect(page.getByText("Remote access is turned on once FOLO restarts.")).toBeVisible();
  expect(server.saved).toEqual([
    expect.objectContaining({ remote_access: { enabled: true, allowed_hosts: ["lights.example"] } }),
  ]);
  server.fixed = true;
  // The node says that this browser is on another machine, so switching off asks first
  await page.getByText("Other devices on this network may use FOLO").click();
  await expect(page.getByText("This can shut out the browser you are using now.")).toBeVisible();
  await button(page, "Apply").click();
  expect(server.saved).toHaveLength(1);
  await button(page, "Apply anyway?").click();
  await expect(page.getByRole("alert")).toContainText("FOLO_REMOTE_ACCESS fixes remote access");
});

test("a control key sees why the admin cards are empty", async ({ page }) => {
  await node(page);
  await page.addInitScript(() => {
    localStorage.setItem(
      "folo.wizards",
      JSON.stringify({ controller: { done: ["warning"], closed: true }, client: { done: ["warning"], closed: true } }),
    );
  });
  await page.goto("/#/system");
  await field(page).fill(CONTROL);
  await button(page, "Sign in").click();
  await expect(page.getByText("Seeing and adding devices needs admin access")).toBeVisible();
  await expect(page.getByText("Changing remote access needs admin access")).toBeVisible();
  // The page has a loopback name, but the node says that the browser is elsewhere
  await expect(button(page, "Sign out")).toBeVisible();
  await expect(button(page, "Download backup")).toHaveCount(0);
  await expect(page.getByText("Updating FOLO needs admin access")).toBeVisible();

  // On the Sources page too, and nothing is asked that would be refused
  const refused: string[] = [];
  page.on("response", (answer) => {
    if (/\/(join-requests|identity|invites|tokens)$/.test(answer.url())) refused.push(answer.url());
  });
  await page.goto("/#/sources");
  await expect(page.getByText("Letting a computer join needs admin access")).toBeVisible();
  await expect(page.getByText("Adding a source needs admin access")).toBeVisible();
  await expect(page.getByText("Seeing this controller's key needs admin access")).toBeVisible();
  await expect(page.getByText("Letting a program send light needs admin access")).toBeVisible();
  expect(refused).toEqual([]);
});

test("other controllers are kept without their key, and tried address by address", async ({ page }, info) => {
  const server = await admin(page);
  // Neither address answers: the browser shows its own error page
  await page.route("http://den.local:8777/**", (route) => route.abort());
  await page.route("http://192.168.1.5:8777/**", (route) => route.fulfill({ body: "the other page" }));
  await page.goto("/");
  await page.getByRole("button", { name: /^demo/ }).click();
  const paste = page.getByLabel("Connect code");
  const code = (addresses: string): string => `folo://connect?v=1&n=Den&a=${addresses}&k=${ADMIN}&f=awbfmb6x7xznqlxu`;
  await paste.fill(code("8.8.8.8:80"));
  await button(page, "Add").click();
  await expect(page.getByRole("alert")).toContainText("None of the code's addresses is on a local network");
  // Refused or not, the code and its key don't stay on the screen
  await expect(paste).toHaveValue("");
  await paste.fill(code("den.local:8777,192.168.1.5:8777"));
  await button(page, "Add").click();
  await expect(page.getByText("Added Den.")).toBeVisible();
  await expect(paste).toHaveValue("");
  const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
  expect(kept).toContain("den.local:8777");
  expect(kept).not.toContain("folo_c_");
  await page.screenshot({ path: `screenshots/${info.project.name}-hosts.png`, fullPage: true });

  const open = page.getByRole("link", { name: "Open Den at den.local:8777" });
  await expect(open).toHaveAttribute("href", "http://den.local:8777/");
  await open.click();
  await page.waitForTimeout(500);
  await page.goto("/");
  await expect(page.getByText("Did Den not open at den.local:8777?")).toBeVisible();
  await page.getByRole("link", { name: "Try 192.168.1.5:8777" }).click();
  await expect(page.getByText("the other page")).toBeVisible();
  await page.goto("/");
  await button(page, "Dismiss").click();
  await page.getByRole("button", { name: /^demo/ }).click();
  await expect(page.getByRole("link", { name: "Open Den at 192.168.1.5:8777" })).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("another admin's change is shown before anything is saved over it", async ({ page }) => {
  const server = await admin(page);
  await page.goto("/#/system");
  await page.getByLabel("Other names for this computer").fill("lights.example");
  server.elsewhere = { enabled: true, allowed_hosts: ["tv.example"] };
  await button(page, "Apply").click();
  await expect(page.getByRole("alert")).toContainText("Remote access was turned on.");
  await expect(page.getByRole("alert")).toContainText("Added: tv.example.");
  expect(server.saved).toEqual([]);
  await expect(page.getByLabel("Other names for this computer")).toHaveValue("tv.example\nlights.example");
  await button(page, "Apply").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(server.saved).toEqual([
    expect.objectContaining({ remote_access: { enabled: true, allowed_hosts: ["tv.example", "lights.example"] } }),
  ]);
});

test("a code can't move a known controller without a yes", async ({ page }) => {
  await admin(page);
  await page.goto("/");
  await page.getByRole("button", { name: /^demo/ }).click();
  const paste = page.getByLabel("Connect code");
  const code = (addresses: string): string => `folo://connect?v=1&n=Den&a=${addresses}&k=${ADMIN}&f=awbfmb6x7xznqlxu`;
  await paste.fill(code("den.local:8777"));
  await button(page, "Add").click();
  await expect(page.getByText("Added Den.")).toBeVisible();
  await paste.fill(code("evil.example:80"));
  await button(page, "Add").click();
  const question = page.getByRole("alert");
  await expect(question).toContainText("den.local:8777");
  await expect(question).toContainText("evil.example:80");
  await expect(paste).toHaveValue("");
  const open = page.getByRole("link", { name: "Open Den at den.local:8777" });
  await button(page, "Keep the old ones").click();
  await expect(open).toBeVisible();
  await paste.fill(code("evil.example:80"));
  await button(page, "Add").click();
  await button(page, "Replace the addresses").click();
  await expect(page.getByRole("link", { name: "Open Den at evil.example:80" })).toBeVisible();
});

test("signing out in one tab empties the other", async ({ context }) => {
  const [one, two] = [await context.newPage(), await context.newPage()];
  await one.addInitScript(() =>
    localStorage.setItem("folo.wizards", JSON.stringify({ client: { done: ["warning"], closed: true } })),
  );
  for (const page of [one, two]) {
    await node(page);
    await page.goto("/#/devices");
    await field(page).fill(CONTROL);
    await button(page, "Sign in").click();
  }
  await button(one, "Use another key").click();
  for (const page of [one, two]) await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
});

test("the sign-in form links to no page on the reader's own computer", async ({ page, baseURL }) => {
  await node(page);
  // The same build, by a name on the LAN
  await page.route("http://tv.local:8777/**", async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname.startsWith("/api/")) return route.fallback();
    return route.fulfill({ response: await page.request.get(`${baseURL}${pathname}`) });
  });
  await page.goto("http://tv.local:8777/");
  const addresses = "den.local:8777,DEN.local:8777,127.0.0.1:8777,folo.localhost:8777";
  await field(page).fill(`folo://connect?v=1&n=Den&a=${addresses}&k=${ADMIN}&f=awbfmb6x7xznqlxu`);
  await expect(page.getByText("This code is for Den at other addresses")).toBeVisible();
  await expect(page.getByRole("list").getByRole("link")).toHaveText(["http://den.local:8777"]);
});

// These click without moving the focus, as on a phone: a blur would take the first click back by itself.
// So does time, after 3 s, which is why they don't wait that long
const SOON = { timeout: 1000 };

test("another pick asks for the first click on Approve again", async ({ page }) => {
  const server = await admin(page);
  await page.goto("/#/system");
  const group = page.getByRole("group", { name: "Request constructor" });
  const approve = group.getByRole("button", { name: /constructor$/ }).first();
  await approve.dispatchEvent("click");
  await expect(approve).toHaveAccessibleName("Same id there? constructor");
  await group.getByRole("button", { name: "Admin" }).dispatchEvent("click");
  await expect(approve).toHaveAccessibleName("Approve constructor", SOON);
  expect(server.decided).toEqual([]);
});

test("another request with the same id gets neither the click nor the pick", async ({ page }) => {
  const server = await admin(page);
  const first = server.requests[0];
  if (!first) throw new Error("no request");
  await page.goto("/#/system");
  const group = page.getByRole("group", { name: "Request constructor" });
  const approve = group.getByRole("button", { name: /constructor$/ }).first();
  await group.getByRole("button", { name: "Admin" }).dispatchEvent("click");
  await approve.dispatchEvent("click");
  await expect(approve).toHaveAccessibleName("Same id there? constructor");
  server.requests = [{ ...first, address: "192.168.1.66", expires: first.expires + 5, instance: "3-c" }];
  // The list is read again when the page comes back into view
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(group).toContainText("192.168.1.66", SOON);
  await expect(approve).toHaveAccessibleName("Approve constructor", SOON);
  await expect(group.getByRole("button", { name: "Everyday use" })).toHaveAttribute("aria-pressed", "true");

  // Replaced again before the page has read the list: the node refuses, and says so
  server.requests = [{ ...first, address: "192.168.1.77", instance: "4-d" }];
  await approve.dispatchEvent("click");
  await page.waitForTimeout(700);
  await approve.dispatchEvent("click");
  await expect(page.getByRole("alert")).toContainText("Another request has taken this one's place");
  await expect(group).toContainText("192.168.1.77");
  expect(server.decided).toEqual([]);
});

test("removing the last admin says so", async ({ page }) => {
  const server = await admin(page);
  server.clients = server.clients.map((client) => ({ ...client, scope: "admin" }));
  await page.goto("/#/system");
  await button(page, "Remove Kitchen tablet").click();
  await expect(button(page, "Remove the last admin? Kitchen tablet")).toBeVisible();
});

test.describe("a browser without a finished setup", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("gets the setup of its scope, also when that is known late", async ({ page }) => {
    await node(page);
    let asked = 0;
    let open = (): void => undefined;
    const known = new Promise<void>((resolve) => (open = resolve));
    await page.route("**/api/v1/auth/requests", async (route) => {
      if (++asked === 1) return route.fulfill({ status: 500, json: { error: { code: "internal", message: "busy" } } });
      await known;
      return route.fallback();
    });
    await page.goto("/");
    await field(page).fill(CONTROL);
    await button(page, "Sign in").click();
    await expect(page.getByText("Step 1 of 9")).toBeVisible();
    open();
    // Asked for again after a few seconds
    await expect(page.getByText("Step 1 of 4")).toBeVisible({ timeout: 15_000 });
  });
});

test("a refused edit is named, and asked for only once", async ({ page }) => {
  const server = await node(page);
  let puts = 0;
  const zones = structuredClone(state) as { zones: { revision: number; zones: { id: string; name: string }[] } };
  for (const zone of zones.zones.zones) Object.assign(zone, { flash_limiter: { enabled: false } });
  await page.route("**/api/v1/state", (route) => (server.session ? route.fulfill({ json: zones }) : route.fallback()));
  await page.route("**/api/v1/zones", (route) => route.fulfill({ json: zones.zones }));
  let tell = (): void => undefined;
  await page.routeWebSocket("**/api/v1/live", (socket) => {
    tell = () => {
      const data = { document: "zones", revision: ++zones.zones.revision };
      socket.send(JSON.stringify({ type: "config_changed", data }));
    };
  });
  await page.route("**/api/v1/zones/*", (route) => {
    puts++;
    return route.fulfill({ status: 403, json: { error: { code: "insufficient_scope", message: "no" } } });
  });
  await page.addInitScript(() => {
    const closed = { done: ["warning"], closed: true };
    localStorage.setItem("folo.wizards", JSON.stringify({ controller: closed, client: closed }));
  });
  await page.goto("/");
  await field(page).fill(ADMIN);
  await button(page, "Sign in").click();
  // An admin turns the limiter on for every zone, but the key has lost its scope since
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("switch", { name: "Limit flashes in all zones" }).click({ force: true });
  await expect(page.getByRole("alert")).toContainText("weren't saved and were taken back");
  await expect(page.getByRole("alert")).toContainText("flash limiter");
  // A change elsewhere makes the page look at the zones again
  const asked = page.waitForResponse("**/api/v1/state");
  tell();
  await asked;
  await page.waitForTimeout(500);
  expect(puts).toBe(zones.zones.zones.length);
  await button(page, "Dismiss").click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});
