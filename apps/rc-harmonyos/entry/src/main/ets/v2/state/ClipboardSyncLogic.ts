const SHA256_K: ReadonlyArray<number> = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const PNG_HEADER: ReadonlyArray<number> = [
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
  0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
];

function rotr(x: number, n: number): number {
  return (x >>> n) | (x << (32 - n));
}

/** Pure TypeScript SHA-256 (FIPS 180-4) over a single prefix byte followed by payload bytes. */
export function sha256WithPrefix(prefixByte: number, data: Uint8Array): Uint8Array {
  const totalLen: number = data.length + 1;
  const padLen: number = ((56 - ((totalLen + 1) % 64)) + 64) % 64;
  const paddedLen: number = totalLen + 1 + padLen + 8;
  const blockCount: number = paddedLen / 64;

  let h0: number = 0x6a09e667;
  let h1: number = 0xbb67ae85;
  let h2: number = 0x3c6ef372;
  let h3: number = 0xa54ff53a;
  let h4: number = 0x510e527f;
  let h5: number = 0x9b05688c;
  let h6: number = 0x1f83d9ab;
  let h7: number = 0x5be0cd19;

  const w: Int32Array = new Int32Array(64);
  const block: Uint8Array = new Uint8Array(64);

  const bitLenHi: number = Math.floor(totalLen / 0x20000000) >>> 0;
  const bitLenLo: number = (totalLen << 3) >>> 0;

  for (let b = 0; b < blockCount; b++) {
    const baseOffset: number = b * 64;
    for (let i = 0; i < 64; i++) {
      const pos: number = baseOffset + i;
      if (pos === 0) {
        block[i] = prefixByte & 0xff;
      } else if (pos < totalLen) {
        block[i] = data[pos - 1];
      } else if (pos === totalLen) {
        block[i] = 0x80;
      } else if (pos >= paddedLen - 8) {
        const shiftIdx: number = pos - (paddedLen - 8);
        if (shiftIdx < 4) {
          block[i] = (bitLenHi >>> ((3 - shiftIdx) * 8)) & 0xff;
        } else {
          block[i] = (bitLenLo >>> ((7 - shiftIdx) * 8)) & 0xff;
        }
      } else {
        block[i] = 0;
      }
    }

    for (let i = 0; i < 16; i++) {
      const o: number = i * 4;
      w[i] = ((block[o] << 24) | (block[o + 1] << 16) | (block[o + 2] << 8) | block[o + 3]) | 0;
    }
    for (let i = 16; i < 64; i++) {
      const s0: number = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3);
      const s1: number = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
    }

    let a: number = h0;
    let bv: number = h1;
    let c: number = h2;
    let d: number = h3;
    let e: number = h4;
    let f: number = h5;
    let g: number = h6;
    let h: number = h7;

    for (let i = 0; i < 64; i++) {
      const s1: number = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      const ch: number = (e & f) ^ (~e & g);
      const temp1: number = (h + s1 + ch + SHA256_K[i] + w[i]) | 0;
      const s0: number = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      const maj: number = (a & bv) ^ (a & c) ^ (bv & c);
      const temp2: number = (s0 + maj) | 0;

      h = g;
      g = f;
      f = e;
      e = (d + temp1) | 0;
      d = c;
      c = bv;
      bv = a;
      a = (temp1 + temp2) | 0;
    }

    h0 = (h0 + a) | 0;
    h1 = (h1 + bv) | 0;
    h2 = (h2 + c) | 0;
    h3 = (h3 + d) | 0;
    h4 = (h4 + e) | 0;
    h5 = (h5 + f) | 0;
    h6 = (h6 + g) | 0;
    h7 = (h7 + h) | 0;
  }

  const out: Uint8Array = new Uint8Array(32);
  const words: number[] = [h0, h1, h2, h3, h4, h5, h6, h7];
  for (let i = 0; i < 8; i++) {
    const word: number = words[i];
    out[i * 4] = (word >>> 24) & 0xff;
    out[i * 4 + 1] = (word >>> 16) & 0xff;
    out[i * 4 + 2] = (word >>> 8) & 0xff;
    out[i * 4 + 3] = word & 0xff;
  }
  return out;
}

