// Pure helpers for persisting PanelHost layouts in `Workspace.layout` (opaque JSON).
//
// Stored shape (version 1):
//   {
//     "v": 1,
//     "panels": ["macro", "chart"],          // optional default for sessions without an entry
//     "sessions": {
//       "0": <dockview SerializedDockview>,   // full layout of the session at tab index 0
//       "1": { "panels": ["decoder"] }        // or a simple list (templates / plugins)
//     }
//   }
// Also accepted for convenience: a bare string array (== { panels }), a bare dockview
// JSON (== session 0), or null. Anything unknown falls back to the default layout.

import type { SerializedDockview } from "dockview-react";

export const TERMINAL_ID = "terminal";

export type SessionLayoutEntry = SerializedDockview | { panels: string[] };

export interface StoredLayout {
  v: 1;
  panels?: string[];
  sessions: Record<string, SessionLayoutEntry>;
}

export type ResolvedLayout = { kind: "dock"; json: SerializedDockview } | { kind: "list"; panels: string[] };

function isObj(x: unknown): x is Record<string, unknown> {
  return typeof x === "object" && x !== null && !Array.isArray(x);
}

function isStringArray(x: unknown): x is string[] {
  return Array.isArray(x) && x.every((s) => typeof s === "string");
}

export function isDockJson(x: unknown): x is SerializedDockview {
  return isObj(x) && isObj(x.grid) && isObj((x.grid as Record<string, unknown>).root) && isObj(x.panels);
}

export function normalizeStored(layout: unknown): StoredLayout {
  if (isStringArray(layout)) return { v: 1, panels: layout, sessions: {} };
  if (isDockJson(layout)) return { v: 1, sessions: { "0": layout } };
  if (!isObj(layout)) return { v: 1, sessions: {} };
  const out: StoredLayout = { v: 1, sessions: {} };
  if (isStringArray(layout.panels)) out.panels = layout.panels;
  if (isObj(layout.sessions)) {
    for (const [k, v] of Object.entries(layout.sessions)) {
      if (isDockJson(v)) out.sessions[k] = v;
      else if (isObj(v) && isStringArray(v.panels)) out.sessions[k] = { panels: v.panels };
    }
  }
  return out;
}

/** Ids of all panels referenced by group leaves of a dockview grid. */
function leafViews(node: unknown, out: string[][] = []): string[][] {
  if (!isObj(node)) return out;
  if (node.type === "leaf" && isObj(node.data)) {
    const views = (node.data as Record<string, unknown>).views;
    out.push(isStringArray(views) ? views : []);
  } else if (node.type === "branch" && Array.isArray(node.data)) {
    for (const c of node.data) leafViews(c, out);
  }
  return out;
}

/** A dockview JSON is usable when: it contains the terminal; every panel's component is
 *  known and equals its id (one instance per panel kind); every leaf references only
 *  existing panels and is non-empty; nothing floats or pops out. */
export function validateDockJson(json: SerializedDockview, isKnown: (id: string) => boolean): boolean {
  if (!isDockJson(json)) return false;
  const panels = json.panels as Record<string, { id?: string; contentComponent?: string }>;
  const ids = Object.keys(panels);
  if (!ids.includes(TERMINAL_ID)) return false;
  for (const id of ids) {
    const p = panels[id];
    if (!isObj(p)) return false;
    const comp = p.contentComponent ?? id;
    if (comp !== id || !isKnown(id)) return false;
  }
  const leaves = leafViews(json.grid.root);
  if (leaves.length === 0) return false;
  const seen = new Set<string>();
  for (const views of leaves) {
    if (views.length === 0) return false;
    for (const v of views) {
      if (!(v in panels) || seen.has(v)) return false;
      seen.add(v);
    }
  }
  if (seen.size !== ids.length) return false;
  if ((json.floatingGroups?.length ?? 0) > 0 || (json.popoutGroups?.length ?? 0) > 0) return false;
  return true;
}

export function readSessionLayout(layout: unknown, index: number, isKnown: (id: string) => boolean): ResolvedLayout | null {
  const stored = normalizeStored(layout);
  const entry = index >= 0 ? stored.sessions[String(index)] : undefined;
  if (entry) {
    if (isDockJson(entry)) {
      if (validateDockJson(entry, isKnown)) return { kind: "dock", json: entry };
    } else {
      return { kind: "list", panels: uniqueKnown(entry.panels, isKnown) };
    }
  }
  if (stored.panels) return { kind: "list", panels: uniqueKnown(stored.panels, isKnown) };
  return null;
}

function uniqueKnown(ids: string[], isKnown: (id: string) => boolean): string[] {
  const out: string[] = [];
  for (const id of ids) if (id !== TERMINAL_ID && isKnown(id) && !out.includes(id)) out.push(id);
  return out;
}

function clone<T>(x: T): T {
  return JSON.parse(JSON.stringify(x)) as T;
}

/** Deep copy with every panel's params bound to the given session. */
export function bindToSession(json: SerializedDockview, sessionId: number): SerializedDockview {
  const out = clone(json);
  for (const p of Object.values(out.panels)) p.params = { sessionId };
  return out;
}

/** Deep copy without session-specific params (what we persist). */
export function stripForStore(json: SerializedDockview): SerializedDockview {
  const out = clone(json);
  for (const p of Object.values(out.panels)) delete p.params;
  delete out.floatingGroups;
  delete out.popoutGroups;
  return out;
}

export function writeSessionLayout(layout: unknown, index: number, json: SerializedDockview | null): StoredLayout {
  const stored = normalizeStored(layout);
  const sessions = { ...stored.sessions };
  if (json) sessions[String(index)] = stripForStore(json);
  else delete sessions[String(index)];
  const out: StoredLayout = { v: 1, sessions };
  if (stored.panels) out.panels = stored.panels;
  return out;
}

/** Structure-only fingerprint (no sizes): changes here mark the workspace dirty;
 *  pure resizes are saved silently. */
export function layoutSignature(json: SerializedDockview | null | undefined): string {
  if (!json || !isDockJson(json)) return "";
  const walk = (node: unknown): unknown => {
    if (!isObj(node)) return null;
    if (node.type === "branch" && Array.isArray(node.data)) return node.data.map(walk);
    if (node.type === "leaf" && isObj(node.data)) {
      const d = node.data as Record<string, unknown>;
      return { v: d.views, a: d.activeView ?? null };
    }
    return null;
  };
  return JSON.stringify({ o: json.grid.orientation, r: walk(json.grid.root) });
}

export function storedSignature(layout: unknown): string {
  const s = normalizeStored(layout);
  const keys = Object.keys(s.sessions).sort();
  return JSON.stringify({
    p: s.panels ?? null,
    s: keys.map((k) => {
      const e = s.sessions[k];
      return [k, isDockJson(e) ? layoutSignature(e) : (e as { panels: string[] }).panels];
    }),
  });
}

/** Panel ids present in a stored session layout (used by workspace summaries). */
export function panelIdsOf(entry: ResolvedLayout | null): string[] {
  if (!entry) return [];
  if (entry.kind === "list") return entry.panels;
  return Object.keys(entry.json.panels).filter((id) => id !== TERMINAL_ID);
}
