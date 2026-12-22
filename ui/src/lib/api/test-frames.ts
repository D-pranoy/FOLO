// Frames as the node sends them on the live channel, for the tests.

const header = (size: number, magic: string): DataView => {
  const view = new DataView(new ArrayBuffer(size));
  [...magic].forEach((c, i) => view.setUint8(i, c.charCodeAt(0)));
  view.setUint8(4, 1);
  return view;
};

export function signalFrame(index: number, values: readonly number[], sequence = 0): ArrayBuffer {
  const view = header(24 + 4 * values.length, "FOLG");
  view.setUint16(6, index, true);
  view.setUint16(8, values.length, true);
  view.setUint32(12, sequence, true);
  view.setBigUint64(16, 1234n, true);
  values.forEach((v, i) => view.setFloat32(24 + 4 * i, v, true));
  return view.buffer as ArrayBuffer;
}

export function surfaceFrame(
  index: number,
  width: number,
  height: number,
  format: "rgb8" | "rgb16" | "rgbf32",
  pixels: readonly number[],
): ArrayBuffer {
  const bytes = { rgb8: 1, rgb16: 2, rgbf32: 4 }[format];
  const view = header(28 + bytes * pixels.length, "FOLS");
  view.setUint8(5, { rgb8: 1, rgb16: 2, rgbf32: 3 }[format]);
  view.setUint8(6, 2);
  view.setUint16(8, index, true);
  view.setUint16(10, width, true);
  view.setUint16(12, height, true);
  pixels.forEach((v, i) => {
    if (format === "rgb8") view.setUint8(28 + i, v);
    else if (format === "rgb16") view.setUint16(28 + 2 * i, v, true);
    else view.setFloat32(28 + 4 * i, v, true);
  });
  return view.buffer as ArrayBuffer;
}
