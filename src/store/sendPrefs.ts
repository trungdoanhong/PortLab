// Per-session send bar state (kept outside the component so it survives tab switches).
import { create } from "zustand";
import type { Checksum, DataFormat, JobId, LineEnding, SessionId, TransportType } from "../api/types";
import { onCoreEvent } from "./events";
import { defaultShareTargetPref } from "../lib/share";

export interface HistoryEntry {
  data: string;
  format: DataFormat;
}

export interface SendPrefs {
  format: DataFormat;
  lineEnding: LineEnding;
  checksum: Checksum;
  repeatMs: number;
  repeatJob: JobId | null;
  /** "all", a peer address, or (shares) "@local" = the local side. */
  target: string;
  draft: string;
  history: HistoryEntry[];
  /** Running repeat jobs started from macro chips, by macro id. */
  macroJobs: Record<string, JobId>;
}

const HISTORY_MAX = 100;

export function defaultSendPrefs(transport: TransportType): SendPrefs {
  return {
    format: "ascii",
    lineEnding: transport === "serial" || transport === "serialProxy" || transport === "serialShare" ? "crlf" : "lf",
    checksum: "none",
    repeatMs: 1000,
    repeatJob: null,
    // Shares: "the device" — the serial device (COM share) or the remote (virtual share).
    target:
      transport === "serialShare"
        ? defaultShareTargetPref("com")
        : transport === "virtualShare"
          ? defaultShareTargetPref("virtual")
          : "all",
    draft: "",
    history: [],
    macroJobs: {},
  };
}

interface SendPrefsState {
  bySession: Record<SessionId, SendPrefs>;
  ensure(id: SessionId, transport: TransportType): SendPrefs;
  patch(id: SessionId, p: Partial<SendPrefs>): void;
  pushHistory(id: SessionId, entry: HistoryEntry): void;
  drop(id: SessionId): void;
}

export const useSendPrefs = create<SendPrefsState>()((set, get) => ({
  bySession: {},
  ensure: (id, transport) => {
    const cur = get().bySession[id];
    if (cur) return cur;
    const fresh = defaultSendPrefs(transport);
    set((s) => ({ bySession: { ...s.bySession, [id]: fresh } }));
    return fresh;
  },
  patch: (id, p) =>
    set((s) => (s.bySession[id] ? { bySession: { ...s.bySession, [id]: { ...s.bySession[id], ...p } } } : s)),
  pushHistory: (id, entry) =>
    set((s) => {
      const cur = s.bySession[id];
      if (!cur || !entry.data) return s;
      const history = cur.history.filter((h) => !(h.data === entry.data && h.format === entry.format));
      history.push(entry);
      if (history.length > HISTORY_MAX) history.splice(0, history.length - HISTORY_MAX);
      return { bySession: { ...s.bySession, [id]: { ...cur, history } } };
    }),
  drop: (id) =>
    set((s) => {
      const bySession = { ...s.bySession };
      delete bySession[id];
      return { bySession };
    }),
}));

/** Move the send state to a new session id (reconnect creates a new id). */
export function moveSendPrefs(from: SessionId, to: SessionId) {
  const st = useSendPrefs.getState();
  const cur = st.bySession[from];
  if (!cur) return;
  useSendPrefs.setState((s) => {
    const bySession = { ...s.bySession, [to]: { ...cur, repeatJob: null, macroJobs: {} } };
    delete bySession[from];
    return { bySession };
  });
}

// Clear finished repeat jobs wherever they came from.
onCoreEvent("repeatDone", (e) => {
  const st = useSendPrefs.getState();
  for (const [id, p] of Object.entries(st.bySession)) {
    const macroEntry = Object.entries(p.macroJobs).find(([, job]) => job === e.job);
    if (p.repeatJob === e.job) st.patch(Number(id), { repeatJob: null });
    if (macroEntry) {
      const macroJobs = { ...p.macroJobs };
      delete macroJobs[macroEntry[0]];
      st.patch(Number(id), { macroJobs });
    }
  }
});
