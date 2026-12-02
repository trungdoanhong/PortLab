// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { PortInfo, TransportConfig } from "../api/types";
import {
  buildProxyTransport,
  buildTapTransport,
  defaultVirtualPath,
  frameRoute,
  isCom0comPort,
  matchesSideFilter,
  monitorKind,
  monitorSides,
  monitorTitle,
  osFamily,
  portBasename,
  programPortPath,
  proxyTarget,
  routeWidth,
  sideColor,
  sideFilterOptions,
  sideIndex,
  transportPorts,
  validateProxy,
  validateTap,
  type ProxyForm,
  type TapForm,
} from "./monitor";
import { monitor } from "../i18n/monitor";
import { core } from "../i18n/core";
import { panels } from "../i18n/panels";
import { mcp } from "../i18n/mcp";

const line = { baud: "9600", dataBits: 8, parity: "none" as const, stopBits: 1, flow: "none" as const };
const proxyForm = (p: Partial<ProxyForm> = {}): ProxyForm => ({
  ...line,
  device: "/dev/cu.usbserial-0001",
  appName: "App",
  deviceName: "Device",
  mirror: true,
  virtualPath: "",
  winPort: "",
  ...p,
});
const tapForm = (p: Partial<TapForm> = {}): TapForm => ({ ...line, a: "COM3", b: "COM5", aName: "A", bName: "B", ...p });

const proxy: TransportConfig = {
  type: "serialProxy",
  device: { port: "COM3", baud: 9600 },
  virtualPort: "/tmp/portlab-COM3",
};
const tap: TransportConfig = { type: "serialTap", a: { port: "COM3", baud: 9600 }, b: { port: "COM5", baud: 9600 }, aName: "PLC", bName: "" };

describe("monitor sides", () => {
  it("knows the kind and default side names", () => {
    expect(monitorKind(proxy)).toBe("proxy");
    expect(monitorKind(tap)).toBe("tap");
    expect(monitorKind({ type: "serial", port: "COM1", baud: 9600 })).toBeNull();
    expect(monitorSides(proxy)).toEqual(["App", "Device"]);
    expect(monitorSides(tap)).toEqual(["PLC", "B"]);
    expect(monitorSides({ type: "udp", bind: "0.0.0.0", localPort: 1 })).toEqual([]);
  });

  it("maps sides to stable, distinct colors", () => {
    expect(sideIndex("App", ["App", "Device"])).toBe(0);
    expect(sideIndex("Device", ["App", "Device"])).toBe(1);
    expect(sideIndex("x", ["App", "Device"])).toBe(-1);
    expect(sideColor(0)).not.toBe(sideColor(1));
    expect(sideColor(-1)).toBeNull();
  });

  it("builds routes for received and injected frames", () => {
    const sides = ["App", "Device"];
    expect(frameRoute("rx", "App", sides)).toEqual({ from: "App", to: "Device", color: sideColor(0), injected: false });
    expect(frameRoute("rx", "Device", sides)).toEqual({ from: "Device", to: "App", color: sideColor(1), injected: false });
    expect(frameRoute("tx", "App", sides)).toEqual({ from: null, to: "App", color: sideColor(0), injected: true });
    // no target = the device side
    expect(frameRoute("tx", undefined, sides)?.to).toBe("Device");
    expect(frameRoute("rx", "App", [])).toBeNull();
    expect(routeWidth(sides, "You")).toBeGreaterThanOrEqual("Device → Device".length);
  });

  it("filters by side", () => {
    const sides = ["App", "Device"];
    expect(matchesSideFilter("rx", "App", "side0", sides)).toBe(true);
    expect(matchesSideFilter("rx", "Device", "side0", sides)).toBe(false);
    expect(matchesSideFilter("tx", "App", "side0", sides)).toBe(false);
    expect(matchesSideFilter("tx", "Device", "injected", sides)).toBe(true);
    expect(matchesSideFilter("rx", "Device", "all", sides)).toBe(true);
    expect(sideFilterOptions("tap")).not.toContain("injected");
    expect(sideFilterOptions("proxy")).toContain("injected");
  });

  it("targets the device side by default", () => {
    expect(proxyTarget("all", ["App", "Device"])).toEqual({ kind: "peer", addr: "Device" });
    expect(proxyTarget("App", ["App", "Device"])).toEqual({ kind: "peer", addr: "App" });
    expect(proxyTarget("192.168.1.2:80", ["App", "Device"])).toEqual({ kind: "peer", addr: "Device" });
  });
});

describe("ports and paths", () => {
  it("lists the real ports a transport holds", () => {
    expect(transportPorts(proxy)).toEqual(["COM3"]);
    expect(transportPorts(tap)).toEqual(["COM3", "COM5"]);
    expect(transportPorts({ type: "tcpClient", host: "h", port: 1 })).toEqual([]);
  });

  it("derives the default virtual port path", () => {
    expect(portBasename("/dev/cu.usbserial-0001")).toBe("cu.usbserial-0001");
    expect(portBasename("COM3")).toBe("COM3");
    expect(defaultVirtualPath("/dev/cu.usbserial-0001")).toBe("/tmp/portlab-cu.usbserial-0001");
    expect(defaultVirtualPath("/dev/ttyUSB0")).toBe("/tmp/portlab-ttyUSB0");
  });

  it("shows the program's port only for PTY paths", () => {
    expect(programPortPath(proxy)).toBe("/tmp/portlab-COM3");
    expect(programPortPath({ ...proxy, virtualPort: "CNCB0" } as TransportConfig)).toBeNull();
    expect(programPortPath(tap)).toBeNull();
  });

  it("recognises com0com ports and OS names", () => {
    const p = (x: Partial<PortInfo>): PortInfo => ({ name: "COM9", kind: "virtual", friendlyName: "x", ...x });
    expect(isCom0comPort(p({ chip: "com0com" }))).toBe(true);
    expect(isCom0comPort(p({ name: "CNCB0", chip: null }))).toBe(true);
    expect(isCom0comPort(p({ name: "COM3", kind: "usb", chip: "CH340" }))).toBe(false);
    expect(osFamily("macos")).toBe("mac");
    expect(osFamily("windows")).toBe("windows");
    expect(osFamily("linux")).toBe("linux");
    expect(osFamily("browser")).toBe("other");
  });

  it("titles monitor tabs", () => {
    const ports: PortInfo[] = [{ name: "COM3", kind: "usb", friendlyName: "ESP32 (CP2102)" }];
    expect(monitorTitle(proxy, ports)).toBe("App ⇄ Device · ESP32 (CP2102)");
    expect(monitorTitle(tap, ports)).toBe("PLC ⇄ B · COM3 + COM5");
  });
});

