// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { PortInfo, TransportConfig } from "../api/types";
import {
  buildComShareTransport,
  buildShareNet,
  buildVirtualShareTransport,
  defaultNetVirtualPath,
  defaultShareTargetPref,
  formVirtualPath,
  isShare,
  LOCAL_TARGET,
  matchesShareFilter,
  newStartupId,
  shareCopyAddress,
  shareFilterOptions,
  shareKind,
  shareLocalLabel,
  shareLocalName,
  shareNetLabel,
  shareNetPeers,
  sharePeerColor,
  shareRoute,
  shareRouteWidth,
  shareTarget,
  shareTargetValue,
  shareTitle,
  shareVirtualPath,
  validateComShare,
  validateVirtualShare,
  type ComShareForm,
  type ShareNetForm,
  type VirtualShareForm,
} from "./share";
import { transportPorts } from "./monitor";
import { share } from "../i18n/share";
import { monitor } from "../i18n/monitor";
import { core } from "../i18n/core";

const server = (p: Partial<{ bind: string; port: number; maxClients: number }> = {}) =>
  ({ mode: "tcpServer", port: 5000, ...p }) as const;
const client = (host = "192.168.1.50", port = 4001) => ({ mode: "tcpClient", host, port }) as const;

const comShare: TransportConfig = {
  type: "serialShare",
  device: { port: "COM3", baud: 115200 },
  net: server(),
};
const vShare: TransportConfig = {
  type: "virtualShare",
  virtualPort: "/tmp/portlab-net-192.168.1.50-4001",
  net: client(),
};

const netForm = (p: Partial<ShareNetForm> = {}): ShareNetForm => ({
  role: "server",
  listenPort: "5000",
  bind: "0.0.0.0",
  maxClients: "8",
  host: "",
  port: "5000",
  ...p,
});
const comForm = (p: Partial<ComShareForm> = {}): ComShareForm => ({
  baud: "115200",
  dataBits: 8,
  parity: "none",
  stopBits: 1,
  flow: "none",
  device: "COM3",
  net: netForm(),
  rfc2217: false,
  localName: "Device",
  ...p,
});
const vForm = (p: Partial<VirtualShareForm> = {}): VirtualShareForm => ({
  baud: "9600",
  dataBits: 8,
  parity: "even",
  stopBits: 1,
  flow: "none",
  net: netForm({ role: "client", host: "192.168.1.50", port: "4001" }),
  rfc2217: true,
  localName: "Program",
  virtualPath: "",
  winPort: "",
  ...p,
});

describe("share kinds and names", () => {
  it("recognises share transports", () => {
    expect(shareKind(comShare)).toBe("com");
    expect(shareKind(vShare)).toBe("virtual");
    expect(shareKind({ type: "serial", port: "COM3", baud: 9600 })).toBeNull();
    expect(shareKind(undefined)).toBeNull();
    expect(isShare(comShare)).toBe(true);
  });

  it("defaults the local side name", () => {
    expect(shareLocalName(comShare)).toBe("Device");
    expect(shareLocalName(vShare)).toBe("Program");
    expect(shareLocalName({ ...comShare, localName: "  PLC " } as TransportConfig)).toBe("PLC");
    expect(shareLocalName({ type: "udp", bind: "0.0.0.0", localPort: 1 })).toBe("");
  });
});

describe("network labels and addresses", () => {
  it("labels the network side", () => {
    expect(shareNetLabel(server())).toBe("TCP :5000");
    expect(shareNetLabel(server({ bind: "127.0.0.1" }))).toBe("TCP 127.0.0.1:5000");
    expect(shareNetLabel(client())).toBe("192.168.1.50:4001");
    expect(shareNetLabel(client("fe80::1", 23))).toBe("[fe80::1]:23");
  });

  it("gives an address to copy", () => {
    expect(shareCopyAddress(server())).toBe("localhost:5000");
    expect(shareCopyAddress(server({ bind: "127.0.0.1" }), true)).toBe("rfc2217://127.0.0.1:5000");
    expect(shareCopyAddress(client())).toBe("192.168.1.50:4001");
  });

  it("builds default virtual paths like the backend", () => {
    expect(defaultNetVirtualPath(client())).toBe("/tmp/portlab-net-192.168.1.50-4001");
    expect(defaultNetVirtualPath(server({ port: 4001 }))).toBe("/tmp/portlab-net-4001");
    expect(defaultNetVirtualPath(client("meter.local", 23))).toBe("/tmp/portlab-net-meter.local-23");
    expect(defaultNetVirtualPath(client("fe80::1", 23))).toBe("/tmp/portlab-net-fe80_1-23");
    expect(defaultNetVirtualPath(client("  ", 23))).toBe("/tmp/portlab-net-host-23");
    expect(formVirtualPath(netForm({ role: "client", host: "10.0.0.7", port: "x" }))).toBe("/tmp/portlab-net-10.0.0.7-4001");
    expect(formVirtualPath(netForm({ role: "server", listenPort: "7000" }))).toBe("/tmp/portlab-net-7000");
  });

  it("finds the virtual path and local label", () => {
    expect(shareVirtualPath(vShare)).toBe("/tmp/portlab-net-192.168.1.50-4001");
    expect(shareVirtualPath({ ...vShare, virtualPort: "CNCB0" } as TransportConfig)).toBeNull();
    expect(shareVirtualPath(comShare)).toBeNull();
    expect(shareLocalLabel(comShare as Parameters<typeof shareLocalLabel>[0])).toBe("COM3");
    expect(shareLocalLabel({ type: "serialShare", device: { port: "/dev/cu.usbserial-1", baud: 9600 }, net: server() })).toBe(
      "cu.usbserial-1",
    );
  });

  it("titles tabs", () => {
    const ports = [{ name: "COM3", kind: "usb", friendlyName: "ESP32 (CP2102)" }] as PortInfo[];
    expect(shareTitle(comShare, ports)).toBe("ESP32 (CP2102) ⇄ TCP :5000");
    expect(shareTitle(comShare)).toBe("COM3 ⇄ TCP :5000");
    expect(shareTitle(vShare)).toBe("192.168.1.50:4001 ⇄ portlab-net-192.168.1.50-4001");
  });

  it("lists held ports for in-use checks", () => {
    expect(transportPorts(comShare)).toEqual(["COM3"]);
    expect(transportPorts(vShare)).toEqual([]);
    expect(transportPorts({ ...vShare, virtualPort: "CNCB0" } as TransportConfig)).toEqual(["CNCB0"]);
  });
});

