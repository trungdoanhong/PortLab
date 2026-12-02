// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { PortInfo, SessionInfo, Workspace } from "../api/types";
import {
  baseName,
  ensureWorkspaceExt,
  mergeWorkspace,
  normalizeWorkspace,
  resolveSerialPort,
  planSessions,
  snapshotWorkspace,
  workspaceFileName,
} from "./apply";
import { emptyWorkspace } from "./store";

const port = (name: string, vid?: number, pid?: number, serialNumber?: string): PortInfo => ({
  name,
  kind: "usb",
  vid: vid ?? null,
  pid: pid ?? null,
  serialNumber: serialNumber ?? null,
  friendlyName: name,
});

describe("resolveSerialPort", () => {
  const ports = [port("/dev/ttyUSB0", 0x10c4, 0xea60, "A1"), port("/dev/ttyUSB1", 0x10c4, 0xea60, "B2"), port("COM7", 0x1a86, 0x7523)];

  it("prefers the exact USB serial number even when the port name changed", () => {
    const r = resolveSerialPort({ vid: 0x10c4, pid: 0xea60, serialNumber: "B2", port: "/dev/ttyUSB0" }, "/dev/ttyUSB0", ports);
    expect(r).toEqual({ port: "/dev/ttyUSB1", match: "serial" });
  });

  it("uses a unique VID:PID when there is no serial", () => {
    const r = resolveSerialPort({ vid: 0x1a86, pid: 0x7523, serialNumber: null, port: "COM3" }, "COM3", ports);
    expect(r).toEqual({ port: "COM7", match: "vidpid" });
  });

  it("falls back to the port name", () => {
    expect(resolveSerialPort(null, "COM7", ports)).toEqual({ port: "COM7", match: "name" });
    expect(resolveSerialPort({ vid: 1, pid: 2, serialNumber: null, port: "COM7" }, "COM9", ports)).toEqual({
      port: "COM7",
      match: "name",
    });
  });

  it("keeps the saved name when nothing matches", () => {
    expect(resolveSerialPort(null, "COM42", ports)).toEqual({ port: "COM42", match: "none" });
  });

  it("is not fooled by two same-model adapters without a serial match", () => {
    const r = resolveSerialPort({ vid: 0x10c4, pid: 0xea60, serialNumber: "ZZ", port: "x" }, "x", ports);
    expect(r.match).toBe("none");
  });
});

describe("workspace apply", () => {
  const ws: Workspace = {
    ...emptyWorkspace("Test"),
    sessions: [
      { config: { transport: { type: "serial", port: "COM3", baud: 115200 } }, device: { vid: 0x1a86, pid: 0x7523, serialNumber: null, port: "COM3" }, autoConnect: true },
      { config: { transport: { type: "tcpClient", host: "10.0.0.2", port: 502 } }, autoConnect: false },
      { config: { transport: { type: "udp", bind: "0.0.0.0", localPort: 9000 } }, autoConnect: true },
    ],
  };

  it("opens only autoConnect sessions, resolving devices", () => {
    const list = planSessions(ws, [port("COM9", 0x1a86, 0x7523)]).open;
    expect(list.map((s) => s.index)).toEqual([0, 2]);
    expect(list[0].config.transport).toMatchObject({ type: "serial", port: "COM9", baud: 115200 });
    expect(list[0].match).toBe("vidpid");
    expect(list[1].match).toBe("network");
  });

  it("never opens a template serial session without a port", () => {
    const tpl: Workspace = {
      ...emptyWorkspace("Tpl"),
      sessions: [
        { config: { transport: { type: "serial", port: "", baud: 9600 } }, autoConnect: true },
        { config: { transport: { type: "serial", port: "", baud: 9600 } }, device: { vid: 0x1a86, pid: 0x7523, serialNumber: null, port: null }, autoConnect: true },
        { config: { transport: { type: "tcpServer", bind: "0.0.0.0", port: 5000 } }, autoConnect: true },
      ],
    };
    const none = planSessions(tpl, []);
    expect(none.open.map((s) => s.index)).toEqual([2]);
    expect(none.needsDevice.map((s) => s.index)).toEqual([0, 1]);
    const withDevice = planSessions(tpl, [port("COM5", 0x1a86, 0x7523)]);
    expect(withDevice.open.map((s) => s.index)).toEqual([1, 2]);
    expect(withDevice.open[0].config.transport).toMatchObject({ port: "COM5" });
    expect(withDevice.needsDevice.map((s) => s.index)).toEqual([0]);
  });

  it("normalizes partial files and rejects garbage", () => {
    const n = normalizeWorkspace({ name: "", macros: [{ id: "a", label: "x", payload: { data: "1" } }, 5] }, "Fallback");
    expect(n.name).toBe("Fallback");
    expect(n.macros).toHaveLength(1);
    expect(n.sessions).toEqual([]);
    expect(n.layout).toBeNull();
    expect(() => normalizeWorkspace(42, "x")).toThrow();
    expect(() => normalizeWorkspace({ foo: 1 }, "x")).toThrow();
  });

  it("snapshots open sessions with device keys", () => {
    const info: SessionInfo = {
      id: 7,
      name: "CP2102",
      config: { transport: { type: "serial", port: "/dev/ttyUSB0", baud: 9600 } },
      state: "connected",
      stats: { txBytes: 0, rxBytes: 0, txFrames: 0, rxFrames: 0, errors: 0, txRate: 0, rxRate: 0 },
      peers: [],
    };
    const snap = snapshotWorkspace(emptyWorkspace(), [{ info, view: { mode: "hex" } }], [port("/dev/ttyUSB0", 1, 2, "S")]);
    expect(snap.sessions[0].device).toEqual({ vid: 1, pid: 2, serialNumber: "S", port: "/dev/ttyUSB0" });
    expect(snap.sessions[0].config.name).toBe("CP2102");
    expect(snap.sessions[0].view).toEqual({ mode: "hex" });
    expect(snap.sessions[0].autoConnect).toBe(true);
  });

  it("merges imports without duplicates and with unique ids", () => {
    const a: Workspace = { ...emptyWorkspace(), macros: [{ id: "m1", label: "AT", payload: { data: "AT" } }] };
    const b: Workspace = {
      ...emptyWorkspace(),
      macros: [
        { id: "m1", label: "Reset", payload: { data: "ATZ" } },
        { id: "m9", label: "AT", payload: { data: "AT" } },
      ],
      decoders: ["nmea"],
    };
    const m = mergeWorkspace(a, b);
    expect(m.macros.map((x) => x.label)).toEqual(["AT", "Reset"]);
    expect(new Set(m.macros.map((x) => x.id)).size).toBe(2);
    expect(m.decoders).toEqual(["nmea"]);
    expect(m.highlights).toHaveLength(1);
  });

  it("handles file names", () => {
    expect(ensureWorkspaceExt("/a/b/lab")).toBe("/a/b/lab.portlab.json");
    expect(ensureWorkspaceExt("C:\\x\\lab.json")).toBe("C:\\x\\lab.json");
    expect(baseName("/a/b/My lab.portlab.json")).toBe("My lab");
    expect(workspaceFileName("a/b: c")).toBe("a-b- c.portlab.json");
  });
});
