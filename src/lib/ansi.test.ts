// @vitest-environment node
import { describe, expect, it } from "vitest";
import { ansiClass, ansiInline, applySgr, hasEsc, parseAnsi } from "./ansi";

const s = (str: string) => new TextEncoder().encode(str);
const text = (b: Uint8Array) => new TextDecoder().decode(b);
const simplify = (str: string) => parseAnsi(s(str)).map((r) => ({ t: text(r.bytes), style: r.style }));

describe("ansi parser", () => {
  it("passes plain text through", () => {
    expect(simplify("hello")).toEqual([{ t: "hello", style: null }]);
    expect(hasEsc(s("hello"))).toBe(false);
  });
  it("parses basic SGR colors and reset", () => {
    expect(simplify("\x1b[31mred\x1b[0m plain")).toEqual([
      { t: "red", style: { fg: 1 } },
      { t: " plain", style: null },
    ]);
  });
  it("handles combined attributes and bright colors", () => {
    const r = simplify("\x1b[1;92;44mX\x1b[22mY\x1b[39;49mZ");
    expect(r[0]).toEqual({ t: "X", style: { bold: true, fg: 10, bg: 4 } });
    expect(r[1]).toEqual({ t: "Y", style: { fg: 10, bg: 4 } });
    expect(r[2]).toEqual({ t: "Z", style: null });
  });
  it("supports 256-color and truecolor", () => {
    expect(simplify("\x1b[38;5;9mA")[0].style).toEqual({ fg: 9 });
    expect(simplify("\x1b[38;5;196mA")[0].style).toEqual({ fg: "rgb(255, 0, 0)" });
    expect(simplify("\x1b[48;2;1;2;3mA")[0].style).toEqual({ bg: "rgb(1, 2, 3)" });
    expect(simplify("\x1b[38;5;240mA")[0].style).toEqual({ fg: "rgb(88, 88, 88)" });
  });
  it("drops non-SGR CSI and OSC sequences", () => {
    expect(simplify("a\x1b[2Kb\x1b[1;1Hc")).toEqual([
      { t: "a", style: null },
      { t: "b", style: null },
      { t: "c", style: null },
    ]);
    expect(simplify("x\x1b]0;title\x07y").map((r) => r.t).join("")).toBe("xy");
  });
  it("keeps an incomplete sequence as data", () => {
    expect(simplify("ok\x1b[3").map((r) => r.t).join("")).toBe("ok\x1b[3");
  });
  it("ESP-IDF style log line", () => {
    const r = simplify("\x1b[0;32mI (312) wifi: connected\x1b[0m\r\n");
    expect(r[0]).toEqual({ t: "I (312) wifi: connected", style: { fg: 2 } });
    expect(r[1]).toEqual({ t: "\r\n", style: null });
  });
  it("maps styles to classes and inline colors", () => {
    expect(ansiClass({ fg: 1, bold: true })).toBe("ansi-fg-1 ansi-bold");
    expect(ansiClass({ fg: 2, inverse: true })).toBe("ansi-inverse ansi-bg-2");
    expect(ansiInline({ fg: "rgb(1, 2, 3)" })).toEqual({ color: "rgb(1, 2, 3)" });
    expect(ansiInline({ fg: 3 })).toBeUndefined();
    expect(applySgr({ fg: 1 }, [])).toEqual({});
  });
});
