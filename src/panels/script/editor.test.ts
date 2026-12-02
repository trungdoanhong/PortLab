// @vitest-environment node
import { describe, expect, it } from "vitest";
import { indent, lineCount, newline } from "./editor";

describe("script editor helpers", () => {
  it("inserts two spaces at the caret", () => {
    expect(indent("ab", 1, 1, false)).toEqual({ value: "a  b", start: 3, end: 3 });
  });
  it("indents and outdents selected lines", () => {
    const r = indent("a\nb\nc", 0, 3, false);
    expect(r.value).toBe("  a\n  b\nc");
    const back = indent(r.value, r.start, r.end, true);
    expect(back.value).toBe("a\nb\nc");
  });
  it("outdents the current line with shift+tab", () => {
    expect(indent("    x", 4, 4, true).value).toBe("  x");
  });
  it("keeps indentation on enter and indents after a brace", () => {
    expect(newline("  if (a) {", 10, 10)).toEqual({ value: "  if (a) {\n    ", start: 15, end: 15 });
    expect(newline("  x", 3, 3).value).toBe("  x\n  ");
  });
  it("counts lines", () => {
    expect(lineCount("")).toBe(1);
    expect(lineCount("a\nb\n")).toBe(3);
  });
});
