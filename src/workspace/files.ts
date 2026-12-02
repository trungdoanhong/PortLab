// Workspace file actions: new / open / save / save-as / export / import / apply.
// Tauri: dialog plugin + api.loadWorkspace / api.saveWorkspace.
// Browser (dev, mock backend): <input type=file> and downloads.

import { api, isTauri, type SessionConfig, type ViewSettings, type Workspace } from "../api";
import { t } from "../i18n";
import { useApp } from "../store/app";
import { errorText } from "../panels/ui/errors";
import { openTextFile, saveTextFile } from "../panels/ui/files";
import { notify } from "../panels/ui/notice";
import {
  baseName,
  ensureWorkspaceExt,
  mergeWorkspace,
  normalizeWorkspace,
  planSessions,
  snapshotWorkspace,
  workspaceFileName,
} from "./apply";
import { emptyWorkspace, useWorkspace } from "./store";

const FILTERS = [{ name: "PortLab workspace", extensions: ["json"] }];

async function dialog() {
  return import("@tauri-apps/plugin-dialog");
}

/** Ask before throwing away unsaved changes. */
export async function confirmDiscard(): Promise<boolean> {
  const { dirty } = useWorkspace.getState();
  if (!dirty) return true;
  const message = t("workspace.discard.message");
  if (isTauri) {
    try {
      const d = await dialog();
      return await d.ask(message, { title: t("workspace.discard.title"), kind: "warning", okLabel: t("workspace.discard.ok"), cancelLabel: t("pc.cancel") });
    } catch {
      /* fall through to window.confirm */
    }
  }
  return window.confirm(message);
}

function currentSnapshot(): Workspace {
  const app = useApp.getState();
  const open = app.order.map((id) => app.sessions[id]).filter(Boolean).map((s) => ({ info: s.info, view: s.view }));
  return snapshotWorkspace(useWorkspace.getState().workspace, open, app.ports);
}

async function rememberPath(path: string | null) {
  try {
    await useApp.getState().updateSettings({ lastWorkspace: path });
  } catch {
    /* settings not ready (e.g. early in startup): ignore */
  }
}

/** Open a session through ui-core's store action (adds the tab, applies the view). */
async function openSessionInApp(config: SessionConfig, view?: ViewSettings): Promise<void> {
  const id = await useApp.getState().openSession(config);
  if (id != null && view) useApp.getState().setView(id, view);
}

export interface ApplyOptions {
  /** Open the sessions flagged `autoConnect`. Default true. */
  openSessions?: boolean;
  /** Keep the workspace marked unsaved (templates, imports). */
  dirty?: boolean;
}

/** Make `ws` the current workspace: store, backend auto-responses, sessions. */
export async function applyWorkspace(ws: Workspace, path: string | null, opts: ApplyOptions = {}): Promise<void> {
  const store = useWorkspace.getState();
  store.setWorkspace(ws, path);
  if (opts.dirty) useWorkspace.getState().markDirty();
  try {
    await api.setAutoResponses(ws.autoResponses);
  } catch (e) {
    notify("error", t("workspace.err.rules", { error: errorText(e) }));
  }
  if (opts.openSessions === false) return;
  const plan = planSessions(ws, useApp.getState().ports);
  let failed = 0;
  for (const s of plan.open) {
    try {
      await openSessionInApp(s.config, s.view);
    } catch (e) {
      failed++;
      const name = s.config.name ?? (s.config.transport.type === "serial" ? s.config.transport.port : s.config.transport.type);
      notify("error", t("workspace.err.session", { name, error: errorText(e) }));
    }
  }
  if (plan.open.length > 0 && failed === 0) notify("success", t("workspace.opened.sessions", { n: plan.open.length }));
  if (plan.needsDevice.length > 0) {
    // Templates leave the serial port empty: never open it; send the user to the start
    // screen, prefilled with the template's serial settings (ui-core's openSession does
    // that for an empty port and resolves null without touching the backend).
    const first = { ...plan.needsDevice[0].config, name: plan.needsDevice[0].config.name || ws.name };
    try {
      await useApp.getState().openSession(first);
    } catch {
      useApp.getState().showStart();
    }
    if (useApp.getState().screen !== "start") useApp.getState().showStart();
    if (plan.needsDevice.length > 1) notify("info", t("workspace.pickDevice", { n: plan.needsDevice.length }));
  }
}

export async function newWorkspace(): Promise<void> {
  if (!(await confirmDiscard())) return;
  await applyWorkspace(emptyWorkspace(t("workspace.untitled")), null, { openSessions: false });
  notify("info", t("workspace.created"));
}

export async function openWorkspacePath(path: string): Promise<boolean> {
  try {
    const raw = await api.loadWorkspace(path);
    const ws = normalizeWorkspace(raw, baseName(path));
    await applyWorkspace(ws, path);
    await rememberPath(path);
    notify("success", t("workspace.opened", { name: ws.name }));
    return true;
  } catch (e) {
    notify("error", t("workspace.err.open", { error: errorText(e) }));
    return false;
  }
}

