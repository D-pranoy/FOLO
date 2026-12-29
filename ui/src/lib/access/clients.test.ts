import { describe, expect, it } from "vitest";

import { ApiError } from "../api/client";
import {
  decisionFailure,
  goodName,
  issueFailure,
  lastAdmin,
  lastUsed,
  pagesOf,
  reachable,
  saveFailure,
  timeLeft,
  type SystemInfo,
} from "./clients";

const NOW = 1_800_000_000_000;
const seconds = NOW / 1000;
const system = (enabled: boolean, restart: string[] = []): SystemInfo => ({
  remote_access: { enabled, allowed_hosts: [] },
  start_at_sign_in: false,
  service: { installed: false, running: false },
  restart_required: restart,
});

describe("a client device", () => {
  it("needs a name the node takes", () => {
    expect(goodName(" Phone ")).toBe(true);
    expect(goodName("   ")).toBe(false);
    expect(goodName("🎵".repeat(64))).toBe(true);
    expect(goodName("a".repeat(65))).toBe(false);
  });

  it("claims no more about its last use than the node knows", () => {
    const client = (last_used: number) => ({ id: "a", name: "a", scope: "control" as const, created: 1, last_used });
    expect(lastUsed(client(0), NOW)).toBe("never used");
    expect(lastUsed(client(seconds - 600), NOW)).toBe("used just now");
    expect(lastUsed(client(seconds - 1800), NOW)).toBe("used within the hour");
    expect(lastUsed(client(seconds - 86400), NOW)).toContain("last used ");
  });

  it("is told the pages its browser can open, and none on its own machine", () => {
    const code = (addresses: string): string =>
      `folo://connect?v=1&n=Den&a=${addresses}&k=folo_c_AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&f=awbfmb6x7xznqlxu`;
    expect(pagesOf(code("tv.local:8777,192.168.1.5:8777"))).toEqual([
      "http://tv.local:8777",
      "http://192.168.1.5:8777",
    ]);
    expect(pagesOf(code("127.0.0.1:8777"))).toEqual([]);
    // The page list is keyed by these: a second one would keep the code from showing
    expect(pagesOf(code("attic.local:8777,ATTIC.local:8777"))).toEqual(["http://attic.local:8777"]);
    expect(pagesOf("nonsense")).toEqual([]);
  });

  it("may be the last one that can change things", () => {
    const client = (id: string, scope: "admin" | "control") => ({ id, name: id, scope, created: 1, last_used: 0 });
    const [phone, tablet, other] = [client("a", "admin"), client("b", "control"), client("c", "admin")];
    expect(lastAdmin([phone, tablet], phone)).toBe(true);
    expect(lastAdmin([phone, tablet], tablet)).toBe(false);
    expect(lastAdmin([phone, tablet, other], phone)).toBe(false);
  });

  it("may exist although its code was lost", () => {
    expect(issueFailure(new ApiError(0, "network", "gone"), "Phone")).toContain("remove it and add it again");
    expect(issueFailure(new ApiError(409, "list_full", ""), "Phone")).toContain("Remove one");
  });
});

describe("a request for a key", () => {
  it("shows no time that the two clocks can't agree on", () => {
    expect(timeLeft(seconds + 170, NOW)).toBe("runs out in about 3 minutes");
    expect(timeLeft(seconds + 30, NOW)).toBe("runs out in less than a minute");
    expect(timeLeft(seconds - 500, NOW)).toBe("runs out within 3 minutes");
    expect(timeLeft(seconds + 9000, NOW)).toBe("runs out within 3 minutes");
  });

  it("says that it ended", () => {
    expect(decisionFailure(new ApiError(404, "not_found", "nothing here"), true)).toContain("has ended");
  });

  it("says that another took its place", () => {
    expect(decisionFailure(new ApiError(409, "request_replaced", "no"), true)).toContain("nothing was decided");
  });

  it("may have been approved although the answer was lost", () => {
    expect(decisionFailure(new ApiError(0, "network", ""), true)).toContain("may have access now");
    expect(decisionFailure(new ApiError(0, "network", ""), false)).not.toContain("may have access");
  });
});

describe("remote access", () => {
  it("runs as it is set, unless that waits for a restart", () => {
    const waiting = ["remote_access.enabled"];
    expect(reachable(system(true))).toBe(true);
    expect(reachable(system(true, waiting))).toBe(false);
    expect(reachable(system(false))).toBe(false);
    expect(reachable(system(false, waiting))).toBe(true);
    expect(reachable(system(true, ["listen.port"]))).toBe(true);
  });

  it("names what fixes a setting", () => {
    const by = { setting: "remote_access.enabled", by: "FOLO_REMOTE_ACCESS" };
    expect(saveFailure(new ApiError(409, "overridden", "", by))).toContain("FOLO_REMOTE_ACCESS fixes remote access");
    expect(saveFailure(new ApiError(422, "reload_failed", "no room"))).toBe("Nothing was changed: no room");
    expect(saveFailure(new ApiError(0, "network", ""))).toContain("may or may not");
  });
});
