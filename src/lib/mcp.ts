// Pure helpers for the AI control (MCP) UI: activity log ring, formatting, token masking.
import type { McpActivity, McpStatus, SessionId } from "../api/types";

/** Max entries kept in the in-app AI activity log. */
export const MCP_LOG_MAX = 200;

export interface McpLogEntry extends McpActivity {
  /** Local, monotonically increasing key (React list key). */
  id: number;
}

/** Newest first; keeps at most `max` entries. Never mutates `log`. */
export function pushActivity(log: readonly McpLogEntry[], entry: McpLogEntry, max = MCP_LOG_MAX): McpLogEntry[] {
  const out = [entry, ...log];
  if (out.length > max) out.length = Math.max(0, max);
  return out;
}

const pad = (n: number, w = 2) => String(n).padStart(w, "0");

/** "14:03:27" (local time) from µs since epoch. */
export function formatActivityTime(tsUs: number): string {
  const d = new Date(Math.floor(tsUs / 1000));
  if (Number.isNaN(d.getTime())) return "--:--:--";
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** Tools that create a session ("open_serial", "open_tcp_client", ...). */
export function isOpenTool(tool: string): boolean {
  return tool.startsWith("open_");
}

/** Session id an activity created (successful open_* call with a session), else null. */
export function openedSession(a: McpActivity): SessionId | null {
  return a.ok && isOpenTool(a.tool) && typeof a.session === "number" ? a.session : null;
}

/** Add the session an activity opened to the "opened by AI" set (returns the same object if unchanged). */
export function markAiSession(marks: Record<SessionId, true>, a: McpActivity): Record<SessionId, true> {
  const id = openedSession(a);
  if (id == null || marks[id]) return marks;
  return { ...marks, [id]: true };
}

/** Replace every occurrence of `secret` in `text` with bullets (display only). */
export function maskSecret(text: string, secret: string): string {
  if (!secret) return text;
  return text.split(secret).join(maskToken(secret));
}

/** Bullets for a token (length capped so the field stays compact). */
export function maskToken(token: string): string {
  return "•".repeat(Math.min(Math.max(token.length, 8), 32));
}

export type McpStatusKind = "off" | "starting" | "running" | "error";

export function mcpStatusKind(s: McpStatus | null | undefined): McpStatusKind {
  if (!s || !s.enabled) return "off";
  if (s.running) return "running";
  return s.error ? "error" : "starting";
}

/** The AI chip shows while the server runs, or when it was enabled but failed to start. */
export function chipVisible(s: McpStatus | null | undefined): boolean {
  const k = mcpStatusKind(s);
  return k === "running" || k === "error";
}
