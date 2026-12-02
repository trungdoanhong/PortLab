// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { McpActivity, McpStatus } from "../api/types";
import {
  chipVisible,
  formatActivityTime,
  isOpenTool,
  markAiSession,
  maskSecret,
  maskToken,
  MCP_LOG_MAX,
  mcpStatusKind,
  openedSession,
  pushActivity,
  type McpLogEntry,
} from "./mcp";

const act = (over: Partial<McpActivity> = {}): McpActivity => ({
  ts: 1_700_000_000_000_000,
  tool: "send",
  ok: true,
  summary: "send 6 B to #2",
  session: 2,
  ...over,
});

const status = (over: Partial<McpStatus> = {}): McpStatus => ({
  enabled: true,
  running: true,
  url: "http://127.0.0.1:47820/mcp",
  port: 47820,
  token: "secret-token",
  clients: 0,
  error: null,
  exePath: "/x/portlab",
  snippets: { claudeDesktop: "", claudeCode: "", http: "" },
  ...over,
});

describe("activity ring", () => {
  it("keeps newest first and caps the length", () => {
    let log: McpLogEntry[] = [];
    for (let i = 1; i <= MCP_LOG_MAX + 25; i++) log = pushActivity(log, { ...act(), id: i });
    expect(log).toHaveLength(MCP_LOG_MAX);
    expect(log[0].id).toBe(MCP_LOG_MAX + 25);
    expect(log[log.length - 1].id).toBe(26);
  });

  it("does not mutate the previous array", () => {
    const a: McpLogEntry[] = [{ ...act(), id: 1 }];
    const b = pushActivity(a, { ...act(), id: 2 }, 1);
    expect(a.map((e) => e.id)).toEqual([1]);
    expect(b.map((e) => e.id)).toEqual([2]);
  });
});

describe("formatting", () => {
  it("formats µs timestamps as local HH:MM:SS", () => {
    const d = new Date(2026, 0, 2, 3, 4, 5, 678);
    expect(formatActivityTime(d.getTime() * 1000 + 999)).toBe("03:04:05");
    expect(formatActivityTime(NaN)).toBe("--:--:--");
  });

  it("masks secrets everywhere in a snippet", () => {
    const tok = "pl_abcdef0123456789";
    const text = `URL: x\nHeader: Authorization: Bearer ${tok}\nAgain ${tok}`;
    const masked = maskSecret(text, tok);
    expect(masked).not.toContain(tok);
    expect(masked.split(maskToken(tok)).length).toBe(3);
    expect(maskSecret(text, "")).toBe(text);
    expect(maskToken("abc")).toHaveLength(8);
    expect(maskToken("x".repeat(100))).toHaveLength(32);
  });
});

describe("AI-opened sessions", () => {
  it("recognises open_* tools", () => {
    expect(isOpenTool("open_serial")).toBe(true);
    expect(isOpenTool("open_tcp_client")).toBe(true);
    expect(isOpenTool("send_and_wait")).toBe(false);
  });

  it("marks only successful opens with a session", () => {
    expect(openedSession(act({ tool: "open_serial", session: 4 }))).toBe(4);
    expect(openedSession(act({ tool: "open_serial", ok: false, session: 4 }))).toBeNull();
    expect(openedSession(act({ tool: "open_udp", session: null }))).toBeNull();
    expect(openedSession(act({ tool: "send", session: 4 }))).toBeNull();

    const none = {};
    expect(markAiSession(none, act({ tool: "send" }))).toBe(none);
    const one = markAiSession(none, act({ tool: "open_serial", session: 7 }));
    expect(one).toEqual({ 7: true });
    expect(markAiSession(one, act({ tool: "open_serial", session: 7 }))).toBe(one);
  });
});

describe("status", () => {
  it("classifies server state", () => {
    expect(mcpStatusKind(null)).toBe("off");
    expect(mcpStatusKind(status({ enabled: false, running: false }))).toBe("off");
    expect(mcpStatusKind(status())).toBe("running");
    expect(mcpStatusKind(status({ running: false }))).toBe("starting");
    expect(mcpStatusKind(status({ running: false, error: "port in use" }))).toBe("error");
  });

  it("shows the chip only while running or failing", () => {
    expect(chipVisible(null)).toBe(false);
    expect(chipVisible(status({ enabled: false, running: false }))).toBe(false);
    expect(chipVisible(status())).toBe(true);
    expect(chipVisible(status({ running: false }))).toBe(false);
    expect(chipVisible(status({ running: false, error: "port in use" }))).toBe(true);
  });
});
