import { readFileSync } from "node:fs";

import { expect, type Page, test } from "@playwright/test";

interface Surface {
  id: string;
  kind: string;
  role: string;
  sources: string[];
}
interface Zone {
  id: string;
  name: string;
  active: boolean;
  targets: { id: string }[];
  surfaces: Surface[];
}
interface Layer {
  effect: { id: string };
}
interface State {
  zones: { revision: number; zones: Zone[] };
  show: {
    revision: number;
    active: Record<string, string>;
    scenes: { id: string; name: string; layers_by_role: Record<string, Layer[]> }[];
  };
  sources: { revision: number; sources: Source[] };
}
interface Source {
  id: string;
  surfaces: string[];
  inputs: { screens: { id: string; enabled: boolean; black_bars: { preset: string } }[] };
}

const fixture = JSON.parse(readFileSync(new URL("./fixtures/state.json", import.meta.url), "utf8")) as State;

const SETTING = "ms-settings:privacy-graphicscaptureprogrammatic";
const NO_BARS = { top: 0, bottom: 0, left: 0, right: 0 };

/** A node with a music zone and a TV zone that is off; `report` is what its capture agent says. */
async function node(page: Page, paired: string[] = []) {
  const state = structuredClone(fixture);
  const [music] = state.zones.zones;
  if (!music) throw new Error("the fixture has no zone");
  music.targets = [{ id: "lamp" }];
  state.zones.zones.push({
    ...structuredClone(music),
    id: "tv",
    name: "TV",
    active: false,
    ...{
      type: "screen",
      targets: [{ id: "lamp" }],
      mappings: [{ id: "m1", surface: "panel", target: "lamp", method: "plane" }],
    },
    surfaces: [
      {
        ...(music.surfaces[0] as Surface),
        id: "panel",
        kind: "canvas",
        role: "canvas.screen",
        sources: ["local"],
        ...{ resolution: { width: 64, height: 36 } },
      },
    ],
  });
  const local = {
    id: "local",
    name: "Source",
    role: "owner",
    public_key: "",
    surfaces: ["s1"],
    inputs: {
      audio: { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false },
      media: { enabled: true },
      screens: [],
    },
  };
  state.sources.sources = paired.map((id) => ({ ...structuredClone(local), id, name: id }));

  let agent: Record<string, unknown> = { state: "waiting_consent" };
  const sockets = new Set<() => void>();
  let tell: (document: string, revision: number) => void = () => undefined;
  const topics = new Set<string>();
  const activations: unknown[] = [];
  /** A path whose writes fail; one whose writes wait for `release`. */
  const trouble = { fail: "", hold: "", unread: "", mute: false };
  let release: () => void = () => undefined;
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));

  const zone = (id: string): Zone => state.zones.zones.find((z) => z.id === id) as Zone;
  const tv = (): Zone => zone("tv");
  const scene = () => state.show.scenes.find((s) => s.id === state.show.active.tv);
  const source = (): Source | undefined => state.sources.sources.find((s) => s.id === "local");
  /** The node's rule for when capture is wanted (ADR-0037 D3). */
  const wanted = (): string | undefined => {
    const shown =
      tv().active &&
      !zone(music.id).active &&
      source()?.surfaces.includes("panel") &&
      scene()?.layers_by_role["canvas.screen"]?.some((l) => l.effect.id === "screen");
    return shown ? source()?.inputs.screens.find((s) => s.enabled)?.id : undefined;
  };
  const screen = (): object => {
    const id = wanted();
    const off = { state: "off", backend: "", screen: "", fps: 0, hdr: false, protected: false, bars: NO_BARS };
    return id ? { ...off, backend: "dda", screen: id, ...agent } : off;
  };
  let last: string | undefined;
  const changed = (): void => {
    // Like the agent: what ended in an error stays so until nothing is wanted
    const now = wanted();
    if (now && !last) agent = { state: "waiting_consent" };
    last = now;
    sockets.forEach((send) => send());
  };

  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/api/v1", "");
    const put = request.method() === "PUT";
    if (path === "/state") return route.fulfill({ json: state });
    if (path === trouble.fail && put) {
      return route.fulfill({ status: 500, json: { error: { code: "internal", message: "no" } } });
    }
    if (path === trouble.unread && !put) {
      return route.fulfill({ status: 500, json: { error: { code: "internal", message: "no" } } });
    }
    if (path === trouble.hold && request.method() !== "GET") await new Promise<void>((go) => (release = go));
    if (path === "/library/items") return route.fulfill({ json: [] });
    if (/^\/sources\/[^/]+\/inputs$/.test(path)) {
      const screens = [
        { id: "one", name: "Desk display", width: 2560, height: 1440, primary: true },
        { id: "two", name: "TV", width: 3840, height: 2160, primary: false },
      ];
      return route.fulfill({
        json: { default_output: "Speakers", outputs: [], inputs: [], apps: [], screens, media: true },
      });
    }
    if (path === "/sources/local" && put) {
      const item = request.postDataJSON() as Source;
      state.sources.sources = [...state.sources.sources.filter((s) => s.id !== item.id), item];
      state.sources.revision++;
      changed();
      return route.fulfill({ json: item });
    }
    if (path === "/sources/local") return route.fulfill({ json: source() ?? local });
    if (path === "/sources") return route.fulfill({ json: state.sources });
    const [, , id = "", action] = path.split("/");
    if (action === "activate" || action === "deactivate") {
      // Both zones have the one lamp
      const other = zone(id === "tv" ? music.id : "tv");
      if (action === "activate") {
        const body = request.postDataJSON() as { take_over: boolean };
        if (id === "tv") activations.push(body);
        if (other.active && !body.take_over) {
          return route.fulfill({ json: { zone: id, active: false, conflicts: [other.id] } });
        }
        other.active = false;
      }
      zone(id).active = action === "activate";
      state.zones.revision++;
      changed();
      return route.fulfill({ json: { zone: id, active: zone(id).active, conflicts: [] } });
    }
    if (path.startsWith("/zones/") && put) {
      const item = request.postDataJSON() as Zone;
      state.zones.zones = state.zones.zones.map((z) => (z.id === item.id ? item : z));
      state.zones.revision++;
      return route.fulfill({ json: item });
    }
    if (path === "/zones") return route.fulfill({ json: state.zones });
    if (path === "/show") {
      if (put) {
        state.show = { ...(request.postDataJSON() as State["show"]), revision: state.show.revision + 1 };
        changed();
      }
      return route.fulfill({ json: state.show });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });
  // Like the node, the capture's state rides with the source's input topic
  await page.routeWebSocket("**/api/v1/live", (ws) => {
    const asked = new Set<string>();
    const send = (): void => {
      const own = { state: "connected", ...(asked.has("input:local") ? { screen: screen() } : {}) };
      // Of two zones that are on, the first has the lamp
      const lit = state.zones.zones.find((z) => z.active)?.id;
      const zones = Object.fromEntries(
        state.zones.zones.map((z) => [z.id, { active: z.id === lit, ambient: 0, quiet_s: 0 }]),
      );
      if (!trouble.mute)
        ws.send(JSON.stringify({ type: "status", data: { sources: { local: own }, zones, providers: {} } }));
    };
    sockets.add(send);
    tell = (document, revision) => ws.send(JSON.stringify({ type: "config_changed", data: { document, revision } }));
    ws.onClose(() => sockets.delete(send));
    ws.onMessage((message) => {
      const sent = JSON.parse(String(message)) as { subscribe?: string[]; unsubscribe?: string[] };
      for (const topic of sent.subscribe ?? []) {
        asked.add(topic);
        topics.add(topic);
      }
      for (const topic of sent.unsubscribe ?? []) asked.delete(topic);
      send();
    });
  });
  return {
    state,
    trouble,
    release: () => release(),
    source,
    tv,
    scene,
    topics,
    activations,
    problems,
    /** Someone switches the computer's screens elsewhere: these on, the others off. */
    switchScreens(...on: string[]) {
      const own = source() ?? (structuredClone(local) as Source);
      own.inputs.screens = ["one", "two"].map((id) => ({
        ...{ profile: "video" },
        id,
        enabled: on.includes(id),
        black_bars: { preset: "auto", mode: "default", threshold: 0.05 },
      }));
      state.sources.sources = [...state.sources.sources.filter((s) => s.id !== "local"), own];
      state.sources.revision++;
      changed();
      tell("sources", state.sources.revision);
    },
    unpair(id: string) {
      state.sources.sources = state.sources.sources.filter((s) => s.id !== id);
      state.sources.revision++;
      tell("sources", state.sources.revision);
    },
    on: () =>
      source()
        ?.inputs.screens.filter((s) => s.enabled)
        .map((s) => s.id) ?? [],
    report(next: Record<string, unknown>) {
      agent = next;
      changed();
    },
  };
}

