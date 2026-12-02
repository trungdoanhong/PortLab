// Byte <-> text helpers shared by the log view, send bar and the mock backend.

const HEX: string[] = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, "0").toUpperCase());

export function byteHex(b: number): string {
  return HEX[b & 0xff];
}

/** "01 03 0A" */
export function toHex(bytes: Uint8Array, sep = " "): string {
  let s = "";
  for (let i = 0; i < bytes.length; i++) {
    if (i) s += sep;
    s += HEX[bytes[i]];
  }
  return s;
}

/** "{ 0x01, 0x03, 0x0A }" — wraps every 16 bytes. */
export function toCArray(bytes: Uint8Array): string {
  if (bytes.length === 0) return "{ }";
  const items = Array.from(bytes, (b) => "0x" + HEX[b]);
  if (items.length <= 16) return `{ ${items.join(", ")} }`;
  const lines: string[] = [];
  for (let i = 0; i < items.length; i += 16) lines.push("  " + items.slice(i, i + 16).join(", "));
  return `{\n${lines.join(",\n")}\n}`;
}

export interface AsciiToken {
  text: string;
  /** true = escaped non-printable (rendered dimmer). */
  esc: boolean;
}

const NAMED_ESC: Record<number, string> = { 0x00: "\\0", 0x09: "\\t", 0x0a: "\\n", 0x0d: "\\r" };

/** Length of a valid UTF-8 sequence starting at i, or 0. */
function utf8Len(b: Uint8Array, i: number, end: number): number {
  const c = b[i];
  let n = 0;
  if (c >= 0xc2 && c <= 0xdf) n = 2;
  else if (c >= 0xe0 && c <= 0xef) n = 3;
  else if (c >= 0xf0 && c <= 0xf4) n = 4;
  else return 0;
  if (i + n > end) return 0;
  for (let k = 1; k < n; k++) if ((b[i + k] & 0xc0) !== 0x80) return 0;
  const c1 = b[i + 1];
  if (c === 0xe0 && c1 < 0xa0) return 0; // overlong
  if (c === 0xed && c1 >= 0xa0) return 0; // surrogates
  if (c === 0xf0 && c1 < 0x90) return 0; // overlong
  if (c === 0xf4 && c1 >= 0x90) return 0; // > U+10FFFF
  return n;
}

function decodeUtf8(b: Uint8Array, i: number, n: number): string {
  let cp: number;
  if (n === 2) cp = ((b[i] & 0x1f) << 6) | (b[i + 1] & 0x3f);
  else if (n === 3) cp = ((b[i] & 0x0f) << 12) | ((b[i + 1] & 0x3f) << 6) | (b[i + 2] & 0x3f);
  else cp = ((b[i] & 0x07) << 18) | ((b[i + 1] & 0x3f) << 12) | ((b[i + 2] & 0x3f) << 6) | (b[i + 3] & 0x3f);
  return String.fromCodePoint(cp);
}

/**
 * Split bytes into printable text runs and escaped tokens (`\r`, `\n`, `\t`, `\0`, `\xNN`).
 * Valid UTF-8 sequences are decoded as text; everything else is escaped.
 */
export function asciiTokens(bytes: Uint8Array, start = 0, end = bytes.length): AsciiToken[] {
  const out: AsciiToken[] = [];
  let text = "";
  const flush = () => {
    if (text) {
      out.push({ text, esc: false });
      text = "";
    }
  };
  let i = start;
  while (i < end) {
    const c = bytes[i];
    if (c >= 0x20 && c < 0x7f) {
      text += String.fromCharCode(c);
      i++;
      continue;
    }
    if (c >= 0x80) {
      const n = utf8Len(bytes, i, end);
      if (n) {
        text += decodeUtf8(bytes, i, n);
        i += n;
        continue;
      }
    }
    flush();
    out.push({ text: NAMED_ESC[c] ?? "\\x" + HEX[c], esc: true });
    i++;
  }
  flush();
  return out;
}

/** Single-line display text with non-printables escaped (used for copy and search). */
export function bytesToText(bytes: Uint8Array): string {
  let s = "";
  for (const t of asciiTokens(bytes)) s += t.text;
  return s;
}

// ── parsing user input ──

export type ParseError =
  | { code: "invalidChar"; pos: number; char: string }
  | { code: "oddDigits" }
  | { code: "badEscape"; pos: number; char: string }
  | { code: "badHexEscape"; pos: number }
  | { code: "badUnicodeEscape"; pos: number }
  | { code: "trailingBackslash"; pos: number };

export type ParseResult = { ok: true; bytes: Uint8Array } | { ok: false; error: ParseError };

const utf8 = new TextEncoder();

function isHexDigit(ch: string): boolean {
  return /^[0-9a-fA-F]$/.test(ch);
}

/** "01 03 0A ff" / "01030AFF" / "0x01,0x03" — whitespace, commas and 0x prefixes ignored. */
export function parseHex(input: string): ParseResult {
  let digits = "";
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r" || ch === ",") continue;
    if (ch === "0" && (input[i + 1] === "x" || input[i + 1] === "X")) {
      i++;
      continue;
    }
    if (!isHexDigit(ch)) return { ok: false, error: { code: "invalidChar", pos: i, char: ch } };
    digits += ch;
  }
  if (digits.length % 2) return { ok: false, error: { code: "oddDigits" } };
  const out = new Uint8Array(digits.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(digits.substr(i * 2, 2), 16);
  return { ok: true, bytes: out };
}

/** Text with escapes: \r \n \t \\ \0 \xNN \uNNNN. */
export function parseEscaped(input: string): ParseResult {
  const parts: number[] = [];
  let lit = "";
  const flushLit = () => {
    if (lit) {
      for (const b of utf8.encode(lit)) parts.push(b);
      lit = "";
    }
  };
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (ch !== "\\") {
      lit += ch;
      continue;
    }
    if (i + 1 >= input.length) return { ok: false, error: { code: "trailingBackslash", pos: i } };
    const e = input[i + 1];
    switch (e) {
      case "r":
        lit += "\r";
        i++;
        break;
      case "n":
        lit += "\n";
        i++;
        break;
      case "t":
        lit += "\t";
        i++;
        break;
      case "0":
        lit += "\0";
        i++;
        break;
      case "\\":
        lit += "\\";
        i++;
        break;
      case "x": {
        const h = input.substr(i + 2, 2);
        if (h.length < 2 || !isHexDigit(h[0]) || !isHexDigit(h[1]))
          return { ok: false, error: { code: "badHexEscape", pos: i } };
        flushLit();
        parts.push(parseInt(h, 16));
        i += 3;
        break;
      }
      case "u": {
        const h = input.substr(i + 2, 4);
        if (!/^[0-9a-fA-F]{4}$/.test(h)) return { ok: false, error: { code: "badUnicodeEscape", pos: i } };
        lit += String.fromCharCode(parseInt(h, 16));
        i += 5;
        break;
      }
      default:
        return { ok: false, error: { code: "badEscape", pos: i, char: e } };
    }
  }
  flushLit();
  return { ok: true, bytes: Uint8Array.from(parts) };
}

export function parseByFormat(input: string, format: "ascii" | "hex" | "escaped"): ParseResult {
  if (format === "hex") return parseHex(input);
  if (format === "escaped") return parseEscaped(input);
  return { ok: true, bytes: utf8.encode(input) };
}

export function concatBytes(...parts: Uint8Array[]): Uint8Array {
  let n = 0;
  for (const p of parts) n += p.length;
  const out = new Uint8Array(n);
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

export function textBytes(s: string): Uint8Array {
  return utf8.encode(s);
}
