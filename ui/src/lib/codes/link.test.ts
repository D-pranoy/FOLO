import { describe, expect, it } from "vitest";

import { blake2s256 } from "./blake2s";
import { fingerprint, isAddress, MAX_CODE, nodeId, parseCode } from "./link";

const hex = (bytes: Uint8Array): string => [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
const counted = (length: number): Uint8Array => Uint8Array.from({ length }, (_, i) => i);

const KEY = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const ID = "awbfmb6x7xznqlxu";
const SECRET = "q6urq6urq6urq6urq6urqw";
const INVITE =
  `folo://join?v=1&c=${ID}&pk=${KEY}&a=192.168.1.5:8777,[fd00::5]:8777` +
  `&s=${SECRET}&e=1800000000&n=Wohnzimmer%20%26%20K%C3%BCche`;
const CLIENT_KEY = `folo_c_${KEY}`;
const CONNECT = `folo://connect?v=1&n=Den&a=tv.local:8777&k=${CLIENT_KEY}&f=${ID}`;

// The vectors are Python's hashlib.blake2s
describe("blake2s256", () => {
  it.each([
    [0, "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9"],
    [64, "56f34e8b96557e90c1f24b52d0c89d51086acf1b00f634cf1dde9233b8eaaa3e"],
    [65, "1b53ee94aaf34e4b159d48de352c7f0661d0a40edff95a0b1639b4090e974472"],
    [200, "6d244e1a06ce4ef578dd0f63aff0936706735119ca9c8d22d86c801414ab9741"],
  ])("hashes %i bytes", (length, digest) => {
    expect(hex(blake2s256(counted(length)))).toBe(digest);
  });
});

describe("an invite", () => {
  it("is read as the node writes it", () => {
    expect(nodeId(counted(32))).toBe(ID);
    expect(parseCode(` ${INVITE}\n`)).toEqual({
      kind: "join",
      controllerId: ID,
      name: "Wohnzimmer & Küche",
      addresses: ["192.168.1.5:8777", "[fd00::5]:8777"],
      expires: 1_800_000_000,
      code: INVITE,
    });
  });

  it("may hold unknown fields", () => {
    expect(parseCode(`${INVITE}&later=1`).kind).toBe("join");
  });

  it.each([
    ["another scheme", "https://example.org", "isn't a FOLO code"],
    ["too long a code", INVITE + "x".repeat(MAX_CODE), "isn't a FOLO code"],
    ["another version", INVITE.replace("v=1", "v=2"), "another version"],
    ["another key's id", INVITE.replace(ID, "a".repeat(16)), "doesn't fit its key"],
    ["no secret", INVITE.replace("&s=", "&x="), "field s "],
    ["a short secret", INVITE.replace("&s=q6ur", "&s="), "field s "],
    ["a secret with spare bits set", INVITE.replace(SECRET, `${SECRET.slice(0, -1)}x`), "field s "],
    ["two secrets", `${INVITE}&s=${SECRET}`, "field s "],
    ["a path in an address", INVITE.replace(":8777,", "/evil,"), "field a "],
    ["a bad expiry", INVITE.replace("e=18", "e=x18"), "field e "],
    ["a control character in the name", INVITE.replace("n=", "n=%0A"), "field n "],
    ["a name that isn't UTF-8", INVITE.replace("n=", "n=%FF"), "field n "],
  ])("is refused with %s, without repeating it", (_, code, message) => {
    expect(() => parseCode(code)).toThrow(message);
    expect(() => parseCode(code)).not.toThrow("q6ur");
  });
});

describe("a connect code", () => {
  it("is read", () => {
    expect(parseCode(CONNECT)).toEqual({
      kind: "connect",
      controllerId: ID,
      name: "Den",
      addresses: ["tv.local:8777"],
      key: CLIENT_KEY,
    });
  });

  it.each([
    ["no key", CONNECT.replace("&k=", "&x="), "field k "],
    ["another kind of key", CONNECT.replace("folo_c_", "folo_x_"), "field k "],
    ["a short key", CONNECT.replace(KEY, "AAAA"), "field k "],
    ["a bad controller id", CONNECT.replace(ID, "nope"), "field f "],
  ])("is refused with %s, without repeating it", (_, code, message) => {
    expect(() => parseCode(code)).toThrow(message);
    expect(() => parseCode(code)).not.toThrow(KEY);
  });
});

it("takes a host and a port only as an address", () => {
  for (const good of ["tv.local:8777", "[fd00::1]:1", "host:0080", "[::ffff:192.168.1.5]:8777"]) {
    expect(isAddress(good), good).toBe(true);
  }
  for (const bad of ["host", "host:", "host:0", "host:+1", "host:65536", "::1:8777", "a b:1", "u@host:1", "[::1:1"]) {
    expect(isAddress(bad), bad).toBe(false);
  }
});

it("groups a node id in fours", () => {
  expect(fingerprint(ID)).toBe("awbf-mb6x-7xzn-qlxu");
});
