// @vitest-environment node
// Every key used by ui-core exists in both languages, and vi/en have the same key set.
import { describe, expect, it } from "vitest";
import { core } from "../i18n/core";
import { monitor } from "../i18n/monitor";
import { share } from "../i18n/share";

const sources = import.meta.glob(
  [
    "../App.tsx",
    "../screens/**/*.{ts,tsx}",
    "../components/{common,terminal,send}/**/*.{ts,tsx}",
    "../store/{app,eventLoop,sessions,sendPrefs,settings,toast,startup}.ts",
    "../lib/*.ts",
    "!../**/*.test.ts",
  ],
  { query: "?raw", import: "default", eager: true },
) as Record<string, string>;

/** Keys built from templates in code, expanded by hand. */
const DYNAMIC = [
  ...["connecting", "connected", "reconnecting", "closed", "error"].map((s) => `state.${s}`),
  ...["tcpClient", "tcpServer", "udp"].map((s) => `net.help.${s}`),
  ...["absolute", "delta", "off"].map((s) => `header.ts.${s}`),
  ...["all", "tx", "rx"].map((s) => `search.dir.${s}`),
  ...["ascii", "hex", "escaped"].map((s) => `send.format.${s}`),
  ...["none", "cr", "lf", "crlf"].map((s) => `send.le.${s}`),
  ...["none", "crc16Modbus", "crc16Ccitt", "crc32", "xor8", "sum8", "lrc"].map((s) => `checksum.${s}`),
  ...["txt", "csv", "bin"].map((s) => `cmd.export.${s}`),
  ...["none", "hardware", "software"].map((s) => `serial.flow.${s}`),
  ...[
    "portBusy",
    "permissionDenied",
    "notFound",
    "disconnected",
    "connectionRefused",
    "timeout",
    "addressInUse",
    "hostUnreachable",
    "invalidConfig",
    "invalidInput",
    "io",
    "script",
    "other",
  ].map((s) => `err.${s}`),
];

describe("ui-core i18n", () => {
  it("has the same keys in vi and en", () => {
    expect(Object.keys(core.en).sort()).toEqual(Object.keys(core.vi).sort());
  });

  it("defines every key used in code", () => {
    const used = new Set<string>(DYNAMIC);
    for (const src of Object.values(sources)) {
      for (const m of src.matchAll(/\bt\(\s*"([a-zA-Z0-9_.]+)"/g)) used.add(m[1]);
      for (const m of src.matchAll(/"((?:valid|err)\.[a-zA-Z.]+)"/g)) used.add(m[1]);
    }
    expect(used.size).toBeGreaterThan(100);
    // Monitor texts live in their own dictionary (src/i18n/monitor.ts).
    const vi = { ...core.vi, ...monitor.vi, ...share.vi };
    const en = { ...core.en, ...monitor.en, ...share.en };
    const missing = [...used].filter((k) => !(k in vi) || !(k in en));
    expect(missing).toEqual([]);
  });

  it("keeps the same {placeholders} in both languages", () => {
    const vars = (s: string) => (s.match(/\{[a-z]+\}/gi) ?? []).sort().join(",");
    const bad = Object.keys(core.vi).filter((k) => vars(core.vi[k]) !== vars(core.en[k]));
    expect(bad).toEqual([]);
  });
});
