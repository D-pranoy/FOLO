// The binary frames of the live channel: surface frames (FOLS) and signal
// frames (FOLG), little-endian, without the source link's type byte
// (docs/specs/source-link.md#surface-frames). The node sends them without LZ4.

export interface SurfaceFrame {
  kind: "surface";
  index: number;
  width: number;
  height: number;
  format: "rgb8" | "rgb16" | "rgbf32";
  sequence: number;
  /** Microseconds, the sender's monotonic clock. */
  timestamp: number;
  /** Red, green, blue of each cell, row-major: 0-255, 0-65535 or floats by `format`. */
  pixels: Uint8Array | Uint16Array | Float32Array;
}

export interface SignalFrame {
  kind: "signal";
  index: number;
  sequence: number;
  timestamp: number;
  values: Float32Array;
}

export type Frame = SurfaceFrame | SignalFrame;

const SURFACE_HEADER = 28;
const SIGNAL_HEADER = 24;
const FORMATS = [
  { name: "rgb8", bytes: 1 },
  { name: "rgb16", bytes: 2 },
  { name: "rgbf32", bytes: 4 },
] as const;
const LZ4 = 1;

/** A frame, or `null` for anything that isn't a whole, readable one. */
export function decodeFrame(data: ArrayBuffer): Frame | null {
  if (data.byteLength < SIGNAL_HEADER) return null;
  const view = new DataView(data);
  const magic = String.fromCharCode(view.getUint8(0), view.getUint8(1), view.getUint8(2), view.getUint8(3));
  if (view.getUint8(4) !== 1) return null;
  if (magic === "FOLG") return decodeSignal(view);
  if (magic === "FOLS") return decodeSurface(view);
  return null;
}

const timestampAt = (view: DataView, offset: number): number => Number(view.getBigUint64(offset, true));

function decodeSignal(view: DataView): SignalFrame | null {
  const count = view.getUint16(8, true);
  if (view.byteLength < SIGNAL_HEADER + 4 * count) return null;
  const values = new Float32Array(count);
  for (let i = 0; i < count; i++) values[i] = view.getFloat32(SIGNAL_HEADER + 4 * i, true);
  return {
    kind: "signal",
    index: view.getUint16(6, true),
    sequence: view.getUint32(12, true),
    timestamp: timestampAt(view, 16),
    values,
  };
}

function decodeSurface(view: DataView): SurfaceFrame | null {
  if (view.byteLength < SURFACE_HEADER) return null;
  const format = FORMATS[view.getUint8(5) - 1];
  if (!format || view.getUint8(6) & LZ4) return null;
  const width = view.getUint16(10, true);
  const height = view.getUint16(12, true);
  const count = width * height * 3;
  if (view.byteLength < SURFACE_HEADER + count * format.bytes) return null;
  let pixels: SurfaceFrame["pixels"];
  if (format.name === "rgb8") {
    pixels = new Uint8Array(view.buffer, view.byteOffset + SURFACE_HEADER, count);
  } else if (format.name === "rgb16") {
    pixels = new Uint16Array(count);
    for (let i = 0; i < count; i++) pixels[i] = view.getUint16(SURFACE_HEADER + 2 * i, true);
  } else {
    pixels = new Float32Array(count);
    for (let i = 0; i < count; i++) pixels[i] = view.getFloat32(SURFACE_HEADER + 4 * i, true);
  }
  return {
    kind: "surface",
    index: view.getUint16(8, true),
    width,
    height,
    format: format.name,
    sequence: view.getUint32(16, true),
    timestamp: timestampAt(view, 20),
    pixels,
  };
}
