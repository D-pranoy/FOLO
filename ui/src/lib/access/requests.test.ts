import { describe, expect, it } from "vitest";

import { mockNode } from "../devices/mock-node";
import type { Scope } from "./access";
import type { KeyRequest } from "./clients";
import { decide, keepPicks, pick, requestKey } from "./requests";

const FIRST: KeyRequest = {
  id: "X123",
  name: "Home Assistant",
  address: "192.168.1.9",
  expires: 1000,
  instance: "1-a",
};
/** Another request that came with the first one's id. */
const LATER: KeyRequest = { ...FIRST, address: "192.168.1.66", expires: 1100, instance: "2-b" };

const done = (): Response => new Response(null, { status: 204 });
const node = () => mockNode({ "POST /auth/requests/X123/approve": done, "POST /auth/requests/X123/reject": done });

describe("a pick", () => {
  it("belongs to one request, and goes with it", () => {
    const picks = pick(new Map<string, Scope>(), FIRST, "admin");
    expect(keepPicks(picks, [FIRST]).get(requestKey(FIRST))).toBe("admin");
    expect(keepPicks(picks, [LATER]).size).toBe(0);
    expect(picks.get(requestKey(LATER))).toBeUndefined();
  });

  it("isn't shared by requests that differ in any of what is shown", () => {
    const others = [
      LATER,
      { ...FIRST, name: "Stranger" },
      { ...FIRST, expires: 1001 },
      { ...FIRST, id: "X124" },
      { ...FIRST, instance: "2-b" },
    ];
    expect(new Set([FIRST, ...others].map(requestKey)).size).toBe(6);
  });
});

describe("a decision", () => {
  it("names the request that was shown, with the scope that was shown", async () => {
    const { client, sent } = node();
    await decide(client, FIRST, "admin");
    await decide(client, FIRST, "control");
    await decide(client, FIRST, null);
    expect(sent).toEqual([
      { method: "POST", path: "/auth/requests/X123/approve", body: { scope: "admin", instance: "1-a" } },
      { method: "POST", path: "/auth/requests/X123/approve", body: { scope: "control", instance: "1-a" } },
      { method: "POST", path: "/auth/requests/X123/reject", body: { instance: "1-a" } },
    ]);
  });
});
