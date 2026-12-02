// Startup sessions: sessions PortLab opens by itself when it starts. The list lives in the
// backend; this store caches it for the Settings → Startup page and the session ⋯ menu.
import { create } from "zustand";
import { api, type SessionConfig, type SessionId, type StartupSession } from "../api";
import { useApp } from "./app";
import { toast } from "./toast";
import { t } from "../i18n";
import { describeError } from "../lib/errors";
import { newStartupId } from "../lib/share";

interface StartupState {
  entries: StartupSession[];
  loaded: boolean;
  error: string | null;
}

export const useStartup = create<StartupState>()(() => ({ entries: [], loaded: false, error: null }));

export async function loadStartup(): Promise<StartupSession[]> {
  try {
    const entries = await api.listStartupSessions();
    useStartup.setState({ entries, loaded: true, error: null });
    return entries;
  } catch (e) {
    useStartup.setState({ loaded: true, error: describeError(e, t) });
    return useStartup.getState().entries;
  }
}

/** Show (or clear) the startup link on every open tab that uses `startupId`. */
function unlinkTabs(startupId: string) {
  const app = useApp.getState();
  for (const s of Object.values(app.sessions))
    if (s.info.startupId === startupId) app.patchInfo(s.info.id, { startupId: null });
}

/** Config saved for a startup entry: the session's config as it is now. */
function startupConfig(config: SessionConfig, name: string): SessionConfig {
  return { ...config, name: config.name || name };
}

/** Save a new startup entry for `config`, linked to the live session `link`. Returns its id. */
export async function addStartup(config: SessionConfig, link?: SessionId | null): Promise<string> {
  const entry: StartupSession = { id: newStartupId(), config, enabled: true };
  await api.saveStartupSession(entry, link ?? null);
  if (link != null) useApp.getState().patchInfo(link, { startupId: entry.id });
  useStartup.setState((s) => ({ entries: [...s.entries.filter((e) => e.id !== entry.id), entry] }));
  return entry.id;
}

/** The ⋯ menu toggle: link the session to a new startup entry, or remove its entry. */
export async function toggleSessionStartup(id: SessionId): Promise<void> {
  const s = useApp.getState().sessions[id];
  if (!s) return;
  const name = s.info.name;
  try {
    if (s.info.startupId) {
      const sid = s.info.startupId;
      await api.removeStartupSession(sid);
      unlinkTabs(sid);
      useStartup.setState((st) => ({ entries: st.entries.filter((e) => e.id !== sid) }));
      toast(t("startup.off", { name }), "success");
    } else {
      await addStartup(startupConfig(s.info.config, name), id);
      toast(t("startup.on", { name }), "success");
    }
  } catch (e) {
    toast(t("startup.error", { error: describeError(e, t) }), "error");
  }
}

export async function setStartupEnabled(id: string, enabled: boolean): Promise<void> {
  const prev = useStartup.getState().entries;
  const cur = prev.find((e) => e.id === id);
  if (!cur) return;
  const next = { ...cur, enabled };
  useStartup.setState({ entries: prev.map((e) => (e.id === id ? next : e)) });
  try {
    // Keep the link to a tab that already shows this entry.
    const linked = Object.values(useApp.getState().sessions).find((s) => s.info.startupId === id);
    await api.saveStartupSession(next, linked?.info.id ?? null);
  } catch (e) {
    useStartup.setState({ entries: prev });
    toast(t("startup.error", { error: describeError(e, t) }), "error");
  }
}

export async function removeStartup(id: string): Promise<void> {
  const prev = useStartup.getState().entries;
  useStartup.setState({ entries: prev.filter((e) => e.id !== id) });
  try {
    await api.removeStartupSession(id);
    unlinkTabs(id);
  } catch (e) {
    useStartup.setState({ entries: prev });
    toast(t("startup.error", { error: describeError(e, t) }), "error");
  }
}

/**
 * A reconnect opens a new session id: keep it linked to the same startup entry (best effort,
 * the entry is re-saved unchanged with the new link).
 */
export async function relinkStartup(startupId: string, newId: SessionId): Promise<void> {
  useApp.getState().patchInfo(newId, { startupId });
  try {
    const entries = useStartup.getState().loaded ? useStartup.getState().entries : await loadStartup();
    const entry = entries.find((e) => e.id === startupId);
    if (entry) await api.saveStartupSession(entry, newId);
    else useApp.getState().patchInfo(newId, { startupId: null });
  } catch {
    /* the link only affects the ⋯ menu check mark */
  }
}
