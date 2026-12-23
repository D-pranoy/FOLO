import { createHash } from "node:crypto";

import { describe, expect, it } from "vitest";

import { encodeQr, qrPath, type Matrix } from "./qr";

const digest = (matrix: Matrix): string =>
  createHash("sha256")
    .update(matrix.map((row) => row.map((dark) => (dark ? 1 : 0)).join("")).join("\n"))
    .digest("hex");

describe("a QR code", () => {
  // Pinned from symbols that an independent decoder (jsQR) read back
  it.each([
    ["version 1", "FOLO", 21, "fd6ffb5128a8be9557d5b1a7fa502977fc13655fbc81a8aa3b0018ef349975d9"],
    ["several blocks", "x".repeat(230), 61, "99b4e60cf19fca2ff5194648f6b5693739a86e82d534b8e362c68bc3a005dc84"],
  ])("is drawn as before: %s", (_, text, size, hash) => {
    const matrix = encodeQr(text);
    expect(matrix.length).toBe(size);
    expect(digest(matrix)).toBe(hash);
  });

  it("holds the longest code, and no more than version 40 does", () => {
    expect(encodeQr("a".repeat(2048)).length).toBeLessThanOrEqual(177);
    expect(encodeQr("a".repeat(2953)).length).toBe(177);
    expect(() => encodeQr("a".repeat(2954))).toThrow("too long");
  });

  it("becomes a path inside a quiet zone", () => {
    expect(
      qrPath([
        [true, true],
        [false, true],
      ]),
    ).toEqual({ size: 10, path: "M4 4h2v1H4zM5 5h1v1H5z" });
  });
});
