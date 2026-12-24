import { describe, expect, it } from "vitest";

import {
  approvable,
  busy,
  byHand,
  forAll,
  lastChecked,
  pill,
  shownUpdates,
  type NodeUpdate,
  type UpdatePolicy,
} from "./updates";

const row = (change: Partial<NodeUpdate> = {}): NodeUpdate => ({
  node: "n",
  role: "source",
  current: "1.1.0",
  available: "1.2.0",
  state: "available",
  approved: false,
  skipped: false,
  waiting: "",
  progress: 0,
  release_url: "https://github.com/D-pranoy/FOLO/releases/tag/v1.2.0",
  install_type: "appimage",
  installs: true,
  message: "",
  checked: 1,
  ...change,
});
const policy = (mode: UpdatePolicy["mode"] = "approve"): UpdatePolicy => ({
  channel: "stable",
  mode,
  window: { enabled: false, start: "03:00", end: "05:00", time_zone: "" },
});

describe("approvable", () => {
  it("offers an update the node can install itself", () => {
    expect(approvable(row(), policy())).toBe(true);
    expect(approvable(row({ state: "failed" }), policy("automatic"))).toBe(true);
  });

  it("offers nothing where approving would be refused", () => {
    expect(approvable(row(), policy("notify"))).toBe(false);
    expect(approvable(row(), null)).toBe(false);
    expect(approvable(row({ available: "", state: "idle" }), policy())).toBe(false);
    expect(approvable(row({ approved: true }), policy())).toBe(false);
    expect(approvable(row({ installs: false }), policy())).toBe(false);
  });
});

describe("updating all", () => {
  it("leaves out what was skipped or has failed", () => {
    const rows = [row({ node: "a" }), row({ node: "b", skipped: true }), row({ node: "c", state: "failed" })];
    expect(rows.every((each) => approvable(each, policy()))).toBe(true);
    expect(forAll(rows, policy()).map((each) => each.node)).toEqual(["a"]);
  });

  it("sends the version each row shows", () => {
    const rows = [row(), row({ node: "m", available: "1.3.0" })];
    expect(shownUpdates(rows)).toEqual([
      { node: "n", version: "1.2.0" },
      { node: "m", version: "1.3.0" },
    ]);
  });
});

describe("what a row says", () => {
  it("names what an approved update waits for", () => {
    const waiting = row({ approved: true, waiting: "controller" });
    expect(pill(waiting).label).toContain("after the controller");
    expect(pill(row({ approved: true, waiting: "window", state: "ready" })).label).toContain("window");
  });

  it("never calls a node that takes no updates up to date", () => {
    const refused = row({ available: "", state: "idle", message: "no update public key" });
    expect(pill(refused).label).toBe("Not known");
    expect(pill(row({ available: "", state: "idle", checked: 0 })).label).toBe("Not known");
    expect(pill(row({ available: "", state: "idle" }))).toEqual({ label: "Up to date", status: "ok" });
  });

  it("shows how far a download is", () => {
    const loading = row({ approved: true, state: "downloading", progress: 0.429 });
    expect(pill(loading).label).toBe("Downloading 42%");
    expect(busy([row(), loading])).toBe(true);
    expect(busy([row()])).toBe(false);
  });

  it("tells how to update what a package manager installed", () => {
    const deb = { install_type: "deb", installs: false } as const;
    expect(byHand(row(deb))).toContain("apt");
    expect(byHand(row({ ...deb, available: "" }))).toBe("");
    expect(byHand(row({ ...deb, message: "Run apt." }))).toBe("");
    expect(byHand(row())).toBe("");
  });

  it("says when a node was never checked", () => {
    expect(lastChecked(row({ checked: 0 }))).toBe("Not checked yet");
    expect(lastChecked(row())).toContain("Last checked");
  });
});