const step = (page: Page, name: string) => expect(page.getByRole("heading", { name })).toBeVisible();

test("screen sync is set up, from the screen to its black bars", async ({ page }, info) => {
  const server = await node(page);
  await page.goto("/#/sources");
  await page.getByRole("link", { name: "Set up screen sync" }).click();

  await step(page, "Which screen?");
  await expect(page.getByRole("button", { name: /^Desk display/ })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: /^TV \(3840/ }).click();
  await page.getByRole("button", { name: "Use this screen" }).click();

  // Lights another zone drives are taken only once that is confirmed
  await step(page, "Which zone shows it?");
  await page.getByRole("button", { name: "Turn it on and show the screen" }).click();
  await expect(page.getByRole("alertdialog")).toContainText("Music drives some of these lights");
  expect(server.scene()).toBeUndefined();
  await page.getByRole("button", { name: "Take over" }).click();

  await step(page, "Permission to capture");
  expect(server.activations).toEqual([{ take_over: false }, { take_over: false }, { take_over: true }]);
  expect(
    server
      .source()
      ?.inputs.screens.filter((s) => s.enabled)
      .map((s) => s.id),
  ).toEqual(["two"]);
  expect(server.source()?.surfaces).toEqual(["s1", "panel"]);
  expect(server.scene()?.layers_by_role["canvas.screen"]?.map((l) => l.effect.id)).toEqual(["screen"]);
  const next = page.getByRole("button", { name: "Continue" });
  await expect(page.getByText("Waiting for permission")).toBeVisible();
  await expect(next).toBeDisabled();

  // Left in the middle, it goes on from there
  await page.reload();
  await step(page, "Permission to capture");
  const bars = { top: 0.125, bottom: 0.125, left: 0, right: 0 };
  server.report({ state: "capturing", fps: 60, bars });
  await expect(page.getByText("Capturing", { exact: true })).toBeVisible();
  await next.click();

  await step(page, "Black bars");
  await expect(page.getByRole("img", { name: "Black bars: 13% at the top and bottom" })).toBeVisible();
  await page.screenshot({ path: `screenshots/${info.project.name}-screen-bars.png`, fullPage: true });
  await page.getByRole("button", { name: "21:9" }).click();
  await expect.poll(() => server.source()?.inputs.screens[0]?.black_bars.preset).toBe("21:9");
  await next.click();

  await step(page, "Screen sync is set up");
  await expect(page.getByText("TV follows the screen of This computer.")).toBeVisible();
  await page.getByRole("button", { name: "Finish" }).click();
  await expect(page).toHaveURL(/#\/sources$/);

  // Neither the screen nor the canvas made of it is ever asked for (ADR-0037 D9)
  expect([...server.topics].filter((topic) => /^(surface|target):/.test(topic))).toEqual([]);
  expect(server.problems).toEqual([]);
});

/** To the step after the zone, taking the lamp over. */
async function showOnTv(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Use this screen" }).click();
  await page.getByRole("button", { name: "Turn it on and show the screen" }).click();
  await page.getByRole("button", { name: "Take over" }).click();
  await step(page, "Permission to capture");
}

test("Undo leaves nothing of the setup behind", async ({ page }) => {
  const server = await node(page);
  const before = structuredClone(server.state);
  await page.goto("/#/sources/screen/local");
  await showOnTv(page);
  expect(server.state.show.scenes).toHaveLength(before.show.scenes.length + 1);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  await expect.poll(() => server.state.show.scenes).toEqual(before.show.scenes);
  expect(server.state.show.active).toEqual(before.show.active);
  expect(server.tv().surfaces).toEqual(before.zones.zones[1]?.surfaces);
  expect(server.source()?.surfaces).toEqual(["s1"]);
  expect(server.source()?.inputs.screens.filter((s) => s.enabled)).toEqual([]);
  expect(server.problems).toEqual([]);
});

test("a failed save is tried again, not passed over", async ({ page }) => {
  const server = await node(page);
  server.trouble.fail = "/show";
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: "Use this screen" }).click();
  await page.getByRole("button", { name: "Turn it on and show the screen" }).click();
  await page.getByRole("button", { name: "Take over" }).click();
  await expect(page.getByRole("alert")).toContainText("couldn't be saved");
  await step(page, "Which zone shows it?");
  // Trying again while it still fails doesn't go on either
  await page.getByRole("button", { name: /^(Continue|Show the screen here)$/ }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await step(page, "Which zone shows it?");
  server.trouble.fail = "";
  await page.getByRole("button", { name: /^(Continue|Show the screen here)$/ }).click();
  await step(page, "Permission to capture");
  expect(server.scene()?.layers_by_role["canvas.screen"]?.map((l) => l.effect.id)).toEqual(["screen"]);
  // Undo still knows of the first try
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  await expect.poll(() => server.state.show.scenes.map((s) => s.name)).not.toContain("Screen sync");
  expect(server.problems).toEqual([]);
});

