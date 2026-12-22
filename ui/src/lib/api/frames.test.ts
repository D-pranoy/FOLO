import { describe, expect, it } from "vitest";

import { decodeFrame } from "./frames";
import { signalFrame, surfaceFrame } from "./test-frames";

describe("binary frames", () => {
  it("reads a signal frame", () => {
    const frame = decodeFrame(signalFrame(3, [-120, -6.5, 0], 9));
    expect(frame).toMatchObject({ kind: "signal", index: 3, sequence: 9, timestamp: 1234 });
    expect(frame?.kind === "signal" && Array.from(frame.values)).toEqual([-120, -6.5, 0]);
  });

  it("reads a surface frame in each pixel format", () => {
    for (const [format, pixels] of [
      ["rgb8", [0, 128, 255, 1, 2, 3]],
      ["rgb16", [0, 32768, 65535, 1, 2, 3]],
      ["rgbf32", [0, 127.5, 255, 1, 2, 3]],
    ] as const) {
      const frame = decodeFrame(surfaceFrame(7, 2, 1, format, pixels));
      expect(frame).toMatchObject({ kind: "surface", index: 7, width: 2, height: 1, format });
      expect(frame?.kind === "surface" && Array.from(frame.pixels)).toEqual(pixels);
    }
  });

  it("refuses what it can't read", () => {
    const whole = surfaceFrame(0, 2, 1, "rgb8", [1, 2, 3, 4, 5, 6]);
    expect(decodeFrame(whole.slice(0, whole.byteLength - 1))).toBeNull();
    expect(decodeFrame(whole.slice(0, 10))).toBeNull();
    const compressed = new Uint8Array(whole.slice(0));
    compressed[6] = 1;
    expect(decodeFrame(compressed.buffer)).toBeNull();
    const other = new Uint8Array(whole.slice(0));
    other[0] = 0;
    expect(decodeFrame(other.buffer)).toBeNull();
    const version = new Uint8Array(signalFrame(0, [1]));
    version[4] = 2;
    expect(decodeFrame(version.buffer)).toBeNull();
    expect(decodeFrame(signalFrame(0, [1, 2]).slice(0, 28))).toBeNull();
  });
});
