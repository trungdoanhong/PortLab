// OWNER: ui-core. Bootstrap + the single consumer of the core event stream.
//   frames  → frames.append (base64 decoded once)
//   state/stats/signals/peers/ports → zustand
//   every batch → dispatchCoreEvents (panels listen there)
//   events for sessions we have no tab for (opened by an AI assistant over MCP, another
//   window...) → debounced listSessions() → adopted as tabs with their log backfilled
import { api, b64ToBytes, type CoreEvent, type Frame, type SessionId, type SessionInfo, type SessionState } from "../api";
import { useApp, type SessionUi } from "./app";
import { frames, type FrameEntry } from "./frames";
import { dispatchCoreEvents } from "./events";
import { applySettings, DEFAULT_SETTINGS } from "./settings";
import { mergeFrameLists, sessionsToAdopt, shouldFocusAdopted, unknownSessionIds } from "../lib/sessionSync";
import { isMonitor } from "../lib/monitor";
import { isShare } from "../lib/share";
import "./monitor"; // notice events → toasts + per-session list

/** Highest seq seen per session (dedupe + lag re-sync). */
const lastSeq = new Map<SessionId, number>();
/** Latest state per session id, also for sessions not yet in the store (open race). */
const latestState = new Map<SessionId, { state: SessionState; message?: string | null }>();

let started = false;

export function getLatestState(id: SessionId) {
  return latestState.get(id);
}

export function toEntry(f: Frame): FrameEntry {
  const e: FrameEntry = { seq: f.seq, ts: f.ts, dir: f.dir, bytes: b64ToBytes(f.data) };
  if (f.peer) e.peer = f.peer;
  return e;
}

/** Append frames from the backend, skipping ones we already have. */
export function appendFrames(session: SessionId, list: Frame[]) {
  let last = lastSeq.get(session) ?? 0;
  const out: FrameEntry[] = [];
  for (const f of list) {
    if (f.seq <= last) continue;
    last = f.seq;
    out.push(toEntry(f));
  }
  lastSeq.set(session, last);
  frames.append(session, out);
  return out;
}

/** The tab for `id` is gone for good (closed by the user, replaced by a reconnect): stop
 *  tracking it and never adopt it again from stray events. */
export function forgetSession(id: SessionId) {
  lastSeq.delete(id);
  latestState.delete(id);
  dismissed.add(id);
  syncMisses.delete(id);
  pendingUnknown.delete(id);
}

/** Default view of monitor sessions (serial proxy / tap) and port shares. */
export const MONITOR_VIEW = { mode: "ascii", timestamps: "delta" } as const;

export function makeSessionUi(info: SessionInfo, extra?: Partial<SessionUi>): SessionUi {
  const settings = useApp.getState().settings ?? DEFAULT_SETTINGS;
  const latest = latestState.get(info.id);
  const view = { ...DEFAULT_SETTINGS.defaultView, ...settings.defaultView };
  // Monitors read best as a per-frame log: who sent what, and the gap since the previous frame.
  if (isMonitor(info.config.transport) || isShare(info.config.transport)) Object.assign(view, MONITOR_VIEW);
  return {
    info: latest ? { ...info, state: latest.state } : info,
    view,
    unread: 0,
    lastError: null,
    ...extra,
  };
}

