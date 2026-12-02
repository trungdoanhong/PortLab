// Global app state. OWNER: ui-core. Other modules may READ every field and call
// every action listed here; ui-core may add fields/actions but must not rename these.

import { create } from "zustand";
import type {
  AppSettings,
  DeviceKey,
  ModemSignals,
  PortInfo,
  SessionConfig,
  SessionId,
  SessionInfo,
  ViewSettings,
} from "../api/types";
import { api } from "../api";
import { applySettings, DEFAULT_SETTINGS } from "./settings";

export interface SessionUi {
  info: SessionInfo;
  view: ViewSettings;
  signals?: ModemSignals;
  /** Last error message shown under the header, cleared on reconnect. */
  lastError?: { code: string; message: string } | null;
  /** Unread RX frames while the tab is not active. */
  unread: number;
  // ── additive (ui-core) ──
  /** USB identity used to save the device profile. */
  device?: DeviceKey | null;
  /** Output levels we set (serial). */
  dtr?: boolean;
  rts?: boolean;
  /** Path of the running file logger, if any. */
  fileLog?: string | null;
}

export interface AppState {
  ready: boolean;
  settings: AppSettings | null;
  ports: PortInfo[];
  /** Port names that appeared since the app started (shown as "just plugged in"). */
  newPorts: string[];
  sessions: Record<SessionId, SessionUi>;
  /** Tab order. */
  order: SessionId[];
  activeSessionId: SessionId | null;
  /** null = show the start screen. */
  screen: "start" | "session";

  setActive(id: SessionId | null): void;
  showStart(): void;
  setView(id: SessionId, patch: Partial<ViewSettings>): void;
  updateSettings(patch: Partial<AppSettings>): Promise<void>;

  // ── additive (ui-core) ──
  /**
   * Open a session as a new active tab (rejects with CoreError). A serial config with an
   * empty `port` (templates) opens the start screen prefilled instead and resolves null.
   */
  openSession(config: SessionConfig): Promise<SessionId | null>;
  setPorts(ports: PortInfo[]): void;
  addSession(ui: SessionUi, opts?: { activate?: boolean; replace?: SessionId }): void;
  patchSession(id: SessionId, patch: Partial<SessionUi> | ((s: SessionUi) => Partial<SessionUi>)): void;
  patchInfo(id: SessionId, patch: Partial<SessionInfo>): void;
  removeSession(id: SessionId): void;
}

export const useApp = create<AppState>()((set, get) => ({
  ready: false,
  settings: null,
  ports: [],
  newPorts: [],
  sessions: {},
  order: [],
  activeSessionId: null,
  screen: "start",
  setActive: (id) =>
    set((s) => {
      if (id == null || !s.sessions[id]) return { activeSessionId: id, screen: id == null ? "start" : "session" };
      const cur = s.sessions[id];
      return {
        activeSessionId: id,
        screen: "session",
        sessions: cur.unread ? { ...s.sessions, [id]: { ...cur, unread: 0 } } : s.sessions,
      };
    }),
  showStart: () => set({ screen: "start" }),
  setView: (id, patch) =>
    set((s) =>
      s.sessions[id]
        ? { sessions: { ...s.sessions, [id]: { ...s.sessions[id], view: { ...s.sessions[id].view, ...patch } } } }
        : s,
    ),
  updateSettings: async (patch) => {
    const prev = get().settings ?? DEFAULT_SETTINGS;
    const next: AppSettings = { ...prev, ...patch };
    set({ settings: next });
    applySettings(next);
    try {
      await api.setSettings(next);
    } catch (e) {
      // Rejected (e.g. invalidConfig): roll back and let the caller show the error inline.
      set({ settings: prev });
      applySettings(prev);
      throw e;
    }
  },
  // Replaced by src/store/sessions.ts on load (avoids an import cycle).
  openSession: async () => {
    throw { code: "other", message: "session actions not loaded" };
  },

  setPorts: (ports) => set({ ports }),
  addSession: (ui, opts) =>
    set((s) => {
      const id = ui.info.id;
      const sessions = { ...s.sessions, [id]: ui };
      let order = s.order.filter((x) => x !== id);
      if (opts?.replace != null && order.includes(opts.replace)) {
        order = order.map((x) => (x === opts.replace ? id : x));
        delete sessions[opts.replace];
      } else order = [...order, id];
      const activate = opts?.activate ?? true;
      const wasActive = opts?.replace != null && s.activeSessionId === opts.replace;
      return {
        sessions,
        order,
        ...(activate || wasActive ? { activeSessionId: id, screen: "session" as const } : {}),
      };
    }),
  patchSession: (id, patch) =>
    set((s) => {
      const cur = s.sessions[id];
      if (!cur) return s;
      const p = typeof patch === "function" ? patch(cur) : patch;
      return { sessions: { ...s.sessions, [id]: { ...cur, ...p } } };
    }),
  patchInfo: (id, patch) =>
    set((s) => {
      const cur = s.sessions[id];
      if (!cur) return s;
      return { sessions: { ...s.sessions, [id]: { ...cur, info: { ...cur.info, ...patch } } } };
    }),
  removeSession: (id) =>
    set((s) => {
      if (!s.sessions[id]) return s;
      const sessions = { ...s.sessions };
      delete sessions[id];
      const idx = s.order.indexOf(id);
      const order = s.order.filter((x) => x !== id);
      let activeSessionId = s.activeSessionId;
      let screen = s.screen;
      if (activeSessionId === id) {
        activeSessionId = order.length ? order[Math.min(idx, order.length - 1)] : null;
        if (activeSessionId == null) screen = "start";
      }
      return { sessions, order, activeSessionId, screen };
    }),
}));