describe("routes, colors, filters", () => {
  it("never gives a network peer the local color", () => {
    for (const p of ["192.168.1.20:51734", "192.168.1.31:50112", "10.0.0.1:1", "x"]) {
      expect(sharePeerColor(p)).not.toBe("teal");
      expect(sharePeerColor(p)).toBe(sharePeerColor(p));
    }
  });

  it("routes frames", () => {
    expect(shareRoute("rx", "Device", "Device", "clients")).toEqual({ from: "Device", to: "clients", color: "teal", injected: false });
    expect(shareRoute("rx", "1.2.3.4:5", "Device", "clients")).toMatchObject({ from: "1.2.3.4:5", to: "Device", injected: false });
    expect(shareRoute("tx", "Device", "Device", "clients")).toEqual({ from: null, to: "Device", color: "teal", injected: true });
    expect(shareRoute("tx", "1.2.3.4:5", "Device", "clients")).toMatchObject({ from: null, to: "1.2.3.4:5", injected: true });
    expect(shareRoute("tx", undefined, "Device", "clients")).toEqual({ from: null, to: "clients", color: "accent", injected: true });
  });

  it("sizes the route column", () => {
    expect(shareRouteWidth("Device", [], "clients", "You")).toBe(16);
    expect(shareRouteWidth("Device", ["192.168.100.200:65535"], "clients", "You")).toBe(45);
    expect(shareRouteWidth("D", ["x".repeat(60)], "clients", "You")).toBe(48);
  });

  it("separates network peers from the local side", () => {
    expect(shareNetPeers(["Device", "a:1", "b:2"], "Device")).toEqual(["a:1", "b:2"]);
  });

  it("offers per-peer filters only with several peers", () => {
    expect(shareFilterOptions(["Device", "a:1"], "Device")).toEqual(["all", "local", "network", "injected"]);
    expect(shareFilterOptions(["Device", "a:1", "b:2"], "Device")).toEqual(["all", "local", "network", "peer:a:1", "peer:b:2", "injected"]);
  });

  it("filters frames by sender", () => {
    expect(matchesShareFilter("rx", "Device", "local", "Device")).toBe(true);
    expect(matchesShareFilter("rx", "a:1", "local", "Device")).toBe(false);
    expect(matchesShareFilter("rx", "a:1", "network", "Device")).toBe(true);
    expect(matchesShareFilter("rx", "a:1", "peer:a:1", "Device")).toBe(true);
    expect(matchesShareFilter("rx", "b:2", "peer:a:1", "Device")).toBe(false);
    expect(matchesShareFilter("tx", "a:1", "network", "Device")).toBe(false);
    expect(matchesShareFilter("tx", "a:1", "injected", "Device")).toBe(true);
    expect(matchesShareFilter("tx", undefined, "all", "Device")).toBe(true);
  });
});

describe("send target", () => {
  it("defaults to the device", () => {
    expect(defaultShareTargetPref("com")).toBe(LOCAL_TARGET);
    expect(defaultShareTargetPref("virtual")).toBe("all");
  });

  it("resolves preferences", () => {
    const peers = ["Device", "a:1"];
    expect(shareTarget(LOCAL_TARGET, "com", "Device", peers)).toEqual({ kind: "peer", addr: "Device" });
    expect(shareTarget("all", "com", "Device", peers)).toEqual({ kind: "all" });
    expect(shareTarget("a:1", "com", "Device", peers)).toEqual({ kind: "peer", addr: "a:1" });
    // A peer that left falls back to the default.
    expect(shareTarget("gone:9", "com", "Device", peers)).toEqual({ kind: "peer", addr: "Device" });
    expect(shareTarget("gone:9", "virtual", "Program", ["Program"])).toEqual({ kind: "all" });
    expect(shareTargetValue({ kind: "peer", addr: "Device" }, "Device")).toBe(LOCAL_TARGET);
    expect(shareTargetValue({ kind: "all" }, "Device")).toBe("all");
    expect(shareTargetValue({ kind: "peer", addr: "a:1" }, "Device")).toBe("a:1");
  });
});

