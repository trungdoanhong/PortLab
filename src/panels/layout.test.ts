// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { SerializedDockview } from "dockview-react";
import {
  bindToSession,
  layoutSignature,
  normalizeStored,
  readSessionLayout,
  storedSignature,
  stripForStore,
  validateDockJson,
  writeSessionLayout,
} from "./layout";

const known = (id: string) => ["terminal", "macro", "chart", "stats"].includes(id);

function dock(extra: Partial<SerializedDockview> = {}, size = 300): SerializedDockview {
  return {
    grid: {
      root: {
        type: "branch",
        data: [
          { type: "leaf", data: { views: ["terminal"], activeView: "terminal", id: "1" }, size: 700 },
          { type: "leaf", data: { views: ["macro", "chart"], activeView: "chart", id: "2" }, size },
        ],
        size: 500,
      },
      width: 1000,
      height: 500,
      orientation: "HORIZONTAL" as SerializedDockview["grid"]["orientation"],
    },
    panels: {
      terminal: { id: "terminal", contentComponent: "terminal", params: { sessionId: 3 } },
      macro: { id: "macro", contentComponent: "macro", params: { sessionId: 3 } },
      chart: { id: "chart", contentComponent: "chart", params: { sessionId: 3 } },
    },
    activeGroup: "2",
    ...extra,
  };
}

describe("layout serialization", () => {
  it("normalizes odd inputs", () => {
    expect(normalizeStored(null)).toEqual({ v: 1, sessions: {} });
    expect(normalizeStored("x")).toEqual({ v: 1, sessions: {} });
    expect(normalizeStored(["macro"])).toEqual({ v: 1, panels: ["macro"], sessions: {} });
    expect(normalizeStored(dock()).sessions["0"]).toBeTruthy();
    expect(normalizeStored({ sessions: { "1": { panels: ["chart"] }, "2": 5 } })).toEqual({
      v: 1,
      sessions: { "1": { panels: ["chart"] } },
    });
  });

  it("validates dock JSON", () => {
    expect(validateDockJson(dock(), known)).toBe(true);
    const unknownPanel = dock();
    unknownPanel.panels.weird = { id: "weird", contentComponent: "weird" };
    expect(validateDockJson(unknownPanel, known)).toBe(false);
    const noTerminal = dock();
    delete noTerminal.panels.terminal;
    expect(validateDockJson(noTerminal, known)).toBe(false);
    const mismatch = dock();
    mismatch.panels.macro.contentComponent = "chart";
    expect(validateDockJson(mismatch, known)).toBe(false);
    expect(validateDockJson(dock({ floatingGroups: [{} as never] }), known)).toBe(false);
  });

  it("reads per session index with fallbacks", () => {
    const stored = writeSessionLayout(null, 1, dock());
    expect(readSessionLayout(stored, 1, known)?.kind).toBe("dock");
    expect(readSessionLayout(stored, 0, known)).toBeNull();
    const withDefault = { v: 1, panels: ["stats", "terminal", "nope", "stats"], sessions: {} };
    expect(readSessionLayout(withDefault, 4, known)).toEqual({ kind: "list", panels: ["stats"] });
    expect(readSessionLayout(["chart"], 0, known)).toEqual({ kind: "list", panels: ["chart"] });
  });

  it("strips and rebinds params", () => {
    const stripped = stripForStore(dock());
    expect(stripped.panels.terminal.params).toBeUndefined();
    const bound = bindToSession(stripped, 9);
    expect(bound.panels.chart.params).toEqual({ sessionId: 9 });
    expect(stripped.panels.chart.params).toBeUndefined();
  });

  it("writes without touching other sessions", () => {
    const a = writeSessionLayout({ v: 1, panels: ["macro"], sessions: { "0": { panels: ["chart"] } } }, 2, dock());
    expect(Object.keys(a.sessions).sort()).toEqual(["0", "2"]);
    expect(a.panels).toEqual(["macro"]);
    const b = writeSessionLayout(a, 2, null);
    expect(Object.keys(b.sessions)).toEqual(["0"]);
  });

  it("signature ignores sizes but not structure", () => {
    expect(layoutSignature(dock({}, 300))).toBe(layoutSignature(dock({}, 420)));
    const other = dock();
    (other.grid.root.data as { data: { views: string[] } }[])[1].data.views = ["macro"];
    expect(layoutSignature(other)).not.toBe(layoutSignature(dock()));
    expect(storedSignature(writeSessionLayout(null, 0, dock({}, 1)))).toBe(
      storedSignature(writeSessionLayout(null, 0, dock({}, 2))),
    );
  });
});
