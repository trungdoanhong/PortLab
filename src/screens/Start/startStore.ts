// Start screen form state, kept outside the component so it survives screen switches.
import { create } from "zustand";
import type { BaudDetectResult, DeviceProfile, FlowControl, Framing, Parity } from "../../api/types";
import {
  DEFAULT_A_NAME,
  DEFAULT_APP_NAME,
  DEFAULT_B_NAME,
  DEFAULT_DEVICE_NAME,
  type MonitorKind,
  type ProxyForm,
  type TapForm,
} from "../../lib/monitor";
import {
  BIND_ALL,
  DEFAULT_MAX_CLIENTS,
  DEFAULT_SHARE_LOCAL,
  DEFAULT_SHARE_SERVER_PORT,
  DEFAULT_VSHARE_LOCAL,
  DEFAULT_VSHARE_PORT,
  type ComShareForm,
  type ShareKind,
  type ShareNetForm,
  type VirtualShareForm,
} from "../../lib/share";

export type NetType = "tcpClient" | "tcpServer" | "udp";
export type Tri = "default" | "on" | "off";

export interface NetForm {
  type: NetType;
  host: string;
  port: string;
  autoReconnect: boolean;
  connectTimeoutMs: string;
  bind: string;
  serverPort: string;
  maxClients: string;
  udpBind: string;
  udpLocalPort: string;
  udpRemoteHost: string;
  udpRemotePort: string;
  broadcast: boolean;
}

export const DEFAULT_NET: NetForm = {
  type: "tcpClient",
  host: "192.168.4.1",
  port: "8080",
  autoReconnect: true,
  connectTimeoutMs: "5000",
  bind: "0.0.0.0",
  serverPort: "5000",
  maxClients: "8",
  udpBind: "0.0.0.0",
  udpLocalPort: "5001",
  udpRemoteHost: "",
  udpRemotePort: "",
  broadcast: false,
};

export type StartTab = "serial" | "network" | "monitor" | "share";

export interface MonitorForm {
  mode: MonitorKind;
  proxy: ProxyForm;
  tap: TapForm;
  /** The user edited the virtual path (otherwise it follows the selected device). */
  virtualTouched: boolean;
  showAdvanced: boolean;
  /** null = monitor default (gap-based, see MONITOR_FRAMING). */
  framing: Framing | null;
}

/** Monitors group bytes by the pause between them: one frame per message on each side. */
export const MONITOR_FRAMING: Framing = { mode: "timeout", ms: 20 };

const LINE_DEFAULTS = { baud: "9600", dataBits: 8, parity: "none" as Parity, stopBits: 1, flow: "none" as FlowControl };

export const DEFAULT_MONITOR: MonitorForm = {
  mode: "proxy",
  proxy: {
    ...LINE_DEFAULTS,
    device: null,
    appName: DEFAULT_APP_NAME,
    deviceName: DEFAULT_DEVICE_NAME,
    mirror: true,
    virtualPath: "",
    winPort: "",
  },
  tap: { ...LINE_DEFAULTS, a: null, b: null, aName: DEFAULT_A_NAME, bName: DEFAULT_B_NAME },
  virtualTouched: false,
  showAdvanced: false,
  framing: null,
};

function loadMonitor(): MonitorForm {
  try {
    const raw = localStorage.getItem("portlab.start.monitor");
    if (!raw) return DEFAULT_MONITOR;
    const v = JSON.parse(raw) as Partial<MonitorForm>;
    return {
      ...DEFAULT_MONITOR,
      ...v,
      proxy: { ...DEFAULT_MONITOR.proxy, ...v.proxy },
      tap: { ...DEFAULT_MONITOR.tap, ...v.tap },
      showAdvanced: false,
    };
  } catch {
    return DEFAULT_MONITOR;
  }
}

