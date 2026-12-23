// BLAKE2s-256 (RFC 7693), unkeyed, for the node id in a code
// (docs/specs/pairing-and-connect.md#identity). WebCrypto doesn't have it, and
// a page served over plain HTTP has no WebCrypto at all.

const IV = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

const SIGMA = [
  [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
  [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
  [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
  [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
  [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
  [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
  [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
  [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
  [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
  [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

const rotr = (x: number, n: number): number => (x >>> n) | (x << (32 - n));

export function blake2s256(data: Uint8Array): Uint8Array {
  const h = Uint32Array.from(IV);
  // The parameter block: a 32-byte digest, no key, fanout and depth 1
  h[0] = (h[0] as number) ^ 0x01010020;
  const block = new Uint8Array(64);
  const words = new DataView(block.buffer);
  const v = new Uint32Array(16);

  const mix = (a: number, b: number, c: number, d: number, x: number, y: number): void => {
    v[a] = (v[a] as number) + (v[b] as number) + x;
    v[d] = rotr((v[d] as number) ^ (v[a] as number), 16);
    v[c] = (v[c] as number) + (v[d] as number);
    v[b] = rotr((v[b] as number) ^ (v[c] as number), 12);
    v[a] = (v[a] as number) + (v[b] as number) + y;
    v[d] = rotr((v[d] as number) ^ (v[a] as number), 8);
    v[c] = (v[c] as number) + (v[d] as number);
    v[b] = rotr((v[b] as number) ^ (v[c] as number), 7);
  };

  // The last block, full or not, is compressed with the final flag
  const blocks = Math.max(1, Math.ceil(data.length / 64));
  for (let n = 0; n < blocks; n++) {
    block.fill(0);
    block.set(data.subarray(n * 64, n * 64 + 64));
    const last = n === blocks - 1;
    const count = last ? data.length : (n + 1) * 64;
    v.set(h);
    v.set(IV, 8);
    v[12] = (v[12] as number) ^ count;
    v[13] = (v[13] as number) ^ Math.floor(count / 0x100000000);
    if (last) v[14] = ~(v[14] as number);
    for (const s of SIGMA) {
      const m = (i: number): number => words.getUint32((s[i] as number) * 4, true);
      mix(0, 4, 8, 12, m(0), m(1));
      mix(1, 5, 9, 13, m(2), m(3));
      mix(2, 6, 10, 14, m(4), m(5));
      mix(3, 7, 11, 15, m(6), m(7));
      mix(0, 5, 10, 15, m(8), m(9));
      mix(1, 6, 11, 12, m(10), m(11));
      mix(2, 7, 8, 13, m(12), m(13));
      mix(3, 4, 9, 14, m(14), m(15));
    }
    for (let i = 0; i < 8; i++) h[i] = (h[i] as number) ^ (v[i] as number) ^ (v[i + 8] as number);
  }

  const digest = new Uint8Array(32);
  const out = new DataView(digest.buffer);
  h.forEach((word, i) => out.setUint32(i * 4, word, true));
  return digest;
}
