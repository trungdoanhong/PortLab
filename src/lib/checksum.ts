// Checksums matching crates/portlab-core/src/pipeline (append order documented in types.rs).
import type { Checksum, LineEnding, Payload } from "../api/types";
import { concatBytes, parseByFormat, type ParseResult } from "./bytes";

export function crc16Modbus(data: Uint8Array): number {
  let crc = 0xffff;
  for (const b of data) {
    crc ^= b;
    for (let i = 0; i < 8; i++) crc = crc & 1 ? (crc >>> 1) ^ 0xa001 : crc >>> 1;
  }
  return crc & 0xffff;
}

/** CRC-16/CCITT-FALSE */
export function crc16Ccitt(data: Uint8Array): number {
  let crc = 0xffff;
  for (const b of data) {
    crc ^= b << 8;
    for (let i = 0; i < 8; i++) crc = crc & 0x8000 ? ((crc << 1) ^ 0x1021) & 0xffff : (crc << 1) & 0xffff;
  }
  return crc;
}

let crcTable: Uint32Array | null = null;
export function crc32(data: Uint8Array): number {
  if (!crcTable) {
    crcTable = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      crcTable[n] = c >>> 0;
    }
  }
  let crc = 0xffffffff;
  for (const b of data) crc = crcTable[(crc ^ b) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

export function checksumBytes(kind: Checksum, data: Uint8Array): Uint8Array {
  switch (kind) {
    case "crc16Modbus": {
      const c = crc16Modbus(data);
      return Uint8Array.of(c & 0xff, c >>> 8);
    }
    case "crc16Ccitt": {
      const c = crc16Ccitt(data);
      return Uint8Array.of(c >>> 8, c & 0xff);
    }
    case "crc32": {
      const c = crc32(data);
      return Uint8Array.of(c & 0xff, (c >>> 8) & 0xff, (c >>> 16) & 0xff, c >>> 24);
    }
    case "xor8": {
      let x = 0;
      for (const b of data) x ^= b;
      return Uint8Array.of(x);
    }
    case "sum8": {
      let s = 0;
      for (const b of data) s = (s + b) & 0xff;
      return Uint8Array.of(s);
    }
    case "lrc": {
      let s = 0;
      for (const b of data) s = (s + b) & 0xff;
      return Uint8Array.of((0x100 - s) & 0xff);
    }
    default:
      return new Uint8Array(0);
  }
}

export function lineEndingBytes(le: LineEnding | undefined): Uint8Array {
  switch (le) {
    case "cr":
      return Uint8Array.of(0x0d);
    case "lf":
      return Uint8Array.of(0x0a);
    case "crlf":
      return Uint8Array.of(0x0d, 0x0a);
    default:
      return new Uint8Array(0);
  }
}

/** Full wire bytes for a payload: data, then checksum, then line ending. */
export function encodePayload(p: Payload): ParseResult {
  const r = parseByFormat(p.data, p.format ?? "ascii");
  if (!r.ok) return r;
  const sum = checksumBytes(p.checksum ?? "none", r.bytes);
  return { ok: true, bytes: concatBytes(r.bytes, sum, lineEndingBytes(p.lineEnding)) };
}