test("nothing else can be pressed during a save, and leaving stops what follows it", async ({ page }) => {
  const server = await node(page);
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: "Use this screen" }).click();
  await page.getByRole("button", { name: "Turn it on and show the screen" }).click();
  // The question is there, so its answer isn't the one held back
  await expect(page.getByRole("alertdialog")).toBeVisible();
  server.trouble.hold = "/zones/tv/activate";
  await page.getByRole("button", { name: "Take over" }).click();
  for (const name of ["Back", "Skip this step", "Skip setup", "TV"]) {
    await expect(page.getByRole("group").getByRole("button", { name, exact: true }).first()).toBeDisabled();
  }

  // The sections stay open; the late answer pulls no one back
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "System" }).click();
  await expect(page).toHaveURL(/#\/system$/);
  server.trouble.hold = "";
  server.release();
  await expect(page.getByText("TV is only partly set up")).toBeVisible();
  await expect(page).toHaveURL(/#\/system$/);
  expect(server.scene()).toBeUndefined();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  expect(server.problems).toEqual([]);
});

test("Undo goes back to the screen before a take-over that was cancelled", async ({ page }) => {
  const server = await node(page);
  server.switchScreens("one");
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: "Use this screen" }).click();
  await page.getByRole("button", { name: "Turn it on and show the screen" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Back" }).click();
  await page.getByRole("button", { name: /^TV \(3840/ }).click();
  await showOnTv(page);
  expect(server.on()).toEqual(["two"]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  expect(server.on()).toEqual(["one"]);
  expect(server.problems).toEqual([]);
});

test("Undo switches nothing on that was switched off after an abandoned run", async ({ page }) => {
  const server = await node(page);
  server.switchScreens("two");
  const sections = page.getByRole("navigation", { name: "Sections" });
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: /^Desk display/ }).click();
  await page.getByRole("button", { name: "Use this screen" }).click();
  await step(page, "Which zone shows it?");
  await sections.getByRole("link", { name: "Zones" }).click();
  await expect(page.getByRole("button", { name: "Set up a new zone" })).toBeVisible();
  server.switchScreens();

  await page.goto("/#/sources/screen/local");
  await step(page, "Which zone shows it?");
  await page.getByRole("button", { name: "Back" }).click();
  await showOnTv(page);
  expect(server.on()).toEqual(["one"]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  expect(server.on()).toEqual([]);
  expect(server.problems).toEqual([]);
});

test("Undo leaves the screen off when it was switched off since, and says so", async ({ page }) => {
  const server = await node(page);
  server.switchScreens("two");
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: /^Desk display/ }).click();
  await showOnTv(page);
  server.switchScreens();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("was switched off since, so none is on now")).toBeVisible();
  expect(server.on()).toEqual([]);
  expect(server.problems).toEqual([]);
});

