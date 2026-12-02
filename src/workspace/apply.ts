// Pure workspace logic: normalization, device resolution, snapshot, merge.
// No React / store / API imports so it can be unit-tested in isolation.

import type {
  AutoResponseRule,
  DeviceKey,
  HighlightRule,
  Macro,
  PortInfo,
  SessionConfig,
  SessionInfo,
  ViewSettings,
  Workspace,
  WorkspaceSession,
} from "../api/types";
import { WORKSPACE_SCHEMA } from "../api/types";

export const WORKSPACE_EXT = ".portlab.json";

function isObj(x: unknown): x is Record<string, unknown> {
  return typeof x === "object" && x !== null && !Array.isArray(x);
}
function arr<T>(x: unknown, ok: (v: unknown) => boolean): T[] {
  return Array.isArray(x) ? (x.filter(ok) as T[]) : [];
}

/** Accept anything that looks like a workspace; fill defaults. Throws on garbage. */
export function normalizeWorkspace(raw: unknown, fallbackName: string): Workspace {
  if (!isObj(raw)) throw new Error("invalid workspace");
  const hasAny = ["sessions", "macros", "highlights", "autoResponses", "decoders", "layout", "schema", "name"].some(
    (k) => k in raw,
  );
  if (!hasAny) throw new Error("invalid workspace");
  return {
    schema: typeof raw.schema === "number" ? raw.schema : WORKSPACE_SCHEMA,
    name: typeof raw.name === "string" && raw.name.trim() ? raw.name : fallbackName,
    description: typeof raw.description === "string" ? raw.description : null,
    sessions: arr<WorkspaceSession>(raw.sessions, (s) => isObj(s) && isObj(s.config) && isObj(s.config.transport)),
    macros: arr<Macro>(raw.macros, (m) => isObj(m) && typeof m.id === "string" && isObj(m.payload)),
    highlights: arr<HighlightRule>(raw.highlights, (h) => isObj(h) && typeof h.id === "string" && typeof h.pattern === "string"),
    autoResponses: arr<AutoResponseRule>(
      raw.autoResponses,
      (r) => isObj(r) && typeof r.id === "string" && typeof r.pattern === "string" && isObj(r.response),
    ),
    decoders: arr<string>(raw.decoders, (d) => typeof d === "string"),
    layout: raw.layout ?? null,
  };
}

export function deviceKeyForPort(ports: PortInfo[], portName: string): DeviceKey | null {
  const p = ports.find((x) => x.name === portName);
  if (!p) return { vid: null, pid: null, serialNumber: null, port: portName };
  return { vid: p.vid ?? null, pid: p.pid ?? null, serialNumber: p.serialNumber ?? null, port: p.name };
}

export type DeviceMatch = "serial" | "vidpid" | "name" | "none";

/** Find the port for a saved device: exact USB serial number → unique VID:PID (or
 *  VID:PID + same name) → same port name → keep the saved name ("none"). */
export function resolveSerialPort(
  device: DeviceKey | null | undefined,
  savedPort: string,
  ports: PortInfo[],
): { port: string; match: DeviceMatch } {
  if (device && device.vid != null && device.pid != null) {
    const same = ports.filter((p) => p.vid === device.vid && p.pid === device.pid);
    if (device.serialNumber) {
      const exact = same.find((p) => p.serialNumber === device.serialNumber);
      if (exact) return { port: exact.name, match: "serial" };
    }
    const byName = same.find((p) => p.name === savedPort || p.name === device.port);
    if (byName) return { port: byName.name, match: "vidpid" };
    const withoutSerial = device.serialNumber ? same.filter((p) => !p.serialNumber) : same;
    if (withoutSerial.length === 1) return { port: withoutSerial[0].name, match: "vidpid" };
  }
  const named = ports.find((p) => p.name === savedPort) ?? (device?.port ? ports.find((p) => p.name === device.port) : undefined);
  if (named) return { port: named.name, match: "name" };
  return { port: savedPort || device?.port || "", match: "none" };
}

export interface SessionToOpen {
  config: SessionConfig;
  view?: ViewSettings;
  match: DeviceMatch | "network";
  index: number;
}

export function resolveSessionConfig(s: WorkspaceSession, ports: PortInfo[]): { config: SessionConfig; match: DeviceMatch | "network" } {
  const t = s.config.transport;
  if (t.type !== "serial") return { config: s.config, match: "network" };
  const r = resolveSerialPort(s.device, t.port, ports);
  return { config: { ...s.config, transport: { ...t, port: r.port } }, match: r.match };
}