function handleBatch(batch: CoreEvent[]) {
  const app = useApp.getState();
  const byFrame = new Map<SessionId, Frame[]>();
  let sessions: Record<SessionId, SessionUi> | null = null;
  let ports = app.ports;
  let newPorts = app.newPorts;
  let needResync = false;

  const edit = (id: SessionId, fn: (s: SessionUi) => SessionUi) => {
    const src = sessions ?? app.sessions;
    const cur = src[id];
    if (!cur) return;
    if (!sessions) sessions = { ...app.sessions };
    sessions[id] = fn(cur);
  };

  for (const e of batch) {
    switch (e.kind) {
      case "frame": {
        if (dismissed.has(e.session)) break;
        let list = byFrame.get(e.session);
        if (!list) byFrame.set(e.session, (list = []));
        list.push(e);
        break;
      }
      case "state":
        latestState.set(e.session, { state: e.state, message: e.message });
        edit(e.session, (s) => {
          const ended = e.state === "closed" || e.state === "error";
          return {
            ...s,
            info: { ...s.info, state: e.state, ...(ended ? { peers: [] } : {}) },
            lastError:
              e.state === "connected"
                ? null
                : e.state === "error" && e.message && !s.lastError
                  ? { code: "other", message: e.message }
                  : s.lastError,
          };
        });
        break;
      case "error":
        if (e.message.startsWith("lagged:")) {
          needResync = true;
          break;
        }
        if (e.session != null) edit(e.session, (s) => ({ ...s, lastError: { code: e.code, message: e.message } }));
        break;
      case "peerConnected":
        edit(e.session, (s) =>
          s.info.peers.includes(e.peer) ? s : { ...s, info: { ...s.info, peers: [...s.info.peers, e.peer] } },
        );
        break;
      case "peerDisconnected":
        edit(e.session, (s) => ({ ...s, info: { ...s.info, peers: s.info.peers.filter((p) => p !== e.peer) } }));
        break;
      case "signals":
        edit(e.session, (s) => ({ ...s, signals: e.signals }));
        break;
      case "stats":
        edit(e.session, (s) => ({ ...s, info: { ...s.info, stats: e.stats } }));
        break;
      case "portAdded":
        ports = [...ports.filter((p) => p.name !== e.port.name), e.port];
        if (!newPorts.includes(e.port.name)) newPorts = [...newPorts, e.port.name];
        break;
      case "portRemoved":
        ports = ports.filter((p) => p.name !== e.name);
        newPorts = newPorts.filter((n) => n !== e.name);
        break;
      default:
        break;
    }
  }

  // frames + unread counters
  const viewing = app.screen === "session" ? app.activeSessionId : null;
  for (const [id, list] of byFrame) {
    const added = appendFrames(id, list);
    if (id !== viewing) {
      let rx = 0;
      for (const f of added) if (f.dir === "rx") rx++;
      if (rx) edit(id, (s) => ({ ...s, unread: s.unread + rx }));
    }
  }

  if (sessions || ports !== app.ports || newPorts !== app.newPorts) {
    useApp.setState({ ...(sessions ? { sessions } : {}), ports, newPorts });
  }
  if (needResync) scheduleResync();
  const known = useApp.getState().sessions;
  const unknown = unknownSessionIds(batch, (id) => !!known[id], dismissed);
  if (unknown.length) requestSessionSync(unknown);
  dispatchCoreEvents(batch);
}

// ── sessions opened elsewhere (MCP / AI assistants) ──

/** Ids the user closed or replaced; never re-adopted. */
const dismissed = new Set<SessionId>();
/** Unknown ids waiting for a sync, and how many syncs did not find them. */
const pendingUnknown = new Set<SessionId>();
const syncMisses = new Map<SessionId, number>();
/** Opens started from this UI that have not reached the store yet (their events race the tab). */
let localOpens = 0;
let syncTimer: ReturnType<typeof setTimeout> | null = null;
let syncing = false;
const SYNC_DEBOUNCE_MS = 250;

/**
 * Mark an open from this UI as in flight. The returned function must be called once the tab
 * was added (or the open failed). While any is pending, session adoption waits, so a session
 * the user is opening never shows up twice.
 */
export function beginLocalOpen(): () => void {
  localOpens++;
  let done = false;
  return () => {
    if (done) return;
    done = true;
    localOpens = Math.max(0, localOpens - 1);
  };
}

/** Re-read the backend's session list soon and add tabs for sessions we don't show yet. */
export function requestSessionSync(ids?: readonly SessionId[]) {
  for (const id of ids ?? []) if (!dismissed.has(id)) pendingUnknown.add(id);
  if (syncTimer) return;
  syncTimer = setTimeout(() => {
    syncTimer = null;
    void syncSessions();
  }, SYNC_DEBOUNCE_MS);
}

async function syncSessions() {
  if (syncing || localOpens > 0 || !useApp.getState().ready) {
    requestSessionSync();
    return;
  }
  syncing = true;
  try {
    let infos: SessionInfo[];
    try {
      infos = await api.listSessions();
    } catch {
      return;
    }
    if (localOpens > 0) {
      // A local open started meanwhile; its tab may not be in the store yet.
      requestSessionSync();
      return;
    }
    const app = useApp.getState();
    const isKnown = (id: SessionId) => !!app.sessions[id];

    // Ids we saw events for but the backend doesn't list (already gone): give up after a few tries.
    const listed = new Set(infos.map((i) => i.id));
    for (const id of [...pendingUnknown]) {
      pendingUnknown.delete(id);
      if (isKnown(id) || listed.has(id) || dismissed.has(id)) continue;
      const n = (syncMisses.get(id) ?? 0) + 1;
      syncMisses.set(id, n);
      if (n >= 3) dropUnknown(id);
    }
    for (const info of infos) if (info.state === "closed" && !isKnown(info.id)) dropUnknown(info.id);

    const adopt = sessionsToAdopt(infos, isKnown, dismissed);
    if (!adopt.length) return;
    let focus = shouldFocusAdopted(app);
    for (const info of adopt) {
      syncMisses.delete(info.id);
      useApp.getState().addSession(makeSessionUi(info, adoptedExtra(info)), { activate: focus });
      focus = false;
      void backfill(info.id);
    }
  } finally {
    syncing = false;
  }
}

