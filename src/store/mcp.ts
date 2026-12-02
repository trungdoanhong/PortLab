// AI control (MCP) state: server status, recent AI activity, sessions opened by AI.
// Started once from the app shell (`startMcp`); the settings section asks for faster
// status polling while it is visible (`holdFastPoll`).
import { create } from "zustand";
import { api, type McpActivity, type McpStatus, type SessionId } from "../api";
import { onMcpActivity } from "../api/mcpEvents";
import {
  MCP_LOG_MAX,
  markAiSession,
  openedSession,
  pushActivity,
  type McpLogEntry,
} from "../lib/mcp";
import { useApp } from "./app";
import { requestSessionSync } from "./eventLoop";
import { applySettings } from "./settings";
import { refreshPorts } from "./ports";
import { toast } from "./toast";
import { useWorkspace } from "../workspace/store";
import { t } from "../i18n";

const EXPLAINED_KEY = "portlab.mcp.explained";

interface McpState {
  status: McpStatus | null;
  /** Newest first, at most MCP_LOG_MAX. */
  log: McpLogEntry[];
  /** Sessions an AI assistant opened (tabs get an "AI" badge). */
  aiSessions: Record<SessionId, true>;
  /** Increments on every activity (drives the chip pulse). */
  pulse: number;
  /** Show the one-time "what an AI can do" explanation in settings. */
  explain: boolean;

  refresh(): Promise<McpStatus | null>;
  /** Rejects with CoreError. */
  setEnabled(enabled: boolean): Promise<McpStatus>;
  /** Rejects with CoreError. */
  regenerateToken(): Promise<McpStatus>;
  clearLog(): void;
  dismissExplain(): void;
  moveAiMark(from: SessionId, to: SessionId): void;
}

let nextEntryId = 1;
/** "An AI assistant connected" is shown once per app run. */
let greeted = false;

function explainedBefore(): boolean {
  try {
    return localStorage.getItem(EXPLAINED_KEY) === "1";
  } catch {
    return false;
  }
}

function greet() {
  if (greeted) return;
  greeted = true;
  toast(t("mcp.toast.connected"), "success", 4500);
}

function applyStatus(status: McpStatus) {
  const prev = useMcp.getState().status;
  useMcp.setState({ status });
  if (status.running && status.clients > 0 && (prev?.clients ?? 0) === 0)
    greet();
  // Keep the settings mirror in sync (the backend persists mcpEnabled itself).
  const settings = useApp.getState().settings;
  if (settings && settings.mcpEnabled !== status.enabled) {
    useApp.setState({
      settings: {
        ...settings,
        mcpEnabled: status.enabled,
        mcpPort: status.port,
      },
    });
  }
  schedulePoll();
}

export const useMcp = create<McpState>()((set, get) => ({
  status: null,
  log: [],
  aiSessions: {},
  pulse: 0,
  explain: false,

  async refresh() {
    try {
      const status = await api.mcpStatus();
      applyStatus(status);
      return status;
    } catch {
      return get().status;
    }
  },

  async setEnabled(enabled) {
    const status = await api.mcpSetEnabled(enabled);
    applyStatus(status);
    if (enabled && !explainedBefore()) set({ explain: true });
    return status;
  },

  async regenerateToken() {
    const status = await api.mcpRegenerateToken();
    applyStatus(status);
    return status;
  },

  clearLog: () => set({ log: [] }),

  dismissExplain() {
    set({ explain: false });
    try {
      localStorage.setItem(EXPLAINED_KEY, "1");
    } catch {
      /* storage unavailable */
    }
  },

  moveAiMark(from, to) {
    const marks = get().aiSessions;
    if (!marks[from] || marks[to]) return;
    set({ aiSessions: { ...marks, [to]: true } });
  },
}));

function onActivity(a: McpActivity) {
  const s = useMcp.getState();
  useMcp.setState({
    log: pushActivity(s.log, { ...a, id: nextEntryId++ }, MCP_LOG_MAX),
    aiSessions: markAiSession(s.aiSessions, a),
    pulse: s.pulse + 1,
  });
  greet();
  const opened = openedSession(a);
  if (opened != null && !useApp.getState().sessions[opened])
    requestSessionSync([opened]);
  // Client count / running state may have changed; cheap local call.
  if (!s.status?.running || s.status.clients === 0) void s.refresh();
  if (a.ok) syncChangedByAi(a.tool);
}

/** Pull state an AI changed in the backend so the UI (and later saves) don't overwrite it. */
function syncChangedByAi(tool: string) {
  if (tool === "update_settings") {
    void api
      .getSettings()
      .then((st) => {
        useApp.setState({ settings: st });
        applySettings(st);
      })
      .catch(() => {});
  } else if (tool === "set_port_alias") {
    void refreshPorts();
  } else if (tool === "set_auto_responses") {
    void api
      .getAutoResponses()
      .then((rules) => useWorkspace.getState().setAutoResponses(rules))
      .catch(() => {});
  }
}

// ── status polling ──

let pollTimer: ReturnType<typeof setTimeout> | null = null;
let fastHolders = 0;
let started = false;

function schedulePoll() {
  if (!started) return;
  if (pollTimer) clearTimeout(pollTimer);
  pollTimer = null;
  const enabled = useMcp.getState().status?.enabled ?? false;
  const ms = fastHolders > 0 ? 2000 : enabled ? 5000 : 0;
  if (ms) pollTimer = setTimeout(() => void useMcp.getState().refresh(), ms);
}

/** Poll every 2 s while the returned release function has not been called. */
export function holdFastPoll(): () => void {
  fastHolders++;
  void useMcp.getState().refresh();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    fastHolders = Math.max(0, fastHolders - 1);
    schedulePoll();
  };
}

/** Start once: initial status, activity stream, background polling while enabled. */
export function startMcp() {
  if (started) return;
  started = true;
  onMcpActivity(onActivity);
  void useMcp.getState().refresh();
}