export interface ShareStartForm {
  mode: ShareKind;
  com: ComShareForm;
  virt: VirtualShareForm;
  /** The user edited the virtual path (otherwise it follows the network side). */
  virtualTouched: boolean;
  /** Session name; "" = automatic ("COM3 ⇄ TCP :5000"). */
  name: string;
  autoStart: boolean;
  showAdvanced: boolean;
  /** null = MONITOR_FRAMING (gap-based: one frame per message from each side). */
  framing: Framing | null;
}

const shareNet = (p: Partial<ShareNetForm>): ShareNetForm => ({
  role: "server",
  listenPort: String(DEFAULT_SHARE_SERVER_PORT),
  bind: BIND_ALL,
  maxClients: String(DEFAULT_MAX_CLIENTS),
  host: "",
  port: String(DEFAULT_SHARE_SERVER_PORT),
  ...p,
});

export const DEFAULT_SHARE: ShareStartForm = {
  mode: "com",
  com: {
    ...LINE_DEFAULTS,
    baud: "115200",
    device: null,
    net: shareNet({}),
    rfc2217: false,
    localName: DEFAULT_SHARE_LOCAL,
  },
  virt: {
    ...LINE_DEFAULTS,
    baud: "9600",
    net: shareNet({
      role: "client",
      host: "192.168.1.50",
      port: String(DEFAULT_VSHARE_PORT),
      listenPort: String(DEFAULT_VSHARE_PORT),
    }),
    rfc2217: false,
    localName: DEFAULT_VSHARE_LOCAL,
    virtualPath: "",
    winPort: "",
  },
  virtualTouched: false,
  name: "",
  autoStart: false,
  showAdvanced: false,
  framing: null,
};

function loadShare(): ShareStartForm {
  try {
    const raw = localStorage.getItem("portlab.start.share");
    if (!raw) return DEFAULT_SHARE;
    const v = JSON.parse(raw) as Partial<ShareStartForm>;
    return {
      ...DEFAULT_SHARE,
      ...v,
      com: { ...DEFAULT_SHARE.com, ...v.com, net: { ...DEFAULT_SHARE.com.net, ...v.com?.net } },
      virt: { ...DEFAULT_SHARE.virt, ...v.virt, net: { ...DEFAULT_SHARE.virt.net, ...v.virt?.net } },
      // One-off choices: not remembered between shares.
      name: "",
      autoStart: false,
      showAdvanced: false,
    };
  } catch {
    return DEFAULT_SHARE;
  }
}

function saveShare(f: ShareStartForm) {
  try {
    localStorage.setItem("portlab.start.share", JSON.stringify(f));
  } catch {
    /* ignore */
  }
}

export interface DetectState {
  status: "idle" | "running" | "done" | "error";
  port?: string;
  result?: BaudDetectResult;
  error?: string;
}

export interface StartState {
  tab: StartTab;
  selected: string | null;
  /** user explicitly picked a card (disables auto-selection) */
  userPicked: boolean;
  baud: string;
  baudSource: "default" | "profile" | "detected" | "manual";
  detect: DetectState;
  dataBits: number;
  parity: Parity;
  stopBits: number;
  flow: FlowControl;
  dtr: Tri;
  rts: Tri;
  framing: Framing | null;
  netFraming: Framing | null;
  showAdvanced: boolean;
  showNetAdvanced: boolean;
  net: NetForm;
  /** portName → profile (null = none saved) */
  profiles: Record<string, DeviceProfile | null>;
  connecting: boolean;
  error: string | null;
  /** Info shown above the form (e.g. "pick a device for template X"). */
  notice: string | null;
  /** The selected port was typed by hand (virtual/PTY ports are often not listed). */
  manual: boolean;
  manualOpen: boolean;
  mon: MonitorForm;
  share: ShareStartForm;
  set(p: Partial<StartState>): void;
  setNet(p: Partial<NetForm>): void;
  setMon(p: Partial<MonitorForm>): void;
  setProxy(p: Partial<ProxyForm>): void;
  setTap(p: Partial<TapForm>): void;
  setShare(p: Partial<ShareStartForm>): void;
  setComShare(p: Partial<ComShareForm>): void;
  setVirtShare(p: Partial<VirtualShareForm>): void;
}

