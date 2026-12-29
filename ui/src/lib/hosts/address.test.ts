import { describe, expect, it } from "vitest";

import { hostKey, isAt, isLoopback, isLoopbackAddress, openable, originOf, sameAddresses } from "./address";

describe("originOf", () => {
  it.each([
    ["tv.local:8777", "http://tv.local:8777"],
    ["TV:80", "http://tv"],
    ["192.168.1.5:8777", "http://192.168.1.5:8777"],
    ["10.0.0.1:1", "http://10.0.0.1:1"],
    ["172.31.0.1:8777", "http://172.31.0.1:8777"],
    ["169.254.3.4:8777", "http://169.254.3.4:8777"],
    ["127.0.0.1:8777", "http://127.0.0.1:8777"],
    ["[fd00::5]:8777", "http://[fd00::5]:8777"],
    ["[fe80::1]:8777", "http://[fe80::1]:8777"],
    ["[::1]:8777", "http://[::1]:8777"],
    ["[::ffff:192.168.1.5]:8777", "http://[::ffff:c0a8:105]:8777"],
    // Only ever a host name after http://
    ["javascript:1", "http://javascript:1"],
  ])("opens %s", (address, origin) => {
    expect(originOf(address)).toBe(origin);
  });

  it.each([
    // Public addresses, however they are written
    "8.8.8.8:80",
    "172.32.0.1:80",
    "134744072:80",
    "0x08.8.8.8:80",
    "[2001:db8::1]:80",
    "[::ffff:8.8.8.8]:80",
    // Not an address and nothing more
    "https://tv.local:8777",
    "javascript:alert(1)",
    "user@tv.local:8777",
    "tv.local:8777/path",
    "tv.local:8777#x",
    "tv.local",
    "999.1.1.1:80",
    "",
  ])("refuses %s", (address) => {
    expect(originOf(address)).toBeNull();
  });
});

it("knows this computer by all its names", () => {
  for (const name of ["localhost", "127.0.0.1", "127.1.2.3", "[::1]", "LOCALHOST", "localhost.", "folo.localhost"])
    expect(isLoopback(name), name).toBe(true);
  for (const name of ["tv.local", "192.168.1.5", "[fd00::1]", "localhost.example"])
    expect(isLoopback(name), name).toBe(false);
  expect(isLoopbackAddress("0x7f.1:8777")).toBe(true);
  expect(isLoopbackAddress("nonsense")).toBe(false);
});

it("compares an address with the page's own, as the browser writes both", () => {
  expect(isAt("TV.local:8777", "tv.local:8777")).toBe(true);
  expect(isAt("tv.local:80", "tv.local")).toBe(true);
  expect(isAt("tv.local:8778", "tv.local:8777")).toBe(false);
});

it("compares hosts as the browser does: case, trailing dot and IPv6 forms", () => {
  expect(hostKey("ATTIC.local.")).toBe("attic.local");
  expect(hostKey("[FD00:0:0:0:0:0:0:5]")).toBe("fd00::5");
  expect(hostKey("fd00::5")).toBe("fd00::5");
  expect(isAt("ATTIC.local.:8777", "attic.local:8777")).toBe(true);
  expect(isAt("[FD00:0::5]:80", "[fd00::5]")).toBe(true);
  expect(sameAddresses(["TV:1", "a:1"], ["tv.:1", "a:1"])).toBe(true);
  expect(sameAddresses(["a:1", "tv:1"], ["tv:1", "a:1"])).toBe(false);
});

it("offers each place once, however often a code names it", () => {
  const spelled = ["attic.local:8777", "ATTIC.local:8777", "attic.local.:8777", "[fd00::5]:1", "[FD00:0::5]:1"];
  expect(openable(spelled, "tv.local")).toEqual(["attic.local:8777", "[fd00::5]:1"]);
  expect(openable(["127.0.0.1:1", "localhost.:1", "8.8.8.8:1"], "tv.local")).toEqual([]);
  expect(openable(["127.0.0.1:1"], "localhost")).toEqual(["127.0.0.1:1"]);
});