describe("start form", () => {
  it("accepts a default proxy form and builds its config", () => {
    expect(validateProxy(proxyForm(), "mac")).toEqual({});
    expect(buildProxyTransport(proxyForm(), "mac")).toEqual({
      type: "serialProxy",
      device: { port: "/dev/cu.usbserial-0001", baud: 9600, dataBits: 8, parity: "none", stopBits: 1, flow: "none" },
      virtualPort: null,
      appName: "App",
      deviceName: "Device",
      mirror: true,
    });
    expect(buildProxyTransport(proxyForm({ virtualPath: " /tmp/x ", appName: " PLC " }), "linux")).toMatchObject({
      virtualPort: "/tmp/x",
      appName: "PLC",
    });
  });

  it("validates proxy fields", () => {
    expect(validateProxy(proxyForm({ device: null }), "mac").device).toBe("mon.err.pickDevice");
    expect(validateProxy(proxyForm({ baud: "12" }), "mac").baud).toBe("valid.baudInvalid");
    expect(validateProxy(proxyForm({ appName: " " }), "mac").appName).toBe("mon.err.nameRequired");
    expect(validateProxy(proxyForm({ deviceName: "app" }), "mac").deviceName).toBe("mon.err.nameSame");
    expect(validateProxy(proxyForm({ virtualPath: "tmp/x" }), "mac").virtualPort).toBe("mon.err.pathAbsolute");
    expect(validateProxy(proxyForm({ virtualPath: "/tmp/a b" }), "linux").virtualPort).toBe("mon.err.pathSpaces");
    expect(validateProxy(proxyForm({ virtualPath: "/dev/cu.usbserial-0001" }), "mac").virtualPort).toBe("mon.err.virtualIsDevice");
  });

  it("needs a com0com port on Windows", () => {
    const f = proxyForm({ device: "COM13" });
    expect(validateProxy(f, "windows").virtualPort).toBe("mon.err.pickVirtual");
    expect(validateProxy({ ...f, winPort: "com13" }, "windows").virtualPort).toBe("mon.err.virtualIsDevice");
    expect(validateProxy({ ...f, winPort: "CNCB0" }, "windows")).toEqual({});
    expect(buildProxyTransport({ ...f, winPort: "CNCB0", virtualPath: "/ignored" }, "windows").virtualPort).toBe("CNCB0");
  });

  it("validates and builds a tap", () => {
    expect(validateTap(tapForm())).toEqual({});
    expect(validateTap(tapForm({ b: "COM3" })).b).toBe("mon.err.samePort");
    expect(validateTap(tapForm({ a: null })).a).toBe("mon.err.pickAdapter");
    expect(validateTap(tapForm({ bName: "" })).bName).toBe("mon.err.nameRequired");
    const tr = buildTapTransport(tapForm({ baud: "115200", parity: "even" }));
    expect(tr.a).toEqual({ port: "COM3", baud: 115200, dataBits: 8, parity: "even", stopBits: 1, flow: "none" });
    expect(tr.b.port).toBe("COM5");
    expect([tr.aName, tr.bName]).toEqual(["A", "B"]);
  });
});

describe("monitor i18n", () => {
  it("has the same keys and placeholders in both languages", () => {
    expect(Object.keys(monitor.en).sort()).toEqual(Object.keys(monitor.vi).sort());
    const vars = (s: string) => (s.match(/\{[a-z]+\}/gi) ?? []).sort().join(",");
    expect(Object.keys(monitor.en).filter((k) => vars(monitor.en[k]) !== vars(monitor.vi[k]))).toEqual([]);
    expect(Object.entries(monitor.vi).filter(([, v]) => !v.trim())).toEqual([]);
  });

  it("does not collide with other dictionaries", () => {
    const others = { ...core.en, ...panels.en, ...mcp.en };
    expect(Object.keys(monitor.en).filter((k) => k in others)).toEqual([]);
  });

  it("defines every error key the validators return", () => {
    const keys = new Set([
      ...Object.values(validateProxy(proxyForm({ device: null, appName: "", deviceName: "", baud: "" }), "windows")),
      ...Object.values(validateProxy(proxyForm({ virtualPath: "x" }), "mac")),
      ...Object.values(validateTap(tapForm({ a: null, b: null }))),
      ...Object.values(validateTap(tapForm({ b: "COM3", aName: "x", bName: "X" }))),
    ]);
    const all = { ...core.en, ...monitor.en };
    expect([...keys].filter((k) => !(k in all))).toEqual([]);
  });
});