function saveMonitor(m: MonitorForm) {
  try {
    localStorage.setItem("portlab.start.monitor", JSON.stringify(m));
  } catch {
    /* ignore */
  }
}

function loadNet(): NetForm {
  try {
    const raw = localStorage.getItem("portlab.start.net");
    return raw ? { ...DEFAULT_NET, ...JSON.parse(raw) } : DEFAULT_NET;
  } catch {
    return DEFAULT_NET;
  }
}

export const useStart = create<StartState>()((set) => ({
  tab: "serial",
  selected: null,
  userPicked: false,
  baud: "115200",
  baudSource: "default",
  detect: { status: "idle" },
  dataBits: 8,
  parity: "none",
  stopBits: 1,
  flow: "none",
  dtr: "default",
  rts: "default",
  framing: null,
  netFraming: null,
  showAdvanced: false,
  showNetAdvanced: false,
  net: loadNet(),
  profiles: {},
  connecting: false,
  error: null,
  notice: null,
  manual: false,
  manualOpen: false,
  mon: loadMonitor(),
  share: loadShare(),
  set: (p) => set(p),
  setShare: (p) =>
    set((s) => {
      const share = { ...s.share, ...p };
      saveShare(share);
      return { share, error: null };
    }),
  setComShare: (p) =>
    set((s) => {
      const share = { ...s.share, com: { ...s.share.com, ...p } };
      saveShare(share);
      return { share, error: null };
    }),
  setVirtShare: (p) =>
    set((s) => {
      const share = { ...s.share, virt: { ...s.share.virt, ...p } };
      saveShare(share);
      return { share, error: null };
    }),
  setMon: (p) =>
    set((s) => {
      const mon = { ...s.mon, ...p };
      saveMonitor(mon);
      return { mon, error: null };
    }),
  setProxy: (p) =>
    set((s) => {
      const mon = { ...s.mon, proxy: { ...s.mon.proxy, ...p } };
      saveMonitor(mon);
      return { mon, error: null };
    }),
  setTap: (p) =>
    set((s) => {
      const mon = { ...s.mon, tap: { ...s.mon.tap, ...p } };
      saveMonitor(mon);
      return { mon, error: null };
    }),
  setNet: (p) =>
    set((s) => {
      const net = { ...s.net, ...p };
      try {
        localStorage.setItem("portlab.start.net", JSON.stringify(net));
      } catch {
        /* ignore */
      }
      return { net, error: null };
    }),
}));

export const COMMON_BAUDS = [300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 74880, 115200, 230400, 250000, 460800, 500000, 921600, 1000000, 2000000];

/** Prefill the serial form from a config (used when a template has no port chosen). */
export function prefillSerial(cfg: SerialConfigLike, framing: Framing | null, notice: string | null) {
  const tri = (v: boolean | null | undefined): Tri => (v == null ? "default" : v ? "on" : "off");
  useStart.setState({
    tab: "serial",
    selected: null,
    userPicked: false,
    manual: false,
    baud: String(cfg.baud || 115200),
    baudSource: "manual",
    detect: { status: "idle" },
    dataBits: cfg.dataBits ?? 8,
    parity: cfg.parity ?? "none",
    stopBits: cfg.stopBits ?? 1,
    flow: cfg.flow ?? "none",
    dtr: tri(cfg.dtr),
    rts: tri(cfg.rts),
    framing,
    error: null,
    notice,
  });
}

interface SerialConfigLike {
  baud: number;
  dataBits?: number;
  parity?: Parity;
  stopBits?: number;
  flow?: FlowControl;
  dtr?: boolean | null;
  rts?: boolean | null;
}