export interface OpenPlan {
  /** Ready to open. */
  open: SessionToOpen[];
  /** autoConnect serial sessions whose device the user must pick (template `port: ""`
   *  and no attached device matches its DeviceKey). Never opened automatically. */
  needsDevice: { index: number; config: SessionConfig }[];
}

/** Sessions flagged `autoConnect`, resolved against the currently attached ports. */
export function planSessions(ws: Workspace, ports: PortInfo[]): OpenPlan {
  const plan: OpenPlan = { open: [], needsDevice: [] };
  ws.sessions.forEach((s, index) => {
    if (!s.autoConnect) return;
    const r = resolveSessionConfig(s, ports);
    const tr = r.config.transport;
    if (tr.type === "serial") {
      const unspecified = s.config.transport.type === "serial" && !s.config.transport.port.trim();
      // A template without a port only opens when its DeviceKey found a real device.
      if (!tr.port.trim() || (unspecified && r.match === "none")) {
        plan.needsDevice.push({ index, config: r.config });
        return;
      }
    }
    plan.open.push({ ...r, view: s.view, index });
  });
  return plan;
}

/** Capture the currently open sessions (tab order) into the workspace. */
export function snapshotWorkspace(
  ws: Workspace,
  open: { info: SessionInfo; view: ViewSettings }[],
  ports: PortInfo[],
): Workspace {
  if (open.length === 0) return ws;
  const sessions: WorkspaceSession[] = open.map(({ info, view }, i) => {
    const t = info.config.transport;
    const prev = ws.sessions[i];
    const config: SessionConfig = { ...info.config, name: info.config.name ?? info.name };
    return {
      config,
      device: t.type === "serial" ? deviceKeyForPort(ports, t.port) : null,
      view,
      autoConnect: prev?.autoConnect ?? true,
    };
  });
  return { ...ws, sessions };
}

function uniqueIds<T extends { id: string }>(existing: T[], incoming: T[], prefix: string): T[] {
  const taken = new Set(existing.map((x) => x.id));
  const out: T[] = [];
  for (const item of incoming) {
    let id = item.id;
    let n = 2;
    while (taken.has(id)) id = `${item.id}-${prefix}${n++}`;
    taken.add(id);
    out.push(id === item.id ? item : { ...item, id });
  }
  return out;
}

/** Import = add the other file's macros, highlights, rules and decoders to the current workspace. */
export function mergeWorkspace(base: Workspace, other: Workspace): Workspace {
  const sameMacro = (a: Macro, b: Macro) => a.label === b.label && JSON.stringify(a.payload) === JSON.stringify(b.payload);
  const macros = other.macros.filter((m) => !base.macros.some((b) => sameMacro(b, m)));
  const highlights = other.highlights.filter((h) => !base.highlights.some((b) => b.pattern === h.pattern && b.kind === h.kind));
  const rules = other.autoResponses.filter(
    (r) => !base.autoResponses.some((b) => b.pattern === r.pattern && JSON.stringify(b.response) === JSON.stringify(r.response)),
  );
  return {
    ...base,
    macros: [...base.macros, ...uniqueIds(base.macros, macros, "i")],
    highlights: [...base.highlights, ...uniqueIds(base.highlights, highlights, "i")],
    autoResponses: [...base.autoResponses, ...uniqueIds(base.autoResponses, rules, "i")],
    decoders: [...base.decoders, ...other.decoders.filter((d) => !base.decoders.includes(d))],
  };
}

export function ensureWorkspaceExt(path: string): string {
  return /\.json$/i.test(path) ? path : `${path}${WORKSPACE_EXT}`;
}

export function baseName(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? path;
  return file.replace(/\.portlab\.json$/i, "").replace(/\.json$/i, "");
}

export function workspaceFileName(name: string): string {
  const cleaned = name.replace(/[\\/:*?"<>|]+/g, "-").trim() || "workspace";
  return `${cleaned}${WORKSPACE_EXT}`;
}

/** Does the workspace hold anything the user would lose? */
export function hasContent(ws: Workspace): boolean {
  return ws.macros.length > 0 || ws.autoResponses.length > 0 || ws.sessions.length > 0 || ws.layout != null;
}
