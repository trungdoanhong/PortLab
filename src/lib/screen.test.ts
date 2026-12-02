// @vitest-environment node
import { describe, expect, it } from "vitest";
import { TextScreen } from "./screen";

const enc = (s: string) => new TextEncoder().encode(s);
const texts = (sc: TextScreen) => sc.lines().map((l) => l.text);

describe("TextScreen", () => {
  it("turns CRLF and LF into real line breaks", () => {
    const sc = new TextScreen();
    sc.feed(enc("\r\nOK\r\nready\nnext"), "rx");
    expect(texts(sc)).toEqual(["", "OK", "ready", "next"]);
  });

  it("keeps a CRLF split across frames as one break", () => {
    const sc = new TextScreen();
    sc.feed(enc("line1\r"), "rx");
    sc.feed(enc("\nline2"), "rx");
    expect(texts(sc)).toEqual(["line1", "line2"]);
  });

  it("overwrites on lone CR (progress bars)", () => {
    const sc = new TextScreen();
    sc.feed(enc("progress 10%\rprogress 55%\rprogress 100%\n"), "rx");
    expect(texts(sc)).toEqual(["progress 100%", ""]);
  });

  it("handles backspace and tabs", () => {
    const sc = new TextScreen();
    sc.feed(enc("abx\bc\tz"), "rx");
    expect(texts(sc)).toEqual(["abc     z"]);
  });

  it("drops other control characters", () => {
    const sc = new TextScreen();
    sc.feed(enc("a\x00b\x07c\x01d"), "rx");
    expect(texts(sc)).toEqual(["abcd"]);
  });

  it("decodes UTF-8 split across frames", () => {
    const sc = new TextScreen();
    const b = enc("Nhiệt độ");
    sc.feed(b.subarray(0, 6), "rx");
    sc.feed(b.subarray(6), "rx");
    expect(texts(sc)).toEqual(["Nhiệt độ"]);
  });

  it("keeps ANSI color across frames and strips the codes", () => {
    const sc = new TextScreen();
    sc.feed(enc("\x1b[32mI (29) boot"), "rx");
    sc.feed(enc(": ok\x1b[0m\nplain"), "rx");
    const [first, second] = sc.lines();
    expect(first.text).toBe("I (29) boot: ok");
    expect(first.segs.every((s) => s.style?.fg === 2)).toBe(true);
    expect(second.segs[0].style).toBeNull();
  });

  it("handles an escape sequence split across frames", () => {
    const sc = new TextScreen();
    sc.feed(enc("x\x1b["), "rx");
    sc.feed(enc("31mred"), "rx");
    const l = sc.lines()[0];
    expect(l.text).toBe("xred");
    expect(l.segs[1].style?.fg).toBe(1);
  });

  it("erases to end of line with ESC[K", () => {
    const sc = new TextScreen();
    sc.feed(enc("long old text\rnew\x1b[K"), "rx");
    expect(texts(sc)).toEqual(["new"]);
  });

  it("ignores colors when ANSI is off", () => {
    const sc = new TextScreen(100, false);
    sc.feed(enc("\x1b[31mred\x1b[0m"), "rx");
    expect(sc.lines()[0].segs).toEqual([
      { text: "red", style: null, tx: false },
    ]);
  });

  it("tags TX text and keeps separate decoder state", () => {
    const sc = new TextScreen();
    sc.feed(enc("AT+GMR\r\n"), "tx");
    sc.feed(enc("\r\nOK\r\n"), "rx");
    const ls = sc.lines();
    expect(ls[0]).toMatchObject({ text: "AT+GMR", segs: [{ tx: true }] });
    expect(ls.map((l) => l.text)).toEqual(["AT+GMR", "", "OK", ""]);
  });

  it("trims to maxLines and counts trimmed lines", () => {
    const sc = new TextScreen(3);
    sc.feed(enc("1\n2\n3\n4\n5"), "rx");
    expect(texts(sc)).toEqual(["3", "4", "5"]);
    expect(sc.trimmed).toBe(2);
  });

  it("gives every line a stable unique id", () => {
    const sc = new TextScreen();
    sc.feed(enc("a\nb\n"), "rx");
    const ids = sc.lines().map((l) => l.id);
    expect(new Set(ids).size).toBe(ids.length);
    sc.feed(enc("c"), "rx");
    expect(sc.lines()[0].id).toBe(ids[0]);
  });

  it("clear() resets content", () => {
    const sc = new TextScreen();
    sc.feed(enc("a\nb"), "rx");
    sc.clear();
    expect(sc.isEmpty()).toBe(true);
  });
});
