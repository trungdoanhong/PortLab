// @vitest-environment node
import { describe, expect, it } from "vitest";
import { compileRules, makeMatcher, matchHighlight, parseHexPattern } from "./highlight";
import { formatBytes, formatClock, formatDelta, serialShort } from "./format";
import { describeError, errorKey } from "./errors";
import { validateBaud, validateHost, validatePort } from "./validate";
import type { HighlightRule } from "../api/types";

const s = (str: string) => new TextEncoder().encode(str);

describe("highlight matching", () => {
  it("matches text case-insensitively", () => {
    const m = makeMatcher("error")!;
    expect(m("ERROR: overflow", s(""))).toBe(true);
    expect(m("all good", s(""))).toBe(false);
    expect(makeMatcher("Error", "text", true)!("error", s(""))).toBe(false);
  });
  it("matches regex and rejects invalid regex", () => {
    const m = makeMatcher("temp=\\d+", "regex")!;
    expect(m("temp=25", s(""))).toBe(true);
    expect(m("temp=x", s(""))).toBe(false);
    expect(makeMatcher("(", "regex")).toBeNull();
    expect(makeMatcher("", "text")).toBeNull();
  });
  it("matches hex with wildcards", () => {
    expect(parseHexPattern("0D 0a ?? ff")).toEqual([13, 10, null, 255]);
    expect(parseHexPattern("0")).toBeNull();
    expect(parseHexPattern("zz")).toBeNull();
    const m = makeMatcher("01 ?? 02", "hex")!;
    expect(m("", Uint8Array.of(9, 1, 7, 2))).toBe(true);
    expect(m("", Uint8Array.of(1, 7, 3))).toBe(false);
  });
  it("first enabled rule wins", () => {
    const rules: HighlightRule[] = [
      { id: "a", pattern: "warn", color: "warning", enabled: false },
      { id: "b", pattern: "(", kind: "regex", color: "purple" },
      { id: "c", pattern: "err", color: "danger" },
      { id: "d", pattern: "error", color: "accent" },
    ];
    const compiled = compileRules(rules);
    expect(compiled.map((r) => r.id)).toEqual(["c", "d"]);
    expect(matchHighlight(compiled, "warn error", s(""))).toBe("danger");
    expect(matchHighlight(compiled, "fine", s(""))).toBeNull();
  });
});

describe("formatting", () => {
  it("formats deltas", () => {
    expect(formatDelta(0)).toBe("+0ms");
    expect(formatDelta(400)).toBe("+0.4ms");
    expect(formatDelta(12_300)).toBe("+12ms");
    expect(formatDelta(1_234_000)).toBe("+1.234s");
    expect(formatDelta(123_000_000)).toBe("+2m03s");
    expect(formatDelta(3_900_000_000)).toBe("+1h05m");
  });
  it("formats clock time", () => {
    const d = new Date(2026, 11, 2, 9, 5, 7, 42);
    expect(formatClock(d.getTime() * 1000 + 999)).toBe("09:05:07.042");
  });
  it("formats sizes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(50 * 1024 * 1024)).toBe("50 MB");
    expect(serialShort(8, "none", 1)).toBe("8N1");
    expect(serialShort(7, "even", 2)).toBe("7E2");
  });
});

describe("error mapping", () => {
  const t = (key: string, vars?: Record<string, string | number>) =>
    vars?.message !== undefined ? `${key}|${vars.message}` : key;
  it("maps codes to keys", () => {
    expect(errorKey("portBusy")).toBe("err.portBusy");
    expect(errorKey("weird")).toBe("err.other");
  });
  it("describes core errors", () => {
    expect(describeError({ code: "portBusy", message: "busy" }, (k) => k)).toBe("err.portBusy");
    expect(describeError({ code: "permissionDenied", message: "x" }, (k) => k, "linux")).toBe(
      "err.permissionDenied err.permissionDenied.linux",
    );
    expect(describeError({ code: "permissionDenied", message: "x" }, (k) => k, "mac")).toBe("err.permissionDenied");
  });
  it("adds raw detail for generic codes", () => {
    expect(describeError({ code: "io", message: "broken pipe" }, (k) => k)).toBe("err.io (broken pipe)");
    expect(describeError(new Error("boom"), t)).toBe("err.other|boom");
    expect(describeError("plain", (k) => k)).toBe("err.other (plain)");
  });
});

describe("validation", () => {
  it("validates hosts", () => {
    expect(validateHost("192.168.1.10")).toBeNull();
    expect(validateHost("esp32.local")).toBeNull();
    expect(validateHost("::1")).toBeNull();
    expect(validateHost("")).toBe("valid.hostRequired");
    expect(validateHost("300.1.1.1")).toBe("valid.ipInvalid");
    expect(validateHost("1.2.3")).toBe("valid.ipInvalid");
    expect(validateHost("bad host")).toBe("valid.hostInvalid");
    expect(validateHost("-x.com")).toBe("valid.hostInvalid");
  });
  it("validates ports and baud", () => {
    expect(validatePort("502")).toBeNull();
    expect(validatePort("0")).toBe("valid.portRange");
    expect(validatePort("0", true)).toBeNull();
    expect(validatePort("70000")).toBe("valid.portRange");
    expect(validatePort("12a")).toBe("valid.portInvalid");
    expect(validatePort("")).toBe("valid.portRequired");
    expect(validateBaud("115200")).toBeNull();
    expect(validateBaud("abc")).toBe("valid.baudInvalid");
    expect(validateBaud("10")).toBe("valid.baudInvalid");
  });
});
