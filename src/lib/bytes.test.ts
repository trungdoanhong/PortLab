// @vitest-environment node
import { describe, expect, it } from "vitest";
import { asciiTokens, bytesToText, parseEscaped, parseHex, toCArray, toHex } from "./bytes";
import { checksumBytes, crc16Ccitt, crc16Modbus, crc32, encodePayload } from "./checksum";

const b = (...xs: number[]) => Uint8Array.from(xs);
const s = (str: string) => new TextEncoder().encode(str);

describe("hex rendering", () => {
  it("formats bytes as uppercase pairs", () => {
    expect(toHex(b(1, 3, 10, 255))).toBe("01 03 0A FF");
    expect(toHex(b())).toBe("");
    expect(toHex(b(0xab, 0xcd), "")).toBe("ABCD");
  });
  it("formats C arrays", () => {
    expect(toCArray(b(1, 0x0a))).toBe("{ 0x01, 0x0A }");
    expect(toCArray(b())).toBe("{ }");
    const long = toCArray(new Uint8Array(20));
    expect(long.startsWith("{\n  0x00")).toBe(true);
    expect(long.split("\n")).toHaveLength(4);
  });
});

describe("ascii/escape rendering", () => {
  it("escapes control characters", () => {
    expect(asciiTokens(s("OK\r\n"))).toEqual([
      { text: "OK", esc: false },
      { text: "\\r", esc: true },
      { text: "\\n", esc: true },
    ]);
    expect(bytesToText(b(0x41, 0x00, 0x09, 0x7f, 0x01))).toBe("A\\0\\t\\x7F\\x01");
  });
  it("decodes valid UTF-8 and escapes invalid bytes", () => {
    expect(bytesToText(s("Xin chào"))).toBe("Xin chào");
    expect(bytesToText(s("°C"))).toBe("°C");
    expect(bytesToText(b(0xff, 0xc3))).toBe("\\xFF\\xC3");
    expect(bytesToText(b(0xe0, 0x80, 0x80))).toBe("\\xE0\\x80\\x80"); // overlong
    expect(bytesToText(s("😀"))).toBe("😀");
  });
  it("merges consecutive printable bytes into one token", () => {
    expect(asciiTokens(s("hello world"))).toHaveLength(1);
  });
});

describe("input parsing", () => {
  it("parses hex in many notations", () => {
    for (const input of ["01 03 0A ff", "01030AFF", "0x01,0x03,0x0A,0xFF", " 01\n03 0a FF "]) {
      const r = parseHex(input);
      expect(r.ok && toHex(r.bytes)).toBe("01 03 0A FF");
    }
  });
  it("reports invalid hex", () => {
    expect(parseHex("01 0g")).toEqual({ ok: false, error: { code: "invalidChar", pos: 4, char: "g" } });
    expect(parseHex("01 0")).toEqual({ ok: false, error: { code: "oddDigits" } });
    const empty = parseHex("");
    expect(empty.ok && empty.bytes.length).toBe(0);
  });
  it("parses escapes", () => {
    const r = parseEscaped("AT\\r\\n\\x00\\\\\\u00e9\\t");
    expect(r.ok && toHex(r.bytes)).toBe("41 54 0D 0A 00 5C C3 A9 09");
  });
  it("reports bad escapes", () => {
    expect(parseEscaped("a\\q")).toEqual({ ok: false, error: { code: "badEscape", pos: 1, char: "q" } });
    expect(parseEscaped("\\x4")).toEqual({ ok: false, error: { code: "badHexEscape", pos: 0 } });
    expect(parseEscaped("\\u12")).toEqual({ ok: false, error: { code: "badUnicodeEscape", pos: 0 } });
    expect(parseEscaped("abc\\")).toEqual({ ok: false, error: { code: "trailingBackslash", pos: 3 } });
  });
});

describe("checksums", () => {
  const check = s("123456789");
  it("matches standard check values", () => {
    expect(crc16Modbus(check)).toBe(0x4b37);
    expect(crc16Ccitt(check)).toBe(0x29b1);
    expect(crc32(check)).toBe(0xcbf43926);
  });
  it("appends in the documented byte order", () => {
    expect(toHex(checksumBytes("crc16Modbus", check))).toBe("37 4B");
    expect(toHex(checksumBytes("crc16Ccitt", check))).toBe("29 B1");
    expect(toHex(checksumBytes("crc32", check))).toBe("26 39 F4 CB");
    expect(toHex(checksumBytes("xor8", b(1, 2, 4)))).toBe("07");
    expect(toHex(checksumBytes("sum8", b(0xff, 2)))).toBe("01");
    expect(toHex(checksumBytes("lrc", b(1, 2)))).toBe("FD");
  });
  it("encodes a full payload: data, checksum, line ending", () => {
    const r = encodePayload({ data: "01 03 00 00 00 01", format: "hex", checksum: "crc16Modbus" });
    expect(r.ok && toHex(r.bytes)).toBe("01 03 00 00 00 01 84 0A");
    const r2 = encodePayload({ data: "AT", lineEnding: "crlf" });
    expect(r2.ok && toHex(r2.bytes)).toBe("41 54 0D 0A");
  });
});