function dropUnknown(id: SessionId) {
  dismissed.add(id);
  pendingUnknown.delete(id);
  syncMisses.delete(id);
  lastSeq.delete(id);
  latestState.delete(id);
  frames.drop(id);
}

function adoptedExtra(info: SessionInfo): Partial<SessionUi> {
  const tr = info.config.transport;
  if (tr.type !== "serial") return {};
  const port = useApp.getState().ports.find((p) => p.name === tr.port);
  return {
    device: port
      ? { vid: port.vid ?? null, pid: port.pid ?? null, serialNumber: port.serialNumber ?? null, port: port.name }
      : null,
    dtr: tr.dtr ?? true,
    rts: tr.rts ?? true,
  };
}

/** Load the log an adopted session produced before we saw it, merged with what streamed in. */
async function backfill(id: SessionId) {
  const limit = Math.min(useApp.getState().settings?.maxLogFrames ?? DEFAULT_SETTINGS.maxLogFrames, 20_000);
  let list: Frame[];
  try {
    list = await api.logQuery({ session: id, limit });
  } catch {
    return;
  }
  if (dismissed.has(id) || !useApp.getState().sessions[id]) return;
  const merged = mergeFrameLists(frames.get(id), list.map(toEntry));
  frames.clear(id);
  frames.append(id, merged);
  const top = merged.length ? merged[merged.length - 1].seq : 0;
  lastSeq.set(id, Math.max(lastSeq.get(id) ?? 0, top));
}

let resyncTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleResync() {
  if (resyncTimer) return;
  resyncTimer = setTimeout(async () => {
    resyncTimer = null;
    await resync();
  }, 200);
}

/** Fetch frames we may have missed after the shell reported a lagged receiver. */
export async function resync() {
  const ids = useApp.getState().order;
  const limit = useApp.getState().settings?.maxLogFrames ?? DEFAULT_SETTINGS.maxLogFrames;
  await Promise.all(
    ids.map(async (id) => {
      try {
        const missed = await api.logQuery({ session: id, afterSeq: lastSeq.get(id) ?? 0, limit });
        appendFrames(id, missed);
      } catch {
        /* session may be gone */
      }
    }),
  );
  try {
    const infos = await api.listSessions();
    const app = useApp.getState();
    for (const info of infos) if (app.sessions[info.id]) app.patchInfo(info.id, { state: info.state, stats: info.stats, peers: info.peers });
  } catch {
    /* ignore */
  }
}

export async function refreshPorts() {
  try {
    const ports = await api.listPorts();
    useApp.getState().setPorts(ports);
  } catch {
    /* keep the previous list */
  }
}

/** Start once: settings, event stream, ports, existing sessions (e.g. after a webview reload). */
export async function bootstrap() {
  if (started) return;
  started = true;
  let settings = DEFAULT_SETTINGS;
  try {
    settings = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
  } catch {
    /* defaults */
  }
  applySettings(settings);
  useApp.setState({ settings });

  try {
    await api.subscribeEvents(handleBatch);
  } catch (e) {
    console.error("subscribeEvents failed", e);
  }

  const [ports, infos] = await Promise.all([
    api.listPorts().catch(() => []),
    api.listSessions().catch(() => [] as SessionInfo[]),
  ]);
  const sessions: Record<SessionId, SessionUi> = {};
  for (const info of infos) sessions[info.id] = makeSessionUi(info);
  const order = infos.map((i) => i.id);
  useApp.setState({
    ports,
    sessions,
    order,
    activeSessionId: order[0] ?? null,
    screen: order.length ? "session" : "start",
    ready: true,
  });
  // Backfill logs of sessions that survived a reload.
  const limit = Math.min(settings.maxLogFrames, 20_000);
  for (const id of order) {
    api
      .logQuery({ session: id, limit })
      .then((list) => appendFrames(id, list))
      .catch(() => {});
  }
}
