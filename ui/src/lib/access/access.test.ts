import { describe, expect, it, vi } from "vitest";

import { ApiError } from "../api/client";
import { mockNode } from "../devices/mock-node";
import { parseCode, type ConnectCode } from "../codes/link";
import { loginFailure, needsNoKey, pagesElsewhere, readEntry, readScope, refusalText } from "./access";

const SECRET = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const KEY = `folo_c_${SECRET}`;
const CODE = `folo://connect?v=1&n=Den&a=tv.local:8777,192.168.1.5:8777&k=${KEY}&f=awbfmb6x7xznqlxu`;

const refuse = (status: number, code: string) => () => Response.json({ error: { code, message: code } }, { status });

describe("readScope", () => {
  it("is admin when the requests can be read, and control when the scope doesn't reach", async () => {
    expect(await readScope(mockNode({ "GET /auth/requests": () => [] }).client)).toBe("admin");
    const control = mockNode({ "GET /auth/requests": refuse(403, "insufficient_scope") });
    expect(await readScope(control.client)).toBe("control");
  });

  it("claims nothing when it can't tell", async () => {
    expect(await readScope(mockNode({}).client)).toBeNull();
    expect(await readScope(mockNode({ "GET /auth/requests": refuse(500, "internal") }).client)).toBeNull();
  });
});

describe("the page's wait for its scope", () => {
  it("is 3 s at most", async () => {
    const timeout = vi.spyOn(AbortSignal, "timeout");
    await readScope(mockNode({ "GET /auth/requests": () => [] }).client);
    expect(timeout.mock.calls).toEqual([[3000]]);
    timeout.mockRestore();
  });
});

describe("needsNoKey", () => {
  it("takes one of the node's own names and the node's word", async () => {
    const own = mockNode({ "GET /system/status": () => ({}) });
    for (const name of ["localhost", "127.0.0.1", "[::1]"]) expect(await needsNoKey(own.client, name), name).toBe(true);
    // Loopback all the same, but by these names the node asks for a key
    for (const name of ["folo.localhost", "localhost.", "127.0.0.2", "tv.local"]) {
      expect(await needsNoKey(own.client, name), name).toBe(false);
    }
    // A container's port: the name is loopback, the browser isn't
    const elsewhere = mockNode({ "GET /system/status": refuse(403, "loopback_only") });
    expect(await needsNoKey(elsewhere.client, "localhost")).toBe(false);
  });
});

it("links to a code's other pages once each, and never to the reader's own computer", () => {
  const code = parseCode(
    CODE.replace("192.168.1.5:8777", "TV.local.:8777,127.0.0.1:8777,folo.localhost:1"),
  ) as ConnectCode;
  expect(pagesElsewhere(code, "phone.local")).toEqual(["http://tv.local:8777"]);
  expect(pagesElsewhere(undefined, "phone.local")).toEqual([]);
});

it("says what was refused", () => {
  const refusal = {
    document: "zones" as const,
    id: "z",
    name: "Desk",
    fields: ["targets", "flash_limiter", "color_mode"],
  };
  expect(refusalText(refusal)).toBe("Zone Desk: lights, flash limiter, color mode");
  expect(refusalText({ ...refusal, fields: [] })).toBe("Zone Desk");
});

describe("readEntry", () => {
  it("takes a key, and the key of this page's connect code", () => {
    expect(readEntry(` ${KEY}\n`, "x")).toEqual({ key: KEY });
    expect(readEntry(CODE, "tv.local:8777")).toEqual({ key: KEY });
    expect(readEntry(CODE, "192.168.1.5:8777")).toEqual({ key: KEY });
    expect(readEntry("  ", "x")).toEqual({});
  });

  it("points out a code for other addresses", () => {
    expect(readEntry(CODE, "other.local:8777")).toMatchObject({ key: KEY, elsewhere: { name: "Den" } });
  });

  it.each([
    ["half a key", KEY.slice(0, 30)],
    ["a key with more after it", `${KEY}x`],
    ["a broken code", CODE.replace("&f=", "&g=")],
    ["another word", "hunter2"],
  ])("refuses %s without sending or repeating it", (_, text) => {
    const entry = readEntry(text, "tv.local:8777");
    expect(entry.key).toBeUndefined();
    expect(entry.problem).toBeTruthy();
    expect(entry.problem).not.toContain(SECRET.slice(0, 12));
    expect(entry.problem).not.toContain("hunter2");
  });
});

describe("loginFailure", () => {
  it("waits as long as the node says, within reason", () => {
    const wait = (seconds?: number) => loginFailure(new ApiError(429, "too_many_attempts", "", {}, seconds)).wait;
    expect(wait(8)).toBe(8);
    expect(wait(undefined)).toBe(60);
    expect(wait(1e9)).toBe(300);
    expect(wait(0)).toBe(1);
  });

  it("tells an unknown key from a node that doesn't answer", () => {
    expect(loginFailure(new ApiError(401, "unauthorized", "")).text).toContain("doesn't know this key");
    expect(loginFailure(new ApiError(0, "network", "")).text).toContain("didn't answer");
  });
});
