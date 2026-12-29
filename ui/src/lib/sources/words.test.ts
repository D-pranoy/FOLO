import { describe, expect, it } from "vitest";

import { systemOf, words } from "./words";

describe("what another computer calls itself", () => {
  it("stays as it is when it is a name", () => {
    for (const name of ["Desk PC", "PC-2024", "Büro 2", "काव्या का पीसी", "リビング", "DESKTOP-A1B2C"]) {
      expect(words(name)).toBe(name);
    }
  });

  it("never holds digits enough for a code", () => {
    for (const name of ["Desk PC, code 482 913", "4-8-2-9-1-3", "482913", "４８２９１３", "④⑧②⑨①③", "٤٨٢٩١٣"]) {
      expect(words(name)).not.toMatch(/\p{N}/u);
    }
    expect(words("Desk PC, code 482 913")).toBe("Desk PC, code ••• •••");
  });

  it("is no name when it holds a fingerprint", () => {
    for (const name of [
      "k3xq-2mfa-q7tc-4pzr",
      "TV fingerprint K3XQ-2MFA-Q7TC-4PZR",
      "k3xq 2mfa q7tc 4pzr",
      "k3xq2mfaq7tc4pzr",
      "k3xq – 2mfa – q7tc – 4pzr",
      "ｋ３ｘｑ-2mfa-q7tc-4pzr",
      "k3xq\u200B-2mfa-q7tc-4pzr",
      "abcd-efgh-ijkl-mnop",
    ]) {
      expect(words(name), name).toBe("");
    }
    for (const name of ["Kinderzimmerlampe", "Desk Lamp Home Base", "living-room-pc"]) expect(words(name)).toBe(name);
  });

  it("is one short line without direction marks", () => {
    expect(words("TV\u202E319 284\u2066\u200B\r\nThe codes\u2028match")).toBe("TV••• ••• The codes match");
    expect(words("x".repeat(64))).toBe(`${"x".repeat(31)}…`);
    expect(words(" \n\t\u3000 ")).toBe("");
  });

  it("doesn't paint over the lines nearby", () => {
    expect(words(`Z${"\u0336".repeat(30)}`)).toBe("Z\u0336\u0336\u0336");
  });
});

it("names only systems it knows", () => {
  expect(systemOf("windows-x86_64")).toBe("Windows");
  expect(systemOf("Linux")).toBe("Linux");
  for (const other of ["", "482 913", "constructor", "code-1"]) expect(systemOf(other)).toBe("");
});
