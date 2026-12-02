// @vitest-environment node
// Every key used by the AI control (MCP) UI exists in both languages; mcp.ts has the same
// keys and {placeholders} in vi and en.
import { describe, expect, it } from "vitest";
import { mcp } from "../../i18n/mcp";
import { core } from "../../i18n/core";
import { panels } from "../../i18n/panels";

const SOURCES = import.meta.glob(["./**/*.{ts,tsx}", "../../store/mcp.ts", "!**/*.test.ts"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const all = {
  vi: { ...core.vi, ...panels.vi, ...mcp.vi },
  en: { ...core.en, ...panels.en, ...mcp.en },
};

describe("mcp i18n", () => {
  it("defines every used key in vi and en", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThanOrEqual(4);
    const used = new Set<string>();
    for (const src of Object.values(SOURCES)) for (const m of src.matchAll(/\bt\(\s*"([^"]+)"/g)) used.add(m[1]);
    expect(used.size).toBeGreaterThan(30);
    const missing = [...used].filter((k) => !(k in all.vi) || !(k in all.en));
    expect(missing).toEqual([]);
  });

  it("has the same keys and placeholders in both languages, no empty texts", () => {
    expect(Object.keys(mcp.en).sort()).toEqual(Object.keys(mcp.vi).sort());
    const vars = (s: string) => (s.match(/\{[a-z]+\}/gi) ?? []).sort().join(",");
    expect(Object.keys(mcp.vi).filter((k) => vars(mcp.vi[k]) !== vars(mcp.en[k]))).toEqual([]);
    expect(Object.entries(mcp.vi).filter(([, v]) => !v.trim())).toEqual([]);
    expect(Object.entries(mcp.en).filter(([, v]) => !v.trim())).toEqual([]);
  });

  it("does not collide with core or panels keys", () => {
    const clash = Object.keys(mcp.en).filter((k) => k in core.en || k in panels.en);
    expect(clash).toEqual([]);
  });
});
