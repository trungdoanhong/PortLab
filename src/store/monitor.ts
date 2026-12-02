// Monitor sessions: `notice` events ("App set 9600 8E1 — applied to COM3") become an info
// toast and are kept per session for the header's monitor popover.
import { create } from "zustand";
import type { SessionId } from "../api/types";
import { onCoreEvent } from "./events";
import { toast } from "./toast";
import { useApp } from "./app";

export interface Notice {
  /** ms since epoch (local clock) */
  at: number;
  message: string;
}

const KEEP = 50;

interface MonitorState {
  notices: Record<SessionId, Notice[]>;
  /** Notices not yet seen in the popover (badge on the header chip). */
  unseen: Record<SessionId, number>;
  add(id: SessionId, message: string): void;
  markSeen(id: SessionId): void;
  move(from: SessionId, to: SessionId): void;
  drop(id: SessionId): void;
}

export const useMonitor = create<MonitorState>()((set) => ({
  notices: {},
  unseen: {},
  add: (id, message) =>
    set((s) => {
      const list = [...(s.notices[id] ?? []), { at: Date.now(), message }];
      if (list.length > KEEP) list.splice(0, list.length - KEEP);
      return { notices: { ...s.notices, [id]: list }, unseen: { ...s.unseen, [id]: (s.unseen[id] ?? 0) + 1 } };
    }),
  markSeen: (id) => set((s) => (s.unseen[id] ? { unseen: { ...s.unseen, [id]: 0 } } : s)),
  move: (from, to) =>
    set((s) => {
      const notices = { ...s.notices };
      const unseen = { ...s.unseen };
      if (notices[from]) notices[to] = [...notices[from], ...(notices[to] ?? [])];
      if (unseen[from]) unseen[to] = (unseen[to] ?? 0) + unseen[from];
      delete notices[from];
      delete unseen[from];
      return { notices, unseen };
    }),
  drop: (id) =>
    set((s) => {
      const notices = { ...s.notices };
      const unseen = { ...s.unseen };
      delete notices[id];
      delete unseen[id];
      return { notices, unseen };
    }),
}));

onCoreEvent("notice", (e) => {
  useMonitor.getState().add(e.session, e.message);
  const s = useApp.getState().sessions[e.session];
  // Prefix with the tab name when the notice is about a tab the user is not looking at.
  const viewing = useApp.getState().screen === "session" && useApp.getState().activeSessionId === e.session;
  toast(s && !viewing ? `${s.info.name}: ${e.message}` : e.message, "info", 4500);
});
