// Session lifecycle actions used by the screens, shortcuts and palette commands.
import { portDisplayName } from "../lib/portName";
import {
  api,
  isCoreError,
  type DeviceKey,
  type LogFormat,
  type PortInfo,
  type SessionConfig,
  type SessionId,
  type SessionInfo,
  type Stats,
  type TransportConfig,
  type ViewSettings,
} from "../api";
import { useApp, type SessionUi } from "./app";
import { frames } from "./frames";
import { beginLocalOpen, forgetSession, makeSessionUi } from "./eventLoop";
import { useMcp } from "./mcp";
import { moveSendPrefs, useSendPrefs } from "./sendPrefs";
import { toast } from "./toast";
import { t } from "../i18n";
import { describeError } from "../lib/errors";
import { pickSavePath } from "../lib/dialog";
import { fileStamp } from "../lib/format";
import { prefillSerial } from "../screens/Start/startStore";
import { monitorTitle } from "../lib/monitor";
import { shareTitle } from "../lib/share";
import { useMonitor } from "./monitor";
import { relinkStartup } from "./startup";

const zeroStats = (): Stats => ({
  txBytes: 0,
  rxBytes: 0,
  txFrames: 0,
  rxFrames: 0,
  errors: 0,
  txRate: 0,
  rxRate: 0,
});

export function transportLabel(
  cfg: TransportConfig,
  ports: PortInfo[] = useApp.getState().ports,
): string {
  switch (cfg.type) {
    case "serial": {
      const p = ports.find((x) => x.name === cfg.port);
      return p ? portDisplayName(p) : cfg.port;
    }
    case "tcpClient":
      return `${cfg.host}:${cfg.port}`;
    case "tcpServer":
      return `${t("net.server")} :${cfg.port}`;
    case "udp":
      return `UDP :${cfg.localPort}`;
    case "serialProxy":
    case "serialTap":
      return monitorTitle(cfg, ports);
    case "serialShare":
    case "virtualShare":
      return shareTitle(cfg, ports);
  }
}

export function deviceKeyFor(port: PortInfo): DeviceKey {
  return {
    vid: port.vid ?? null,
    pid: port.pid ?? null,
    serialNumber: port.serialNumber ?? null,
    port: port.name,
  };
}

async function infoFor(
  id: SessionId,
  config: SessionConfig,
): Promise<SessionInfo> {
  try {
    const all = await api.listSessions();
    const found = all.find((s) => s.id === id);
    if (found) return found;
  } catch {
    /* fall through */
  }
  return {
    id,
    name: config.name || transportLabel(config.transport),
    config,
    state: "connecting",
    stats: zeroStats(),
    peers: [],
  };
}

/** Open a session and show it as the active tab. Rejects with CoreError. */
export async function connect(
  config: SessionConfig,
  opts?: { device?: DeviceKey | null; view?: ViewSettings },
): Promise<SessionId | null> {
  const tr = config.transport;
  if (tr.type === "serial" && !tr.port.trim()) {
    // Templates leave the port empty: let the user pick the device on the start screen.
    prefillSerial(
      tr,
      config.framing ?? null,
      t("start.pickForTemplate", {
        name: config.name || t("start.tab.serial"),
      }),
    );
    useApp.getState().showStart();
    return null;
  }
  const named: SessionConfig = {
    ...config,
    name: config.name || transportLabel(config.transport),
  };
  const done = beginLocalOpen();
  try {
    const id = await api.openSession(named);
    const info = await infoFor(id, named);
    const t0 = named.transport;
    const extra: Partial<SessionUi> = { device: opts?.device ?? null };
    if (t0.type === "serial") {
      extra.dtr = t0.dtr ?? true;
      extra.rts = t0.rts ?? true;
    }
    const ui = makeSessionUi(info, extra);
    if (opts?.view) ui.view = { ...ui.view, ...opts.view };
    useApp.getState().addSession(ui, { activate: true });
    return id;
  } finally {
    done();
  }
}

function stopJobs(id: SessionId) {
  const p = useSendPrefs.getState().bySession[id];
  if (!p) return;
  if (p.repeatJob != null) api.stopRepeat(p.repeatJob).catch(() => {});
  for (const job of Object.values(p.macroJobs))
    api.stopRepeat(job).catch(() => {});
  useSendPrefs.getState().patch(id, { repeatJob: null, macroJobs: {} });
}

/** Close the connection but keep the tab (log stays readable, "Kết nối lại" available). */
export async function disconnect(id: SessionId) {
  stopJobs(id);
  try {
    await api.closeSession(id);
  } catch (e) {
    if (!(isCoreError(e) && e.code === "notFound"))
      toast(describeError(e, t), "error");
  }
  useApp
    .getState()
    .patchSession(id, (s) => ({
      info: { ...s.info, state: "closed", peers: [] },
      signals: undefined,
    }));
}

/**
 * Re-open with the same (or a changed) config. The backend gives a new id, so the tab is
 * replaced in place and the old log is carried over.
 */