describe("start form", () => {
  it("validates a COM share", () => {
    expect(validateComShare(comForm())).toEqual({});
    expect(validateComShare(comForm({ device: null }))).toEqual({ device: "share.err.pickDevice" });
    expect(validateComShare(comForm({ baud: "12" })).baud).toBe("valid.baudInvalid");
    expect(validateComShare(comForm({ net: netForm({ listenPort: "70000" }) })).listenPort).toBe("valid.portRange");
    expect(validateComShare(comForm({ net: netForm({ maxClients: "0" }) })).maxClients).toBe("share.err.maxClients");
    expect(validateComShare(comForm({ net: netForm({ maxClients: "" }) }))).toEqual({});
    expect(validateComShare(comForm({ net: netForm({ role: "client", host: "", port: "5000" }) })).host).toBe(
      "valid.hostRequired",
    );
    expect(validateComShare(comForm({ localName: "10.0.0.1:80" })).localName).toBe("share.err.nameReserved");
    expect(validateComShare(comForm({ localName: "" }))).toEqual({});
  });

  it("validates a virtual share", () => {
    expect(validateVirtualShare(vForm(), "mac")).toEqual({});
    expect(validateVirtualShare(vForm({ virtualPath: "tmp/x" }), "linux").virtualPort).toBe("share.err.pathAbsolute");
    expect(validateVirtualShare(vForm({ virtualPath: "/tmp/a b" }), "linux").virtualPort).toBe("mon.err.pathSpaces");
    expect(validateVirtualShare(vForm(), "windows").virtualPort).toBe("mon.err.pickVirtual");
    expect(validateVirtualShare(vForm({ winPort: "CNCB0" }), "windows")).toEqual({});
    expect(validateVirtualShare(vForm({ net: netForm({ role: "client", host: "1.2.3.999", port: "1" }) }), "mac").host).toBe(
      "valid.ipInvalid",
    );
  });

  it("builds configs", () => {
    expect(buildShareNet(netForm({ maxClients: "" }))).toEqual({ mode: "tcpServer", bind: "0.0.0.0", port: 5000, maxClients: 8 });
    expect(buildShareNet(netForm({ role: "client", host: " h ", port: "23" }))).toEqual({ mode: "tcpClient", host: "h", port: 23 });
    expect(buildComShareTransport(comForm({ rfc2217: true, localName: " " }))).toEqual({
      type: "serialShare",
      device: { port: "COM3", baud: 115200, dataBits: 8, parity: "none", stopBits: 1, flow: "none" },
      net: { mode: "tcpServer", bind: "0.0.0.0", port: 5000, maxClients: 8 },
      rfc2217: true,
      localName: "Device",
    });
    const v = buildVirtualShareTransport(vForm(), "mac");
    expect(v.virtualPort).toBe("/tmp/portlab-net-192.168.1.50-4001");
    expect(v.line).toEqual({ port: "", baud: 9600, dataBits: 8, parity: "even", stopBits: 1, flow: "none" });
    expect(v.rfc2217).toBe(true);
    expect(buildVirtualShareTransport(vForm({ virtualPath: " /tmp/meter " }), "linux").virtualPort).toBe("/tmp/meter");
    expect(buildVirtualShareTransport(vForm({ winPort: "CNCB0", virtualPath: "/x" }), "windows").virtualPort).toBe("CNCB0");
  });

  it("makes unique startup ids", () => {
    const a = newStartupId();
    expect(a).toMatch(/\S{8,}/);
    expect(newStartupId()).not.toBe(a);
  });
});

describe("share i18n", () => {
  it("has the same keys and placeholders in en and vi", () => {
    expect(Object.keys(share.vi).sort()).toEqual(Object.keys(share.en).sort());
    const vars = (s: string) => (s.match(/\{[a-z]+\}/gi) ?? []).sort().join(",");
    expect(Object.keys(share.en).filter((k) => vars(share.en[k]) !== vars(share.vi[k]))).toEqual([]);
  });

  it("defines every error key the validators return", () => {
    const all = { ...core.en, ...monitor.en, ...share.en };
    const keys = new Set<string>();
    const forms = [
      validateComShare(comForm({ device: null, baud: "", localName: "all", net: netForm({ listenPort: "", maxClients: "99" }) })),
      validateComShare(comForm({ net: netForm({ role: "client", host: "bad host", port: "x" }) })),
      validateVirtualShare(vForm({ virtualPath: "rel" }), "mac"),
      validateVirtualShare(vForm({ virtualPath: "/a b" }), "mac"),
      validateVirtualShare(vForm(), "windows"),
    ];
    for (const e of forms) for (const k of Object.values(e)) keys.add(k!);
    expect([...keys].filter((k) => !(k in all))).toEqual([]);
    expect(keys.size).toBeGreaterThan(6);
  });
});