test("Undo ends a retry that is under way", async ({ page }) => {
  const server = await node(page);
  server.switchScreens("two");
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: /^Desk display/ }).click();
  await showOnTv(page);
  server.report({ state: "error", message: "declined" });
  // The node's `off` doesn't come, so the retry waits its full 3 s
  const again = page.getByRole("button", { name: "Try again" });
  await expect(again).toBeVisible();
  server.trouble.mute = true;
  await again.click();
  await expect.poll(server.on).toEqual([]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => server.state.zones.zones.map((z) => z.active)).toEqual([true, false]);
  await page.waitForTimeout(4000);
  expect(server.on()).toEqual([]);
  expect(server.problems).toEqual([]);
});

test("the black-bar step says that Undo leaves its setting", async ({ page }) => {
  await node(page);
  await page.goto("/#/sources/screen/local");
  for (const name of ["Which screen?", "Which zone shows it?", "Permission to capture"]) {
    await step(page, name);
    await page.getByRole("button", { name: "Skip this step" }).click();
  }
  await expect(page.getByText("Undo of the setup leaves it as it is")).toBeVisible();
});

test("a zone that is on without its lights asks to take them over", async ({ page }) => {
  const server = await node(page);
  server.tv().active = true;
  await page.goto("/#/sources/screen/local");
  await showOnTv(page);
  expect(server.state.zones.zones.map((z) => z.active)).toEqual([false, true]);
  await expect(page.getByText("Waiting for permission")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a declined capture can be asked for again", async ({ page }) => {
  const server = await node(page);
  await page.goto("/#/sources/screen/local");
  await showOnTv(page);
  await expect(page.getByText("Waiting for permission")).toBeVisible();
  const again = page.getByRole("button", { name: "Try again" });
  await expect(again).toHaveCount(0);
  server.report({ state: "error", message: "the dialog was declined" });
  await expect(page.getByText("the dialog was declined")).toBeVisible();
  await again.click();
  await expect(page.getByText("Waiting for permission")).toBeVisible();
  expect(
    server
      .source()
      ?.inputs.screens.filter((s) => s.enabled)
      .map((s) => s.id),
  ).toEqual(["one"]);
  expect(server.problems).toEqual([]);
});

test("a reload comes back to the source that was picked, and one that is gone is said to be", async ({ page }) => {
  const server = await node(page, ["desk"]);
  await page.goto("/#/sources/screen/local");
  await step(page, "Which computer?");
  await page.getByRole("button", { name: "desk", exact: true }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await step(page, "Which screen?");
  await expect(page).toHaveURL(/\/desk$/);
  await page.reload();
  await step(page, "Which screen?");
  await expect(page.getByText("one screen of desk")).toBeVisible();

  await page.goto("/#/sources/screen/gone");
  await expect(page.getByText("That source isn't here any more.")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a skipped source step keeps the source over a reload, until it is unpaired", async ({ page }) => {
  const server = await node(page, ["desk"]);
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: "desk", exact: true }).click();
  await page.getByRole("button", { name: "Skip this step" }).click();
  await step(page, "Which screen?");
  await page.reload();
  await step(page, "Which screen?");
  await expect(page.getByText("one screen of desk")).toBeVisible();
  server.unpair("desk");
  await expect(page.getByText("That source isn't here any more.")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a source picked in the wizard and unpaired there isn't swapped for another", async ({ page }) => {
  const server = await node(page, ["desk"]);
  await page.goto("/#/sources/screen/local");
  await page.getByRole("button", { name: "desk", exact: true }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByText("one screen of desk")).toBeVisible();
  server.unpair("desk");
  await expect(page.getByText("That source isn't here any more.")).toBeVisible();
  expect(server.problems).toEqual([]);
});

test("a failed read of this computer's source can be tried again", async ({ page }) => {
  const server = await node(page, ["desk"]);
  server.trouble.unread = "/sources/local";
  await page.goto("/#/sources/screen/local");
  await expect(page.getByText("Couldn't read the sources.")).toBeVisible();
  server.trouble.unread = "";
  await page.getByRole("button", { name: "Try again" }).click();
  await step(page, "Which computer?");
  expect(server.problems).toEqual([]);
});

test("a zone says when protected content or the privacy setting stops it", async ({ page }) => {
  const server = await node(page);
  await page.goto("/#/sources/screen/local");
  await showOnTv(page);

  server.report({ state: "paused", message: "denied", settings_uri: SETTING });
  await expect(page.getByText("Not allowed")).toBeVisible();
  // The link does something only on Windows
  const windows = await page.evaluate(() => navigator.userAgent.includes("Windows NT"));
  const link = page.getByRole("link", { name: "Open the Windows setting" });
  await expect(link).toHaveCount(windows ? 1 : 0);
  if (windows) await expect(link).toHaveAttribute("href", SETTING);
  await page.getByRole("button", { name: "Skip setup" }).click();

  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Zones" }).click();
  await expect(page.getByText("Screen capture isn't allowed.")).toBeVisible();
  server.report({ state: "capturing", fps: 60, protected: true });
  await expect(page.getByText("Protected content.")).toBeVisible();
  await expect(page.getByText("Screen capture isn't allowed.")).toHaveCount(0);
  server.report({ state: "capturing", fps: 60 });
  await expect(page.getByText("Protected content.")).toHaveCount(0);
  expect(server.problems).toEqual([]);
});