export async function reconnect(
  id: SessionId,
  config?: SessionConfig,
): Promise<SessionId | null> {
  const app = useApp.getState();
  const old = app.sessions[id];
  if (!old) return null;
  const cfg = config ?? old.info.config;
  stopJobs(id);
  if (old.info.state !== "closed" && old.info.state !== "error")
    await api.closeSession(id).catch(() => {});
  app.patchSession(id, (s) => ({
    info: { ...s.info, state: "connecting" },
    lastError: null,
  }));
  const done = beginLocalOpen();
  try {
    const newId = await api.openSession(cfg);
    const info = await infoFor(newId, cfg);
    const fresh = frames.get(newId).slice();
    const carried = frames.get(id).slice();
    frames.clear(newId);
    frames.append(newId, [...carried, ...fresh]);
    const t0 = cfg.transport;
    const ui = makeSessionUi(info, {
      view: old.view,
      device: old.device,
      dtr: t0.type === "serial" ? (t0.dtr ?? old.dtr ?? true) : undefined,
      rts: t0.type === "serial" ? (t0.rts ?? old.rts ?? true) : undefined,
    });
    useApp
      .getState()
      .addSession(ui, {
        replace: id,
        activate: useApp.getState().activeSessionId === id,
      });
    moveSendPrefs(id, newId);
    useMonitor.getState().move(id, newId);
    if (old.info.startupId && !info.startupId) void relinkStartup(old.info.startupId, newId);
    useMcp.getState().moveAiMark(id, newId);
    frames.drop(id);
    forgetSession(id);
    return newId;
  } catch (e) {
    useApp.getState().patchSession(id, (s) => ({
      info: { ...s.info, state: "error" },
      lastError: isCoreError(e)
        ? { code: e.code, message: e.message }
        : { code: "other", message: String(e) },
    }));
    return null;
  } finally {
    done();
  }
}

/** Close the tab (and the connection if still open). */
export async function closeTab(id: SessionId) {
  const s = useApp.getState().sessions[id];
  if (!s) return;
  stopJobs(id);
  if (s.info.state !== "closed") api.closeSession(id).catch(() => {});
  useApp.getState().removeSession(id);
  useSendPrefs.getState().drop(id);
  useMonitor.getState().drop(id);
  frames.drop(id);
  forgetSession(id);
}

export function clearLog(id: SessionId) {
  frames.clear(id);
  api.logClear(id).catch(() => {});
}

export function activeId(): SessionId | null {
  const s = useApp.getState();
  return s.screen === "session" ? s.activeSessionId : null;
}

/** dir = +1 next, -1 previous; wraps around. */
export function cycleTab(dir: 1 | -1) {
  const s = useApp.getState();
  if (s.order.length === 0) return;
  const cur =
    s.screen === "session" && s.activeSessionId != null
      ? s.order.indexOf(s.activeSessionId)
      : -1;
  const next =
    cur < 0
      ? dir > 0
        ? 0
        : s.order.length - 1
      : (cur + dir + s.order.length) % s.order.length;
  s.setActive(s.order[next]);
}

export function switchToTab(index: number) {
  const s = useApp.getState();
  const id = index >= 8 ? s.order[s.order.length - 1] : s.order[index];
  if (id != null) s.setActive(id);
}

export async function saveDeviceProfile(id: SessionId) {
  const s = useApp.getState().sessions[id];
  if (!s?.device || s.info.config.transport.type !== "serial") return;
  const { type: _type, ...serial } = s.info.config.transport;
  await api
    .saveProfile({
      key: s.device,
      serial,
      framing:
        s.info.config.framing ?? useApp.getState().settings!.defaultFraming,
      view: s.view,
      lastUsed: Date.now() * 1000,
    })
    .catch(() => {});
}

function safeName(s: string) {
  return s.replace(/[^\w.-]+/g, "_").replace(/^_+|_+$/g, "") || "log";
}

const EXT: Record<LogFormat, string> = { txt: "txt", csv: "csv", bin: "bin" };

export async function exportLog(id: SessionId, format: LogFormat) {
  const s = useApp.getState().sessions[id];
  if (!s) return;
  try {
    const path = await pickSavePath(
      `${safeName(s.info.name)}-${fileStamp()}.${EXT[format]}`,
      [{ name: format.toUpperCase(), extensions: [EXT[format]] }],
    );
    if (!path) return;
    const n = await api.logExport(id, path, format);
    toast(t("log.exported", { n, path }), "success");
  } catch (e) {
    toast(describeError(e, t), "error");
  }
}

export async function startFileLog(id: SessionId) {
  const s = useApp.getState().sessions[id];
  if (!s) return;
  try {
    const path = await pickSavePath(
      `${safeName(s.info.name)}-${fileStamp()}.txt`,
      [
        { name: "Text", extensions: ["txt"] },
        { name: "CSV", extensions: ["csv"] },
      ],
    );
    if (!path) return;
    const format: LogFormat = path.toLowerCase().endsWith(".csv")
      ? "csv"
      : "txt";
    await api.startFileLog(id, path, format);
    useApp.getState().patchSession(id, { fileLog: path });
    toast(t("log.fileStarted", { path }), "success");
  } catch (e) {
    toast(describeError(e, t), "error");
  }
}

export async function stopFileLog(id: SessionId) {
  try {
    await api.stopFileLog(id);
  } catch {
    /* already stopped */
  }
  useApp.getState().patchSession(id, { fileLog: null });
  toast(t("log.fileStopped"));
}

// Expose `connect` as the store action other modules use (useApp.getState().openSession).
useApp.setState({ openSession: (config: SessionConfig) => connect(config) });
