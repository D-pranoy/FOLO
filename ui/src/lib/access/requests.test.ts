import { describe, expect, it } from "vitest";

import { mockNode } from "../devices/mock-node";
import type { Scope } from "./access";
import type { KeyRequest } from "./clients";
import { decide, keepPicks, pick, requestKey } from "./requests";

const FIRST: KeyRequest = { id: "X123", name: "Home Assistant", address: "192.168.1.9", expires: 1000 };
/** Another request that came with the first one's id. */
const LATER: KeyRequest = { ...FIRST, address: "192.168.1.66", expires: 1100 };

function node(waiting: KeyRequest[]) {
  return mockNode({
    "GET /auth/requests": () => waiting,
    "POST /auth/requests/X123/approve": () => new Response(null, { status: 204 }),
    "POST /auth/requests/X123/reject": () => new Response(null, { status: 204 }),
  });
}

describe("a pick", () => {
  it("belongs to one request, and goes with it", () => {
    const picks = pick(new Map<string, Scope>(), FIRST, "admin");
    expect(keepPicks(picks, [FIRST]).get(requestKey(FIRST))).toBe("admin");
    expect(keepPicks(picks, [LATER]).size).toBe(0);
    expect(picks.get(requestKey(LATER))).toBeUndefined();
  });

  it("isn't shared by requests that differ in any of what is shown", () => {
    const others = [LATER, { ...FIRST, name: "Stranger" }, { ...FIRST, expires: 1001 }, { ...FIRST, id: "X124" }];
    expect(new Set([FIRST, ...others].map(requestKey)).size).toBe(5);
  });
});

describe("a decision", () => {
  it("sends the scope that was shown", async () => {
    for (const scope of ["admin", "control"] as const) {
      const { client, sent } = node([FIRST]);
      await decide(client, FIRST, scope);
      expect(sent.at(-1)).toEqual({ method: "POST", path: "/auth/requests/X123/approve", body: { scope } });
    }
    const { client, sent } = node([FIRST]);
    await decide(client, FIRST, null);
    expect(sent.at(-1)?.path).toBe("/auth/requests/X123/reject");
  });

  it("doesn't reach another request with the same id", async () => {
    for (const waiting of [[LATER], []]) {
      const { client, sent } = node(waiting);
      await expect(decide(client, FIRST, "admin")).rejects.toMatchObject({ code: "not_found" });
      expect(sent.map(({ method }) => method)).toEqual(["GET"]);
    }
  });
});
