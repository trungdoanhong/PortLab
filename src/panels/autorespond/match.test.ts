// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { AutoResponseRule } from "../../api/types";
import { fillCaptures, parseEscaped, parseHex, patternError, rulesForSession, testRule } from "./match";

const rule = (p: Partial<AutoResponseRule>): AutoResponseRule => ({
  id: "r",
  name: "r",
  pattern: "AT",
  kind: "text",
  response: { data: "OK\\r\\n", format: "escaped" },
  ...p,
});

describe("auto-response preview", () => {
  it("parses escaped samples", () => {
    expect(Array.from(parseEscaped("A\\r\\n\\x02\\\\"))).toEqual([65, 13, 10, 2, 92]);
    expect(Array.from(parseEscaped("\\q"))).toEqual([92, 113]);
  });

  it("parses hex patterns", () => {
    expect(Array.from(parseHex("01 03 0x0A")!)).toEqual([1, 3, 10]);
    expect(parseHex("0")).toBeNull();
    expect(parseHex("zz")).toBeNull();
  });

  it("matches text, regex and hex rules", () => {
    expect(testRule(rule({}), parseEscaped("AT+GMR\\r\\n")).matched).toBe(true);
    expect(testRule(rule({ pattern: "at" }), parseEscaped("AT")).matched).toBe(false);
    expect(testRule(rule({ kind: "hex", pattern: "03 00" }), new Uint8Array([1, 3, 0, 1])).matched).toBe(true);
    expect(testRule(rule({ kind: "hex", pattern: "03 01" }), new Uint8Array([1, 3, 0, 1])).matched).toBe(false);
  });

  it("fills regex captures only when enabled", () => {
    const r = rule({ kind: "regex", pattern: String.raw`GET (?<key>\w+)=(\d+)`, response: { data: "${key}:$2 $9" } });
    expect(testRule(r, parseEscaped("GET temp=42")).response).toBe("${key}:$2 $9");
    expect(testRule({ ...r, useCaptures: true }, parseEscaped("GET temp=42")).response).toBe("temp:42 $9");
  });

  it("substitutes captures", () => {
    const m = /(a)(b)?/.exec("a")!;
    expect(fillCaptures("$1-$2-$3", m)).toBe("a--$3");
  });

  it("validates patterns", () => {
    expect(patternError({ pattern: "(", kind: "regex" })).not.toBeNull();
    expect(patternError({ pattern: "0G", kind: "hex" })).toBe("hex");
    expect(patternError({ pattern: "", kind: "text" })).toBe("empty");
    expect(patternError({ pattern: "ok", kind: "text" })).toBeNull();
  });

  it("filters by session and enabled", () => {
    const rules = [rule({ id: "a" }), rule({ id: "b", session: 2 }), rule({ id: "c", session: 1 }), rule({ id: "d", enabled: false })];
    expect(rulesForSession(rules, 1).map((r) => r.id)).toEqual(["a", "c"]);
  });
});
