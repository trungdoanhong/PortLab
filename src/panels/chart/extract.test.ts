// @vitest-environment node
import { describe, expect, it } from "vitest";
import { compileExtractor, LineAssembler, MAX_SERIES, splitLines, type Extractor } from "./extract";
import { SeriesStore } from "./series";

function fn(cfg: Parameters<typeof compileExtractor>[0]): Extractor {
  const r = compileExtractor(cfg);
  if (!r.ok) throw new Error(r.error);
  return r.fn;
}

describe("auto extraction", () => {
  const auto = (line: string) => fn({ mode: "auto" })(line); // fresh (stateful) extractor per call
  it("takes every standalone number in order", () => {
    expect(auto("temp 23.5 hum 61 p -3.2e2")).toEqual([
      { name: "#1", value: 23.5 },
      { name: "#2", value: 61 },
      { name: "#3", value: -320 },
    ]);
  });
  it("ignores numbers glued to identifiers and hex prefixes", () => {
    expect(auto("CH1 T2 4 0x1F")).toEqual([{ name: "#1", value: 4 }]);
  });
  it("ignores bare numbers once key=value lines were seen, and strips ANSI colors", () => {
    const a = fn({ mode: "auto" });
    expect(a("ets Jun 8 2016")).toHaveLength(2);
    expect(a("\x1B[0;32mI (3000) sensor: temp=24.8\x1B[0m")).toEqual([{ name: "temp", value: 24.8 }]);
    expect(a("12 13")).toEqual([]);
  });
  it("does not read hex values as key=value numbers", () => {
    expect(fn({ mode: "kv" })("rst:0x1 boot:0x13 n=5")).toEqual([{ name: "n", value: 5 }]);
  });
  it("prefers key=value pairs when the line has them", () => {
    expect(auto("I (3000) sensor: temp=24.8 hum=40")).toEqual([
      { name: "temp", value: 24.8 },
      { name: "hum", value: 40 },
    ]);
  });
  it("keeps units after numbers", () => {
    expect(auto("12V 0.5A")).toEqual([
      { name: "#1", value: 12 },
      { name: "#2", value: 0.5 },
    ]);
  });
  it("caps at MAX_SERIES", () => {
    expect(auto("1 2 3 4 5 6 7 8 9 10")).toHaveLength(MAX_SERIES);
  });
  it("returns nothing for text", () => {
    expect(auto("OK")).toEqual([]);
  });
});

describe("key=value extraction", () => {
  const kv = fn({ mode: "kv" });
  it("names series by key", () => {
    expect(kv("t=21.5, rh: 40 ,adc[0]=1023 name=foo")).toEqual([
      { name: "t", value: 21.5 },
      { name: "rh", value: 40 },
      { name: "adc[0]", value: 1023 },
    ]);
  });
  it("keeps the first value of repeated keys", () => {
    expect(kv("a=1 a=2")).toEqual([{ name: "a", value: 1 }]);
  });
});

describe("regex extraction", () => {
  it("uses named and numbered groups", () => {
    const r = fn({ mode: "regex", regex: String.raw`T:(?<temp>-?\d+\.?\d*)\s+H:(\d+)` });
    expect(r("T:-4.5 H:80")).toEqual([
      { name: "temp", value: -4.5 },
      { name: "$2", value: 80 },
    ]);
    expect(r("nothing")).toEqual([]);
  });
  it("does not count escaped parens or non-capturing groups", () => {
    const r = fn({ mode: "regex", regex: String.raw`\((?:x)(?<v>\d+)[(]` });
    expect(r("(x42(")).toEqual([{ name: "v", value: 42 }]);
  });
  it("falls back to the first number of the match without groups", () => {
    const r = fn({ mode: "regex", regex: String.raw`V=\S+` });
    expect(r("V=3.30V")).toEqual([{ name: "#1", value: 3.3 }]);
  });
  it("reports invalid patterns", () => {
    const r = compileExtractor({ mode: "regex", regex: "(" });
    expect(r.ok).toBe(false);
    expect(compileExtractor({ mode: "regex", regex: "" }).ok).toBe(false);
  });
});

describe("LineAssembler", () => {
  it("joins chunks of a raw stream", () => {
    const a = new LineAssembler(false, 100);
    expect(a.push("12.", 0)).toEqual([]);
    expect(a.push("5\r\n7", 10)).toEqual(["12.5"]);
    expect(a.push("\n", 20)).toEqual(["7"]);
  });
  it("flushes a stale tail", () => {
    const a = new LineAssembler(false, 100);
    a.push("42", 0);
    expect(a.flush(50)).toEqual([]);
    expect(a.flush(150)).toEqual(["42"]);
    expect(a.flush(300)).toEqual([]);
  });
  it("treats framed chunks as whole records", () => {
    const a = new LineAssembler(true);
    expect(a.push("1 2", 0)).toEqual(["1 2"]);
    expect(splitLines("a\r\nb\n\n")).toEqual(["a", "b"]);
  });
});

describe("SeriesStore", () => {
  it("aligns columns and windows by time", () => {
    const s = new SeriesStore();
    s.push(1, [{ name: "a", value: 1 }]);
    s.push(2, [{ name: "b", value: 5 }]);
    s.push(12, [
      { name: "a", value: 3 },
      { name: "b", value: 6 },
    ]);
    expect(s.names).toEqual(["a", "b"]);
    expect(s.cols).toEqual([
      [1, null, 3],
      [null, 5, 6],
    ]);
    expect(s.window(10)).toEqual([[2, 12], [null, 3], [5, 6]]);
    expect(s.window(null)[0]).toEqual([1, 2, 12]);
    expect(s.last(0)).toBe(3);
    expect(s.toCSV().split("\n")[0]).toBe("time,unix_s,a,b");
  });
  it("drops oldest points past capacity", () => {
    const s = new SeriesStore(100);
    for (let i = 0; i < 150; i++) s.push(i, [{ name: "x", value: i }]);
    expect(s.length).toBeLessThanOrEqual(100);
    expect(s.t[s.t.length - 1]).toBe(149);
    expect(s.cols[0].length).toBe(s.length);
  });
  it("ignores series beyond the limit", () => {
    const s = new SeriesStore();
    s.push(0, Array.from({ length: 10 }, (_, i) => ({ name: `s${i}`, value: i })));
    expect(s.names).toHaveLength(MAX_SERIES);
  });
});
