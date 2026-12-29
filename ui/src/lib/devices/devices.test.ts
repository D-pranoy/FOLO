import { describe, expect, it } from "vitest";

import { hyperion, webLink, wled } from "./admin";
import { mockNode } from "./mock-node";
import { isAdded, newProvider, parseAddress, stateOf, discover } from "./providers";
import { createAdmin, type AdminState } from "./run";
import type { ProviderInstance } from "../api/types";

const strip = {
  id: "w1",
  kind: "wled",
  name: "Strip",
  enabled: true,
  rate_hz: 60,
  settings: { kind: "wled", host: "wled.test", transport: "ddp", timeout_s: 2 },
  output: "element",
} satisfies ProviderInstance;

describe("providers", () => {
  it("reads an address with or without a port", () => {
    expect(parseAddress(" hyperion.test:19444 ")).toEqual({ host: "hyperion.test", port: 19444 });
    expect(parseAddress("fe80::1")).toEqual({ host: "fe80::1" });
    expect(parseAddress("[fe80::1]:80")).toEqual({ host: "fe80::1", port: 80 });
    expect(parseAddress("host:99999")).toEqual({ host: "host" });
  });

  it("builds a new instance per kind", () => {
    expect(newProvider("hyperion", "", "h.test:1234").settings).toEqual({
      kind: "hyperion",
      host: "h.test",
      port: 1234,
    });
    expect(newProvider("hue", "Bridge", "b.test", "abc").settings).toEqual({
      kind: "hue",
      address: "b.test",
      bridge_id: "abc",
    });
    expect(newProvider("wled", " ", "w.test").name).toBe("WLED");
  });

  it("knows a discovered device that is already added", () => {
    expect(isAdded([strip], { kind: "wled", id: "x", name: "x", address: "WLED.test:80" })).toBe(true);
    expect(isAdded([strip], { kind: "hyperion", id: "x", name: "x", address: "wled.test" })).toBe(false);
  });

  it("shows the live state", () => {
    const status = { sources: {}, zones: {}, providers: { w1: { state: "error" as const, message: "No answer" } } };
    expect(stateOf(strip, status)).toEqual({ label: "No answer", pill: "err" });
    expect(stateOf({ ...strip, enabled: false }, status).label).toBe("Off");
  });

  it("asks the node to discover", async () => {
    const node = mockNode({ "POST /providers/discover": () => [] });
    expect(await discover(node.client)).toEqual([]);
  });
});

describe("administration", () => {
  const path = "/providers/w1/admin/power";
  const setup = () => {
    const node = mockNode({
      [`GET ${path}`]: () => ({ current: { on: false } }),
      [`POST ${path}`]: () => ({ current: { on: true } }),
    });
    let state!: AdminState;
    const admin = createAdmin(node.client, "w1", ["power"], (next) => (state = next));
    return { node, admin, state: () => state };
  };

  it("sends nothing until the change is confirmed", async () => {
    const { node, admin, state } = setup();
    admin.ask(wled.power(true));
    expect(node.sent).toEqual([]);
    expect(state().pending?.summary).toBe("Turn the device on.");
    admin.cancel();
    await admin.confirm();
    expect(node.sent).toEqual([]);
  });

  it("sends a confirmed change once, then reads again", async () => {
    const { node, admin } = setup();
    admin.ask(wled.power(true));
    await Promise.all([admin.confirm(), admin.confirm()]);
    expect(node.sent.map((s) => [s.method, s.body])).toEqual([
      ["POST", { on: true }],
      ["GET", undefined],
    ]);
  });

  it("keeps the device's refusal", async () => {
    const node = mockNode({
      "POST /providers/w1/admin/power": () =>
        Response.json({ error: { code: "provider_error", message: "PIN needed" } }, { status: 502 }),
    });
    let state!: AdminState;
    const admin = createAdmin(node.client, "w1", [], (next) => (state = next));
    admin.ask(wled.power(true));
    await admin.confirm();
    expect(state.error).toBe("PIN needed");
    expect(state.busy).toBe(false);
  });

  it("says what each change does", () => {
    expect(wled.createSegment(0, 30, "Left").summary).toContain("LEDs 0 to 29");
    expect(hyperion.clear(-1).summary).toContain("every priority");
    expect(hyperion.source(null).body).toEqual({ auto: true });
  });

  it("links only to web addresses", () => {
    expect(webLink("http://wled.test/")).toBe("http://wled.test/");
    expect(webLink("javascript:alert(1)")).toBeNull();
  });
});