/** Strict UTF-8 decoder: returns null on any malformed sequence, overlong form, or surrogate. */
export function decodeUtf8Strict(bytes: Uint8Array): string | null {
  const parts: string[] = [];
  let i: number = 0;
  const len: number = bytes.length;
  while (i < len) {
    const b0: number = bytes[i];
    if (b0 < 0x80) {
      parts.push(String.fromCharCode(b0));
      i += 1;
    } else if ((b0 & 0xe0) === 0xc0) {
      if (i + 1 >= len) {
        return null;
      }
      const b1: number = bytes[i + 1];
      if ((b1 & 0xc0) !== 0x80) {
        return null;
      }
      const cp: number = ((b0 & 0x1f) << 6) | (b1 & 0x3f);
      if (cp < 0x80) {
        return null;
      }
      parts.push(String.fromCharCode(cp));
      i += 2;
    } else if ((b0 & 0xf0) === 0xe0) {
      if (i + 2 >= len) {
        return null;
      }
      const b1: number = bytes[i + 1];
      const b2: number = bytes[i + 2];
      if ((b1 & 0xc0) !== 0x80 || (b2 & 0xc0) !== 0x80) {
        return null;
      }
      const cp: number = ((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f);
      if (cp < 0x800 || (cp >= 0xd800 && cp <= 0xdfff)) {
        return null;
      }
      parts.push(String.fromCharCode(cp));
      i += 3;
    } else if ((b0 & 0xf8) === 0xf0) {
      if (i + 3 >= len) {
        return null;
      }
      const b1: number = bytes[i + 1];
      const b2: number = bytes[i + 2];
      const b3: number = bytes[i + 3];
      if ((b1 & 0xc0) !== 0x80 || (b2 & 0xc0) !== 0x80 || (b3 & 0xc0) !== 0x80) {
        return null;
      }
      const cp: number = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
      if (cp < 0x10000 || cp > 0x10ffff) {
        return null;
      }
      const offset: number = cp - 0x10000;
      parts.push(String.fromCharCode(0xd800 + (offset >> 10), 0xdc00 + (offset & 0x3ff)));
      i += 4;
    } else {
      return null;
    }
  }
  return parts.join('');
}

/** Pure TypeScript UTF-8 encoder. */
export function encodeUtf8(text: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < text.length; i++) {
    let cp: number = text.charCodeAt(i);
    if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < text.length) {
      const low: number = text.charCodeAt(i + 1);
      if (low >= 0xdc00 && low <= 0xdfff) {
        cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
        i += 1;
      }
    }
    if (cp < 0x80) {
      out.push(cp);
    } else if (cp < 0x800) {
      out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    } else if (cp < 0x10000) {
      out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    } else {
      out.push(
        0xf0 | (cp >> 18),
        0x80 | ((cp >> 12) & 0x3f),
        0x80 | ((cp >> 6) & 0x3f),
        0x80 | (cp & 0x3f),
      );
    }
  }
  return new Uint8Array(out);
}

function bytesEqual(a: Uint8Array | null, b: Uint8Array | null): boolean {
  if (a === b) {
    return true;
  }
  if (a === null || b === null || a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) {
      return false;
    }
  }
  return true;
}

export class ClipboardPayload {
  static readonly TEXT: number = 1;
  static readonly PNG: number = 2;
  static readonly MAX_TEXT: number = 256 * 1024;
  static readonly MAX_PNG: number = 16 * 1024 * 1024;
  static readonly MAX_PIXELS: number = 9_000_000;

  readonly format: number;
  readonly bytes: Uint8Array;
  readonly text: string | null;
  readonly digest: Uint8Array;

  private constructor(format: number, bytes: Uint8Array, text: string | null) {
    this.format = format;
    this.bytes = bytes;
    this.text = text;
    this.digest = sha256WithPrefix(format, bytes);
  }

  static decode(format: number, bytes: Uint8Array): ClipboardPayload | null {
    if (format === ClipboardPayload.TEXT) {
      if (bytes.length < 1 || bytes.length > ClipboardPayload.MAX_TEXT) {
        return null;
      }
      const text: string | null = decodeUtf8Strict(bytes);
      if (text === null) {
        return null;
      }
      return new ClipboardPayload(ClipboardPayload.TEXT, bytes, text);
    }
    if (format === ClipboardPayload.PNG) {
      if (bytes.length < 33 || bytes.length > ClipboardPayload.MAX_PNG) {
        return null;
      }
      for (let i = 0; i < PNG_HEADER.length; i++) {
        if (bytes[i] !== PNG_HEADER[i]) {
          return null;
        }
      }
      const w: number = (bytes[16] << 24) | (bytes[17] << 16) | (bytes[18] << 8) | bytes[19];
      const h: number = (bytes[20] << 24) | (bytes[21] << 16) | (bytes[22] << 8) | bytes[23];
      if (w <= 0 || h <= 0 || w * h > ClipboardPayload.MAX_PIXELS) {
        return null;
      }
      return new ClipboardPayload(ClipboardPayload.PNG, bytes, null);
    }
    return null;
  }
}

export class ClipboardSyncLogic {
  private lastLocal: Uint8Array | null = null;
  private lastRemote: Uint8Array | null = null;
  private _pendingRemote: ClipboardPayload | null = null;
  private _enabled: boolean = true;

  get pendingRemote(): ClipboardPayload | null {
    return this._pendingRemote;
  }

  get enabled(): boolean {
    return this._enabled;
  }

  set enabled(value: boolean) {
    if (this._enabled !== value) {
      this.reset();
    }
    this._enabled = value;
  }

  reset(): void {
    this.lastLocal = null;
    this.lastRemote = null;
    this._pendingRemote = null;
  }

  outgoing(payload: ClipboardPayload, manual: boolean): boolean {
    if (
      !manual &&
      (!this._enabled || bytesEqual(payload.digest, this.lastRemote) || bytesEqual(payload.digest, this.lastLocal))
    ) {
      return false;
    }
    this.lastLocal = payload.digest;
    this.lastRemote = null;
    return true;
  }

  receive(payload: ClipboardPayload): void {
    if (this._enabled) {
      this._pendingRemote = bytesEqual(payload.digest, this.lastRemote) ? null : payload;
    }
  }

  applied(payload: ClipboardPayload): void {
    this.lastRemote = payload.digest;
    this.lastLocal = null;
    this.discard(payload);
  }

  discard(payload: ClipboardPayload): void {
    if (this._pendingRemote === payload) {
      this._pendingRemote = null;
    }
  }
}
