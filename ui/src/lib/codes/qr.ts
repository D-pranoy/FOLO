// A QR code (ISO/IEC 18004) of a FOLO code: byte mode, error correction level
// M, and level L for a text too long for M. Versions 1 to 40.

export type Level = "L" | "M";

/** `true` is a dark module; square, without the quiet zone. */
export type Matrix = boolean[][];

// Per version 1–40: error correction codewords per block, and blocks
const ECC_PER_BLOCK: Record<Level, readonly number[]> = {
  L: [
    7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30,
    30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
  ],
  M: [
    10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28,
    28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
  ],
};
const BLOCKS: Record<Level, readonly number[]> = {
  L: [
    1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19,
    20, 21, 22, 24, 25,
  ],
  M: [
    1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33,
    35, 37, 38, 40, 43, 45, 47, 49,
  ],
};
// The level's two bits in the format information
const LEVEL_BITS: Record<Level, number> = { L: 1, M: 0 };

/** Modules that hold data or error correction, in bits. */
function rawBits(version: number): number {
  let bits = (16 * version + 128) * version + 64;
  if (version >= 2) {
    const aligned = Math.floor(version / 7) + 2;
    bits -= (25 * aligned - 10) * aligned - 55;
    if (version >= 7) bits -= 36;
  }
  return bits;
}

const dataCodewords = (version: number, level: Level): number =>
  Math.floor(rawBits(version) / 8) -
  (ECC_PER_BLOCK[level][version - 1] as number) * (BLOCKS[level][version - 1] as number);

/** Multiplication in GF(2^8) modulo x^8 + x^4 + x^3 + x^2 + 1. */
function multiply(x: number, y: number): number {
  let z = 0;
  for (let i = 7; i >= 0; i--) {
    z = ((z << 1) ^ ((z >>> 7) * 0x11d)) & 0xff;
    z ^= ((y >>> i) & 1) * x;
  }
  return z;
}

/** The Reed–Solomon generator polynomial of a degree, without its leading 1. */
function generator(degree: number): number[] {
  const result = new Array<number>(degree).fill(0);
  result[degree - 1] = 1;
  let root = 1;
  for (let i = 0; i < degree; i++) {
    for (let j = 0; j < degree; j++) {
      result[j] = multiply(result[j] as number, root) ^ (result[j + 1] ?? 0);
    }
    root = multiply(root, 2);
  }
  return result;
}

function remainder(data: readonly number[], divisor: readonly number[]): number[] {
  const result = new Array<number>(divisor.length).fill(0);
  for (const byte of data) {
    const factor = byte ^ (result.shift() as number);
    result.push(0);
    divisor.forEach((coefficient, i) => (result[i] = (result[i] as number) ^ multiply(coefficient, factor)));
  }
  return result;
}

/** The data codewords: byte mode, the length, the bytes and the padding. */
function codewords(bytes: Uint8Array, version: number, level: Level): number[] {
  const bits: number[] = [];
  const push = (value: number, length: number): void => {
    for (let i = length - 1; i >= 0; i--) bits.push((value >>> i) & 1);
  };
  const capacity = dataCodewords(version, level) * 8;
  push(0b0100, 4);
  push(bytes.length, version < 10 ? 8 : 16);
  for (const byte of bytes) push(byte, 8);
  push(0, Math.min(4, capacity - bits.length));
  push(0, (8 - (bits.length % 8)) % 8);
  for (let pad = 0xec; bits.length < capacity; pad ^= 0xec ^ 0x11) push(pad, 8);
  return Array.from({ length: capacity / 8 }, (_, i) => bits.slice(i * 8, i * 8 + 8).reduce((n, b) => (n << 1) | b, 0));
}

/** Splits into blocks, adds each one's error correction and interleaves them. */
function interleave(data: readonly number[], version: number, level: Level): number[] {
  const count = BLOCKS[level][version - 1] as number;
  const eccLength = ECC_PER_BLOCK[level][version - 1] as number;
  const total = Math.floor(rawBits(version) / 8);
  const short = count - (total % count);
  const shortData = Math.floor(total / count) - eccLength;
  const divisor = generator(eccLength);
  const blocks: number[][] = [];
  const eccs: number[][] = [];
  for (let i = 0, start = 0; i < count; i++) {
    const block = data.slice(start, (start += shortData + (i < short ? 0 : 1)));
    blocks.push(block);
    eccs.push(remainder(block, divisor));
  }
  const result: number[] = [];
  for (let i = 0; i <= shortData; i++) {
    for (const block of blocks) if (i < block.length) result.push(block[i] as number);
  }
  for (let i = 0; i < eccLength; i++) {
    for (const ecc of eccs) result.push(ecc[i] as number);
  }
  return result;
}

function alignmentPositions(version: number): number[] {
  if (version === 1) return [];
  const count = Math.floor(version / 7) + 2;
  const step = version === 32 ? 26 : Math.ceil((version * 4 + 4) / (count * 2 - 2)) * 2;
  const result = [6];
  for (let at = version * 4 + 10; result.length < count; at -= step) result.splice(1, 0, at);
  return result;
}

