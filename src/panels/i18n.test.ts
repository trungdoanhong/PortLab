// @vitest-environment node
// Every i18n key used by ui-panels code exists in both vi and en (panels.ts),
// and both dictionaries have the same keys.
import { describe, expect, it } from "vitest";
import { panels } from "../i18n/panels";
import { monitor } from "../i18n/monitor";
import { share } from "../i18n/share";

// Source text of every ui-panels module (Vite glob, so no Node APIs are needed).
const SOURCES = import.meta.glob(
  ["./**/*.{ts,tsx}", "../workspace/**/*.{ts,tsx}", "../components/palette/**/*.{ts,tsx}", "../components/settings/**/*.{ts,tsx}", "!**/*.test.ts"],
  { query: "?raw", import: "default", eager: true },
) as Record<string, string>;
/** Keys built at runtime: prefix → every suffix that can occur. */
const DYNAMIC: Record<string, string[]> = {
  "auto.pattern.hint.": ["text", "regex", "hex"],
  "chart.hint.": ["auto", "kv", "regex"],
  "pstate.": ["connecting", "connected", "reconnecting", "closed", "error"],
  "workspace.transport.": ["serial", "tcpClient", "tcpServer", "udp", "serialProxy", "serialTap", "serialShare", "virtualShare"],
};
/** Keys owned by ui-core (core.ts) that we deliberately reuse. */
const EXTERNAL = /^err\./;

function usedKeys(): Set<string> {
  const keys = new Set<string>();
  for (const src of Object.values(SOURCES)) {
    for (const m of src.matchAll(/\bt\(\s*"([^"]+)"/g)) keys.add(m[1]);
    for (const m of src.matchAll(/\b(?:titleKey|descKey|labelKey):\s*"([^"]+)"/g)) keys.add(m[1]);
    for (const m of src.matchAll(/\bt\(\s*`([^`$]+)\$\{/g)) for (const s of DYNAMIC[m[1]] ?? ["<missing-dynamic>"]) keys.add(m[1] + s);
  }
  return keys;
}

describe("panels i18n", () => {
  it("defines every used key in vi and en", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(20);
    const missing: string[] = [];
    for (const k of usedKeys()) {
      if (EXTERNAL.test(k)) continue;
      if (k in monitor.en && k in monitor.vi) continue; // monitor texts (src/i18n/monitor.ts)
      if (k in share.en && k in share.vi) continue; // sharing + startup texts (src/i18n/share.ts)
      if (!(k in panels.vi)) missing.push(`vi:${k}`);
      if (!(k in panels.en)) missing.push(`en:${k}`);
    }
    expect(missing).toEqual([]);
  });

  it("has the same keys in both languages, no empty texts", () => {
    const vi = Object.keys(panels.vi).sort();
    const en = Object.keys(panels.en).sort();
    expect(en).toEqual(vi);
    expect(Object.entries(panels.vi).filter(([, v]) => !v.trim())).toEqual([]);
    expect(Object.entries(panels.en).filter(([, v]) => !v.trim())).toEqual([]);
  });
});