async function pickWorkspaceFile(): Promise<{ path: string | null; ws: Workspace } | null> {
  if (isTauri) {
    const d = await dialog();
    const picked = await d.open({ multiple: false, directory: false, filters: FILTERS, defaultPath: await workspacesDir() });
    if (!picked || Array.isArray(picked)) return null;
    const raw = await api.loadWorkspace(picked);
    return { path: picked, ws: normalizeWorkspace(raw, baseName(picked)) };
  }
  const file = await openTextFile(".json,application/json");
  if (!file) return null;
  return { path: null, ws: normalizeWorkspace(JSON.parse(file.text), baseName(file.name)) };
}

async function workspacesDir(): Promise<string | undefined> {
  try {
    return await api.workspacesDir();
  } catch {
    return undefined;
  }
}

export async function openWorkspace(): Promise<void> {
  if (!(await confirmDiscard())) return;
  try {
    const picked = await pickWorkspaceFile();
    if (!picked) return;
    await applyWorkspace(picked.ws, picked.path);
    if (picked.path) await rememberPath(picked.path);
    notify("success", t("workspace.opened", { name: picked.ws.name }));
  } catch (e) {
    notify("error", t("workspace.err.open", { error: errorText(e) }));
  }
}

async function writeTo(path: string, ws: Workspace): Promise<void> {
  await api.saveWorkspace(path, ws);
}

export async function saveWorkspace(): Promise<boolean> {
  const { path } = useWorkspace.getState();
  if (!path || !isTauri) return saveWorkspaceAs();
  try {
    const ws = currentSnapshot();
    await writeTo(path, ws);
    useWorkspace.setState({ workspace: ws });
    useWorkspace.getState().markSaved(path);
    notify("success", t("workspace.saved", { name: ws.name }));
    return true;
  } catch (e) {
    notify("error", t("workspace.err.save", { error: errorText(e) }));
    return false;
  }
}

export async function saveWorkspaceAs(): Promise<boolean> {
  let ws = currentSnapshot();
  try {
    if (!isTauri) {
      saveTextFile(workspaceFileName(ws.name), JSON.stringify(ws, null, 2), "application/json");
      useWorkspace.setState({ workspace: ws });
      useWorkspace.getState().markSaved(workspaceFileName(ws.name));
      return true;
    }
    const d = await dialog();
    const dir = await workspacesDir();
    const file = workspaceFileName(ws.name);
    const picked = await d.save({ filters: FILTERS, defaultPath: dir ? `${dir}/${file}` : file });
    if (!picked) return false;
    const path = ensureWorkspaceExt(picked);
    const untitled = !ws.name || ws.name === t("workspace.untitled") || ws.name === "Workspace";
    if (untitled) ws = { ...ws, name: baseName(path) };
    await writeTo(path, ws);
    useWorkspace.setState({ workspace: ws });
    useWorkspace.getState().markSaved(path);
    await rememberPath(path);
    notify("success", t("workspace.saved", { name: ws.name }));
    return true;
  } catch (e) {
    notify("error", t("workspace.err.save", { error: errorText(e) }));
    return false;
  }
}

/** Save a copy elsewhere without changing the current file. */
export async function exportWorkspace(): Promise<void> {
  const ws = currentSnapshot();
  try {
    if (!isTauri) {
      saveTextFile(workspaceFileName(ws.name), JSON.stringify(ws, null, 2), "application/json");
      return;
    }
    const d = await dialog();
    const picked = await d.save({ filters: FILTERS, defaultPath: workspaceFileName(ws.name) });
    if (!picked) return;
    await writeTo(ensureWorkspaceExt(picked), ws);
    notify("success", t("workspace.exported"));
  } catch (e) {
    notify("error", t("workspace.err.save", { error: errorText(e) }));
  }
}

/** Add macros / highlights / rules / decoders from another workspace file. */
export async function importWorkspace(): Promise<void> {
  try {
    const picked = await pickWorkspaceFile();
    if (!picked) return;
    const store = useWorkspace.getState();
    const merged = mergeWorkspace(store.workspace, picked.ws);
    const added = merged.macros.length - store.workspace.macros.length + (merged.autoResponses.length - store.workspace.autoResponses.length);
    store.patch({ macros: merged.macros, highlights: merged.highlights, autoResponses: merged.autoResponses, decoders: merged.decoders });
    try {
      await api.setAutoResponses(merged.autoResponses);
    } catch (e) {
      notify("error", t("workspace.err.rules", { error: errorText(e) }));
    }
    notify("success", t("workspace.imported", { n: added }));
  } catch (e) {
    notify("error", t("workspace.err.open", { error: errorText(e) }));
  }
}

export async function openRecentWorkspace(): Promise<void> {
  const path = useApp.getState().settings?.lastWorkspace;
  if (!path) return;
  if (!(await confirmDiscard())) return;
  await openWorkspacePath(path);
}
