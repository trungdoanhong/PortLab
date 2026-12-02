// Typed wrappers over Tauri commands. Command names and argument names are the
// contract with src-tauri/src/commands.rs (Tauri maps camelCase JS args to
// snake_case Rust params). Every promise rejects with `CoreError`.

import { Channel, invoke } from "@tauri-apps/api/core";
import type * as T from "./types";

export const api = {
  /** Start the event stream. Events arrive in batches (~every 30 ms). Calling
   *  again replaces the previous channel. */
  subscribeEvents(onBatch: (events: T.CoreEvent[]) => void): Promise<void> {
    const ch = new Channel<T.CoreEvent[]>();
    ch.onmessage = onBatch;
    return invoke("subscribe_events", { onEvents: ch });
  },

  appInfo: () => invoke<T.AppInfo>("app_info"),

  // devices
  listPorts: () => invoke<T.PortInfo[]>("list_ports"),
  detectBaud: (req: T.BaudDetectRequest) => invoke<T.BaudDetectResult>("detect_baud", { req }),
  /** Empty/null name removes the alias. Returns the port with `alias` filled. */
  setPortAlias: (port: string, name: string | null, note?: string | null) =>
    invoke<T.PortInfo>("set_port_alias", { port, name, note: note ?? null }),
  listPortAliases: () => invoke<T.PortAlias[]>("list_port_aliases"),

  // sessions
  openSession: (config: T.SessionConfig) => invoke<T.SessionId>("open_session", { config }),
  closeSession: (id: T.SessionId) => invoke<void>("close_session", { id }),
  listSessions: () => invoke<T.SessionInfo[]>("list_sessions"),
  renameSession: (id: T.SessionId, name: string) => invoke<void>("rename_session", { id, name }),
  setFraming: (id: T.SessionId, framing: T.Framing) => invoke<void>("set_framing", { id, framing }),
  send: (req: T.SendRequest) => invoke<number>("send", { req }),
  setSignals: (id: T.SessionId, dtr: boolean | null, rts: boolean | null) =>
    invoke<void>("set_signals", { id, dtr, rts }),
  sendBreak: (id: T.SessionId, durationMs: number) => invoke<void>("send_break", { id, durationMs }),
  startRepeat: (req: T.RepeatRequest) => invoke<T.JobId>("start_repeat", { req }),
  stopRepeat: (job: T.JobId) => invoke<void>("stop_repeat", { job }),
  sendFile: (req: T.SendFileRequest) => invoke<T.JobId>("send_file", { req }),

  // logs
  logQuery: (query: T.LogQuery) => invoke<T.Frame[]>("log_query", { query }),
  logClear: (id: T.SessionId) => invoke<void>("log_clear", { id }),
  logExport: (id: T.SessionId, path: string, format: T.LogFormat) =>
    invoke<number>("log_export", { id, path, format }),
  startFileLog: (id: T.SessionId, path: string, format: T.LogFormat) =>
    invoke<void>("start_file_log", { id, path, format }),
  stopFileLog: (id: T.SessionId) => invoke<void>("stop_file_log", { id }),
  fileLogPath: (id: T.SessionId) => invoke<string | null>("file_log_path", { id }),

  // settings / profiles / workspaces
  getSettings: () => invoke<T.AppSettings>("get_settings"),
  setSettings: (settings: T.AppSettings) => invoke<void>("set_settings", { settings }),
  getProfile: (key: T.DeviceKey) => invoke<T.DeviceProfile | null>("get_profile", { key }),
  saveProfile: (profile: T.DeviceProfile) => invoke<void>("save_profile", { profile }),
  loadWorkspace: (path: string) => invoke<T.Workspace>("load_workspace", { path }),
  saveWorkspace: (path: string, workspace: T.Workspace) =>
    invoke<void>("save_workspace", { path, workspace }),
  workspacesDir: () => invoke<string>("workspaces_dir"),
  listTemplates: () => invoke<T.TemplateInfo[]>("list_templates"),

  // features
  setAutoResponses: (rules: T.AutoResponseRule[]) => invoke<void>("set_auto_responses", { rules }),
  getAutoResponses: () => invoke<T.AutoResponseRule[]>("get_auto_responses"),
  startBridge: (config: T.BridgeConfig) => invoke<T.JobId>("start_bridge", { config }),
  stopBridge: (id: T.JobId) => invoke<void>("stop_bridge", { id }),
  listBridges: () => invoke<T.BridgeInfo[]>("list_bridges"),
  runScript: (req: T.ScriptRequest) => invoke<T.RunId>("run_script", { req }),
  stopScript: (runId: T.RunId) => invoke<void>("stop_script", { runId }),
  listDecoders: () => invoke<T.DecoderInfo[]>("list_decoders"),
  /** data = base64 */
  decode: (decoder: string, data: string) => invoke<T.Decoded>("decode", { decoder, data }),

  // plugins
  listPlugins: () => invoke<T.PluginInfo[]>("list_plugins"),
  reloadPlugins: () => invoke<T.PluginInfo[]>("reload_plugins"),
  readPluginScript: (pluginId: string, script: string) =>
    invoke<string>("read_plugin_script", { pluginId, script }),
  pluginsDir: () => invoke<string>("plugins_dir"),

  // startup sessions (open automatically when PortLab starts)
  listStartupSessions: () => invoke<T.StartupSession[]>("list_startup_sessions"),
  /** Insert or replace by id. When `link` is a live session id, that session shows this startupId. */
  saveStartupSession: (entry: T.StartupSession, link?: T.SessionId | null) =>
    invoke<void>("save_startup_session", { entry, link: link ?? null }),
  removeStartupSession: (id: string) => invoke<void>("remove_startup_session", { id }),

  // MCP (AI control)
  mcpStatus: () => invoke<T.McpStatus>("mcp_status"),
  mcpSetEnabled: (enabled: boolean) => invoke<T.McpStatus>("mcp_set_enabled", { enabled }),
  mcpRegenerateToken: () => invoke<T.McpStatus>("mcp_regenerate_token"),

  // files
  writeTextFile: (path: string, contents: string) => invoke<void>("write_text_file", { path, contents }),
};

export type Api = typeof api;