const MASKS: readonly ((x: number, y: number) => boolean)[] = [
  (x, y) => (x + y) % 2 === 0,
  (_, y) => y % 2 === 0,
  (x) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

const at = (matrix: Matrix, y: number): boolean[] => matrix[y] as boolean[];

/** How hard a masked symbol is to read, by the standard's four rules. */
function penalty(modules: Matrix): number {
  const size = modules.length;
  let score = 0;
  let dark = 0;
  const lines = [...modules, ...modules.map((_, x) => modules.map((row) => row[x] as boolean))];
  for (const line of lines) {
    let run = 0;
    for (let i = 0; i < size; i++) {
      run = i > 0 && line[i] === line[i - 1] ? run + 1 : 1;
      if (run === 5) score += 3;
      else if (run > 5) score++;
    }
    // A finder-like pattern with four light modules on either side
    const text = `0000${line.map((m) => (m ? "1" : "0")).join("")}0000`;
    for (let i = 0; i + 11 <= text.length; i++) {
      const part = text.slice(i, i + 11);
      if (part === "00001011101" || part === "10111010000") score += 40;
    }
  }
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const m = at(modules, y)[x] as boolean;
      if (m) dark++;
      if (x && y && m === at(modules, y)[x - 1] && m === at(modules, y - 1)[x] && m === at(modules, y - 1)[x - 1])
        score += 3;
    }
  }
  return score + Math.floor(Math.abs((dark * 20) / (size * size) - 10)) * 10;
}

function draw(data: readonly number[], version: number, level: Level): Matrix {
  const size = version * 4 + 17;
  const modules: Matrix = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const fixed: boolean[][] = modules.map((row) => [...row]);
  const set = (x: number, y: number, dark: boolean): void => {
    at(modules, y)[x] = dark;
    at(fixed, y)[x] = true;
  };

  // Timing, finders with their separators, alignment patterns
  for (let i = 0; i < size; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  for (const [cx, cy] of [
    [3, 3],
    [size - 4, 3],
    [3, size - 4],
  ] as const) {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const [x, y] = [cx + dx, cy + dy];
        const ring = Math.max(Math.abs(dx), Math.abs(dy));
        if (x >= 0 && x < size && y >= 0 && y < size) set(x, y, ring !== 2 && ring !== 4);
      }
    }
  }
  const positions = alignmentPositions(version);
  const last = positions.length - 1;
  positions.forEach((cx, i) => {
    positions.forEach((cy, j) => {
      // Not where the finders are
      if ((i === 0 && j === 0) || (i === 0 && j === last) || (i === last && j === 0)) return;
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) set(cx + dx, cy + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }
    });
  });

  // Format information, twice; written again for each mask that is tried
  const format = (mask: number): void => {
    const value = (LEVEL_BITS[level] << 3) | mask;
    let rem = value;
    for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
    const bits = ((value << 10) | rem) ^ 0x5412;
    const bit = (i: number): boolean => ((bits >>> i) & 1) === 1;
    for (let i = 0; i <= 5; i++) set(8, i, bit(i));
    set(8, 7, bit(6));
    set(8, 8, bit(7));
    set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) set(size - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) set(8, size - 15 + i, bit(i));
    set(8, size - 8, true);
  };
  format(0);

  if (version >= 7) {
    let rem = version;
    for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
    const bits = (version << 12) | rem;
    for (let i = 0; i < 18; i++) {
      const dark = ((bits >>> i) & 1) === 1;
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      set(a, b, dark);
      set(b, a, dark);
    }
  }

  // The data, in two-module columns from the right, up and down in turn
  let i = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < size; step++) {
      for (const x of [right, right - 1]) {
        const upward = ((right + 1) & 2) === 0;
        const y = upward ? size - 1 - step : step;
        if (!at(fixed, y)[x] && i < data.length * 8) {
          at(modules, y)[x] = (((data[i >>> 3] as number) >>> (7 - (i & 7))) & 1) === 1;
          i++;
        }
      }
    }
  }

  const masked = (mask: number): Matrix => {
    format(mask);
    const flips = MASKS[mask] as (x: number, y: number) => boolean;
    return modules.map((row, y) => row.map((m, x) => (!at(fixed, y)[x] && flips(x, y) ? !m : m)));
  };
  let best = masked(0);
  let score = penalty(best);
  for (let mask = 1; mask < 8; mask++) {
    const tried = masked(mask);
    const its = penalty(tried);
    if (its < score) [best, score] = [tried, its];
  }
  return best;
}

/** The smallest QR code that holds `text`. */
export function encodeQr(text: string): Matrix {
  const bytes = new TextEncoder().encode(text);
  for (const level of ["M", "L"] as const) {
    for (let version = 1; version <= 40; version++) {
      const header = version < 10 ? 12 : 20;
      if (header + bytes.length * 8 <= dataCodewords(version, level) * 8) {
        return draw(interleave(codewords(bytes, version, level), version, level), version, level);
      }
    }
  }
  throw new Error("the text is too long for a QR code");
}

/** The dark modules as one SVG path, in module units, inside a quiet zone. */
export function qrPath(matrix: Matrix, quiet = 4): { size: number; path: string } {
  let path = "";
  matrix.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      if (!row[x]) continue;
      let end = x + 1;
      while (row[end]) end++;
      path += `M${x + quiet} ${y + quiet}h${end - x}v1H${x + quiet}z`;
      x = end;
    }
  });
  return { size: matrix.length + quiet * 2, path };
}
