import { describe, expect, it } from "vitest";

import { parseCode, type ConnectCode } from "../codes/link";
import {
  addHost,
  firstAddress,
  lastAttempt,
  loadHosts,
  MAX_HOSTS,
  newAddresses,
  nextAddress,
  noteAttempt,
  opened,
  replaceHost,
  saveHosts,
  type Change,
  type Host,
} from "./hosts";

const ID = "awbfmb6x7xznqlxu";
const KEY = "folo_c_AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const code = (addresses: string): ConnectCode =>
  parseCode(`folo://connect?v=1&n=Den&a=${addresses}&k=${KEY}&f=${ID}`) as ConnectCode;
const DEN: Host = { id: ID, name: "Den", addresses: ["den.local:8777", "192.168.1.5:8777"] };

function memory(content: Record<string, string> = {}) {
  const kept = new Map(Object.entries(content));
  const store = {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
    removeItem: (key: string) => void kept.delete(key),
  };
  return { kept, storage: () => store };
}

const blocked = (): never => {
  throw new Error("blocked");
};

describe("adding a host", () => {
  it("keeps everything but the key", () => {
    const { hosts } = addHost([], code("den.local:8777,192.168.1.5:8777"), "tv.local", "other");
    expect(hosts).toEqual([DEN]);
    const { kept, storage } = memory();
    expect(saveHosts(hosts ?? [], storage)).toBe(true);
    expect([...kept.values()].join()).not.toContain("folo_c_");
    expect(loadHosts("tv.local", storage)).toEqual([DEN]);
  });

  it("asks before a known controller's link leads anywhere else", () => {
    const added = addHost([DEN], code("evil.example:80,den.local:8777"), "tv.local", undefined);
    expect(added.hosts).toBeUndefined();
    const change = added.change as Change;
    expect(change).toMatchObject({ old: DEN, next: { addresses: ["evil.example:80", "den.local:8777"] } });
    expect(newAddresses(change)).toEqual(["evil.example:80"]);
    // Another order opens another address first
    expect(addHost([DEN], code("192.168.1.5:8777,den.local:8777"), "tv.local", undefined).change).toBeDefined();
    expect(replaceHost([DEN], change).hosts).toEqual([change.next]);
    // The entry changed while the question was open
    const other = { ...DEN, addresses: ["den.local:9000"] };
    expect(replaceHost([other], change)).toEqual({ change: { old: other, next: change.next } });
  });

  it("leaves a known controller as it is when the addresses are the same", () => {
    const known = [{ ...DEN, name: "Living room", last: "192.168.1.5:8777" }];
    expect(addHost(known, code("DEN.local.:8777,192.168.1.5:8777"), "tv.local", undefined)).toEqual({ hosts: known });
  });

  it("leaves out addresses that lead nowhere or off the network", () => {
    const { hosts } = addHost([], code("127.0.0.1:8777,8.8.8.8:80,den.local:8777"), "tv.local", undefined);
    expect(hosts?.[0]?.addresses).toEqual(["den.local:8777"]);
    expect(addHost([], code("127.0.0.1:8778"), "localhost", undefined).hosts).toHaveLength(1);
    expect(addHost([], code("127.0.0.1:8778"), "tv.local", undefined).problem).toContain("Turn on remote access");
    expect(addHost([], code("8.8.8.8:80"), "tv.local", undefined).problem).toContain("local network");
  });

  it("refuses this page's own controller, and a list without end", () => {
    expect(addHost([], code("den.local:8777"), "tv.local", ID).problem).toContain("this page is from");
    const full = Array.from({ length: MAX_HOSTS }, (_, i) => ({ ...DEN, id: `${i}` }));
    expect(addHost(full, code("den.local:8777"), "tv.local", undefined).problem).toContain("Remove one");
  });
});

describe("the stored list", () => {
  it("is checked again, since anything could have written it", () => {
    const evil = [
      { ...DEN, addresses: ["evil.example/path:80", "8.8.8.8:80"] },
      { ...DEN, id: "<script>" },
      { ...DEN, last: "8.8.8.8:80", key: KEY },
      { ...DEN, name: "Twice" },
      null,
      7,
    ];
    const { storage } = memory({ "folo.hosts": JSON.stringify(evil) });
    expect(loadHosts("tv.local", storage)).toEqual([DEN]);
  });

  it("is empty when it can't be read", () => {
    expect(loadHosts("tv.local", memory({ "folo.hosts": "{" }).storage)).toEqual([]);
    expect(loadHosts("tv.local", memory({ "folo.hosts": "{}" }).storage)).toEqual([]);
    expect(loadHosts("tv.local", blocked)).toEqual([]);
    expect(saveHosts([DEN], blocked)).toBe(false);
  });
});

describe("several addresses", () => {
  it("are tried in order, and the one opened last comes first", () => {
    expect(firstAddress(DEN)).toBe("den.local:8777");
    expect(nextAddress(DEN, "den.local:8777")).toBe("192.168.1.5:8777");
    expect(nextAddress(DEN, "192.168.1.5:8777")).toBe("den.local:8777");
    expect(nextAddress({ ...DEN, addresses: ["den.local:8777"] }, "den.local:8777")).toBeNull();
    const [after] = opened([DEN], { id: ID, address: "192.168.1.5:8777" });
    expect(firstAddress(after as Host)).toBe("192.168.1.5:8777");
  });

  it("offers another only for a link of a known host", () => {
    const { storage } = memory();
    noteAttempt({ id: ID, address: "den.local:8777" }, storage);
    expect(lastAttempt([DEN], storage)).toEqual({ id: ID, address: "den.local:8777" });
    expect(lastAttempt([], storage)).toBeNull();
    noteAttempt({ id: ID, address: "evil.example:80" }, storage);
    expect(lastAttempt([DEN], storage)).toBeNull();
    noteAttempt(null, storage);
    expect(lastAttempt([DEN], storage)).toBeNull();
  });
});
