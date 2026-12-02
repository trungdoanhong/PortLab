// Current workspace (macros, highlights, auto-responses, decoders, layout).
// OWNER: ui-panels. ui-core READS highlights (log coloring) and macros (send bar quick buttons).
// ui-panels may add actions but must not rename these.

import { create } from "zustand";
import type { AutoResponseRule, HighlightRule, Macro, Workspace } from "../api/types";
import { WORKSPACE_SCHEMA } from "../api/types";

export function emptyWorkspace(name = "Workspace"): Workspace {
  return {
    schema: WORKSPACE_SCHEMA,
    name,
    description: null,
    sessions: [],
    macros: [],
    highlights: [{ id: "err", pattern: "error", kind: "text", color: "danger", enabled: true }],
    autoResponses: [],
    decoders: [],
    layout: null,
  };
}

export interface WorkspaceState {
  workspace: Workspace;
  /** File path when saved/opened, null for an unsaved workspace. */
  path: string | null;
  dirty: boolean;
  setWorkspace(ws: Workspace, path?: string | null): void;
  patch(p: Partial<Workspace>): void;
  setMacros(m: Macro[]): void;
  setHighlights(h: HighlightRule[]): void;
  setAutoResponses(r: AutoResponseRule[]): void;
  markSaved(path: string): void;

  // ── additive (ui-panels) ──
  /** Bumped by every `setWorkspace` so panel hosts re-apply the stored layout. */
  revision: number;
  /** Store the panel layout; `dirty=false` for silent saves (e.g. pure resizes). */
  setLayout(layout: unknown, dirty: boolean): void;
  setDecoders(d: string[]): void;
  /** Mark the workspace as changed without other edits (e.g. after a template). */
  markDirty(): void;
}

export const useWorkspace = create<WorkspaceState>()((set) => ({
  workspace: emptyWorkspace(),
  path: null,
  dirty: false,
  revision: 0,
  setWorkspace: (workspace, path = null) => set((s) => ({ workspace, path, dirty: false, revision: s.revision + 1 })),
  patch: (p) => set((s) => ({ workspace: { ...s.workspace, ...p }, dirty: true })),
  setMacros: (macros) => set((s) => ({ workspace: { ...s.workspace, macros }, dirty: true })),
  setHighlights: (highlights) => set((s) => ({ workspace: { ...s.workspace, highlights }, dirty: true })),
  setAutoResponses: (autoResponses) => set((s) => ({ workspace: { ...s.workspace, autoResponses }, dirty: true })),
  markSaved: (path) => set({ path, dirty: false }),
  setLayout: (layout, dirty) => set((s) => ({ workspace: { ...s.workspace, layout }, dirty: s.dirty || dirty })),
  setDecoders: (decoders) => set((s) => ({ workspace: { ...s.workspace, decoders }, dirty: true })),
  markDirty: () => set({ dirty: true }),
}));
