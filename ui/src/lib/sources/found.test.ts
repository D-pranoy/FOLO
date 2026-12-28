import { describe, expect, it } from "vitest";

import { ApiError } from "../api/client";
import { mockNode } from "../devices/mock-node";
import { findControllers, whyNotFound } from "./found";

const KEY = "A".repeat(43);

const controller = (id: string, name: string, addresses: string[]): object => ({
  id,
  fingerprint: "k3xq-2mfa-q7tc-4pzr",
  public_key: KEY,
  name,
  addresses,
  more: false,
  last_seen: 7,
});

describe("findControllers", () => {
  it("gives what a request to join needs, with every address", async () => {
    const node = mockNode({
      "POST /system/controllers/discover": () => ({
        controllers: [
          controller("k3xq2mfaq7tc4pzr", "TV", ["tv.local:8777", "10.0.0.5:8777"]),
          // A copied name stays an entry of its own
          controller("aaaaaaaaaaaaaaaa", "TV", ["10.0.0.66:8777"]),
        ],
        more: true,
      }),
    });
    expect(await findControllers(node.client)).toEqual({
      controllers: [
        {
          id: "k3xq2mfaq7tc4pzr",
          more: false,
          ask: { address: "tv.local:8777", addresses: ["10.0.0.5:8777"], public_key: KEY, name: "TV" },
        },
        {
          id: "aaaaaaaaaaaaaaaa",
          more: false,
          ask: { address: "10.0.0.66:8777", addresses: [], public_key: KEY, name: "TV" },
        },
      ],
      more: true,
    });
  });

  it("leaves out one without an address", async () => {
    const answer = { controllers: [controller("aaaaaaaaaaaaaaaa", "TV", [])], more: false };
    const node = mockNode({ "POST /system/controllers/discover": () => answer });
    expect((await findControllers(node.client)).controllers).toEqual([]);
  });

  it("says why it didn't search", () => {
    const refused = (code: string): string => whyNotFound(new ApiError(409, code, "as the node says"));
    expect(refused("discovery_off")).toContain("turned off");
    expect(refused("loopback_only")).toContain("on the computer that is joining");
    expect(refused("not_a_source")).toBe("as the node says");
    expect(whyNotFound(new Error("broken"))).toBe("broken");
  });
});
