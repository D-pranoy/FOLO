import { describe, expect, it } from "vitest";

import { mockNode } from "../devices/mock-node";
import type { RemoteAccess, SystemInfo } from "./clients";
import { applyDraft, changes, cutsOff, difference, NO_DRAFT, readHosts, rebase, withDraft } from "./remote";

const ON: RemoteAccess = { enabled: true, allowed_hosts: ["tv.example"] };
const OFF: RemoteAccess = { ...ON, enabled: false };

/** A node whose setting somebody else may have changed. */
function node(remote_access: RemoteAccess) {
  let system: SystemInfo = { remote_access, start_at_sign_in: true, service: { installed: true, running: true } };
  return mockNode({
    "GET /system": () => system,
    "PUT /system": ({ body }) => (system = body as SystemInfo),
  });
}

describe("applying a change of remote access", () => {
  it("doesn't undo a switch-off this page hasn't seen", async () => {
    // The page read it while it was on; another admin has switched it off since
    const { client, sent } = node(OFF);
    const draft = { ...NO_DRAFT, hosts: "tv.example\nlights.example" };
    expect(await applyDraft(client, ON, draft)).toMatchObject({ moved: { remote_access: OFF } });
    expect(sent.map(({ method }) => method)).toEqual(["GET"]);

    // On top of the newest setting, only the name is a change
    const again = rebase(ON, OFF, draft);
    expect(again).toEqual({ enabled: null, hosts: "tv.example\nlights.example" });
    await applyDraft(client, OFF, again);
    expect(sent.at(-1)?.body).toMatchObject({
      remote_access: { enabled: false, allowed_hosts: ["tv.example", "lights.example"] },
    });
  });

  it("doesn't take away a name this page hasn't seen", async () => {
    const latest = { enabled: true, allowed_hosts: ["tv.example", "lights.example"] };
    const { client, sent } = node(latest);
    const draft = { ...NO_DRAFT, hosts: "new.example" };
    expect(await applyDraft(client, ON, draft)).toHaveProperty("moved");
    expect(sent).toHaveLength(1);
    expect(rebase(ON, latest, draft).hosts).toBe("lights.example\nnew.example");
  });

  it("sends the change, with the rest as the node has it now", async () => {
    const { client, sent } = node(ON);
    expect(await applyDraft(client, ON, { ...NO_DRAFT, enabled: false })).toHaveProperty("saved");
    expect(sent.at(-1)?.body).toEqual({
      remote_access: OFF,
      start_at_sign_in: true,
      service: { installed: true, running: true },
    });
  });
});

describe("a draft", () => {
  it("is no change until it differs", () => {
    expect(changes(ON, NO_DRAFT)).toBe(false);
    expect(changes(ON, { enabled: true, hosts: " tv.example\n" })).toBe(false);
    expect(changes(ON, { ...NO_DRAFT, enabled: false })).toBe(true);
    expect(changes(ON, { ...NO_DRAFT, hosts: "" })).toBe(true);
    // Untouched names go back as they are, however they are spelled
    const odd = { enabled: true, allowed_hosts: ["TV", "tv", "[::1]"] };
    expect(withDraft(odd, NO_DRAFT)).toEqual(odd);
  });

  it("switched there and back follows the newer setting", () => {
    expect(rebase(ON, OFF, { enabled: true, hosts: null })).toEqual(NO_DRAFT);
  });

  it("names what somebody else changed", () => {
    expect(difference(ON, OFF)).toEqual(["Remote access was turned off."]);
    expect(difference(ON, { enabled: true, allowed_hosts: ["a", "b"] })).toEqual([
      "Added: a, b.",
      "Taken away: tv.example.",
    ]);
    const two = { enabled: true, allowed_hosts: ["a", "b"] };
    expect(difference(two, { ...two, allowed_hosts: ["b", "a"] })).toEqual(["The names are in another order."]);
    expect(difference(ON, ON)).toEqual([]);
  });

  it("reads host names, and points out what isn't one", () => {
    expect(readHosts("tv.example, 192.168.1.5\n[fd00::5] fd00::5 tv.example")).toEqual({
      hosts: ["tv.example", "192.168.1.5", "fd00::5"],
      bad: [],
    });
    expect(readHosts("http://tv tv:8777 a/b").bad).toEqual(["http://tv", "tv:8777", "a/b"]);
    expect(readHosts(" \n ")).toEqual({ hosts: [], bad: [] });
  });
});

describe("cutsOff", () => {
  const at = (hostname: string, local = false) => ({ hostname, local });
  const names = (...allowed_hosts: string[]): RemoteAccess => ({ enabled: true, allowed_hosts });

  it("asks for every way to switch this browser off", () => {
    expect(cutsOff(ON, OFF, at("192.168.1.5"))).toBe(true);
    // A tunnel or a container's port has a loopback name on another machine
    expect(cutsOff(ON, OFF, at("localhost"))).toBe(true);
    expect(cutsOff(ON, OFF, at("localhost", true))).toBe(false);
    expect(cutsOff(OFF, ON, at("192.168.1.5"))).toBe(false);
  });

  it("knows the name in use in any spelling", () => {
    expect(cutsOff(names("TV.example"), names(), at("tv.example"))).toBe(true);
    expect(cutsOff(names("tv.example"), names(), at("tv.example."))).toBe(true);
    expect(cutsOff(names("FD00:0:0:0:0:0:0:5"), names(), at("[fd00::5]"))).toBe(true);
    expect(cutsOff(names("TV.example"), names("tv.example."), at("tv.example"))).toBe(false);
    expect(cutsOff(names("other"), names(), at("tv.example"))).toBe(false);
  });

  it("asks for every name the node takes only while it is listed", () => {
    // This computer all the same, but the Host check knows three names of it
    for (const name of ["folo.localhost", "localhost.", "127.0.0.2"]) {
      expect(cutsOff(names(name), names(), at(name)), name).toBe(true);
    }
    for (const name of ["localhost", "127.0.0.1", "[::1]"]) {
      expect(cutsOff(names(name), names(), at(name)), name).toBe(false);
    }
  });
});
