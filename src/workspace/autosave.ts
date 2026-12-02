// Keeps the current workspace (macros, highlights, auto-responses, decoders, panel
// layout) across restarts — including the restart after an automatic update.
//
// Every change is written ~1 s later to <data dir>/workspaces/autosave.portlab.json.
// On start that file is restored. If the user was working on a named .portlab.json
// file, its path is remembered (settings.lastWorkspace) and the workspace is shown as
// unsaved when the autosave differs from that file. Explicit Save still writes the file.

import { api, type Workspace } from "../api";
import { t } from "../i18n";
import { useApp } from "../store/app";
import { normalizeWorkspace } from "./apply";
import { applyWorkspace } from "./files";
import { useWorkspace } from "./store";

export const AUTOSAVE_FILE = "autosave.portlab.json";
const DEBOUNCE_MS = 800;

let started = false;
let autosavePath: string | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;
let pending = false;

export function joinPath(dir: string, file: string): string {
  const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
  return dir.endsWith(sep) ? dir + file : dir + sep + file;
}

/** The parts of a workspace a user edits (compared to decide "unsaved"). */
export function workspaceContent(ws: Workspace): string {
  return JSON.stringify({
    name: ws.name,
    macros: ws.macros,
    highlights: ws.highlights,
    autoResponses: ws.autoResponses,
    decoders: ws.decoders,
    sessions: ws.sessions,
  });
}

async function writeNow() {
  pending = false;
  if (!autosavePath) return;
  try {
    await api.saveWorkspace(autosavePath, useWorkspace.getState().workspace);
  } catch (e) {
    console.warn("workspace autosave failed", e);
  }
}

function schedule() {
  pending = true;
  if (timer) clearTimeout(timer);
  timer = setTimeout(() => {
    timer = null;
    void writeNow();
  }, DEBOUNCE_MS);
}

/** Write a pending change immediately (window closing, app quitting or relaunching). */
export async function flushAutosave(): Promise<void> {
  if (timer) {
    clearTimeout(timer);
    timer = null;
  }
  if (pending) await writeNow();
}

async function rememberPath(path: string | null) {
  const s = useApp.getState().settings;
  if (!s || (s.lastWorkspace ?? null) === path) return;
  try {
    await useApp.getState().updateSettings({ lastWorkspace: path });
  } catch {
    /* settings not writable right now: harmless */
  }
}

/** Restore the last workspace, then keep saving it. Call once after the app is ready. */
export async function startWorkspaceAutosave(): Promise<void> {
  if (started) return;
  started = true;
  try {
    autosavePath = joinPath(await api.workspacesDir(), AUTOSAVE_FILE);
  } catch {
    autosavePath = null;
  }

  const lastPath = useApp.getState().settings?.lastWorkspace ?? null;
  let restored = false;
  if (autosavePath) {
    try {
      const ws = normalizeWorkspace(
        await api.loadWorkspace(autosavePath),
        t("workspace.untitled"),
      );
      let path = lastPath;
      let dirty = false;
      if (lastPath) {
        try {
          const file = normalizeWorkspace(
            await api.loadWorkspace(lastPath),
            ws.name,
          );
          dirty = workspaceContent(file) !== workspaceContent(ws);
        } catch {
          // The named file is gone: keep the content, forget the path.
          path = null;
          dirty = true;
        }
      }
      await applyWorkspace(ws, path, { openSessions: false, dirty });
      restored = true;
    } catch {
      /* first start, or no autosave yet */
    }
  }
  if (!restored && lastPath) {
    try {
      const ws = normalizeWorkspace(
        await api.loadWorkspace(lastPath),
        t("workspace.untitled"),
      );
      await applyWorkspace(ws, lastPath, { openSessions: false });
    } catch {
      /* file moved or deleted */
    }
  }

  // Save on every content change; keep settings.lastWorkspace in step with the path.
  useWorkspace.subscribe((s, prev) => {
    if (s.workspace !== prev.workspace) schedule();
    if (s.path !== prev.path) void rememberPath(s.path);
  });
  const flush = () => void flushAutosave();
  window.addEventListener("beforeunload", flush);
  window.addEventListener("pagehide", flush);
}
