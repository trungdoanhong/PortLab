// ui-core palette commands + global keyboard shortcuts.
import { registerCommands, usePalette, type PaletteCommand } from "../components/palette/registry";
import { useApp } from "../store/app";
import {
  activeId,
  clearLog,
  closeTab,
  cycleTab,
  disconnect,
  exportLog,
  reconnect,
  startFileLog,
  stopFileLog,
  switchToTab,
} from "../store/sessions";
import { sendTerminalCommand } from "../store/terminalBus";
import { t } from "../i18n";
import { hasCommand, runCommand } from "../lib/palette";
import { isMac, shortcut } from "../components/common/controls";
import { useStart } from "./Start/startStore";
import { openSettings } from "../components/settings/SettingsDialog";

function active() {
  const id = activeId();
  return id == null ? null : (useApp.getState().sessions[id] ?? null);
}
const hasActive = () => active() != null;
const isLive = () => {
  const s = active()?.info.state;
  return s === "connected" || s === "connecting" || s === "reconnecting";
};

export function registerCoreCommands(): () => void {
  const gConn = t("cmd.group.connection");
  const gView = t("cmd.group.view");
  const gLog = t("cmd.group.log");
  const gTabs = t("cmd.group.tabs");
  const cmds: PaletteCommand[] = [
    {
      id: "session.new",
      title: t("cmd.newConnection"),
      group: gConn,
      shortcut: shortcut("T"),
      keywords: ["connect", "open", "ket noi", "mo cong", "com", "tcp", "udp"],
      run: () => useApp.getState().showStart(),
    },
    {
      id: "session.newMonitor",
      title: t("mon.cmd.new"),
      group: gConn,
      keywords: ["monitor", "sniff", "sniffer", "spy", "proxy", "tap", "man in the middle", "giam sat", "nghe len", "virtual", "com0com"],
      run: () => {
        useStart.getState().set({ tab: "monitor", error: null });
        useApp.getState().showStart();
      },
    },
    {
      id: "session.shareCom",
      title: t("share.cmd.com"),
      group: gConn,
      keywords: ["share", "ser2net", "serial over network", "tcp", "rfc2217", "remote", "chia se", "mang", "com"],
      run: () => {
        useStart.getState().set({ tab: "share", error: null });
        useStart.getState().setShare({ mode: "com" });
        useApp.getState().showStart();
      },
    },
    {
      id: "session.shareVirtual",
      title: t("share.cmd.virtual"),
      group: gConn,
      keywords: ["virtual com", "virtual serial", "device server", "moxa", "usr", "rfc2217", "com ao", "cong ao", "tcp"],
      run: () => {
        useStart.getState().set({ tab: "share", error: null });
        useStart.getState().setShare({ mode: "virtual" });
        useApp.getState().showStart();
      },
    },
    {
      id: "settings.startup",
      title: t("startup.cmd"),
      group: gConn,
      keywords: ["startup", "autostart", "auto start", "boot", "launch", "khoi dong", "tu chay"],
      run: () => openSettings("startup"),
    },
    {
      id: "session.disconnect",
      title: t("cmd.disconnect"),
      group: gConn,
      keywords: ["disconnect", "close", "ngat"],
      when: isLive,
      run: () => {
        const id = activeId();
        if (id != null) void disconnect(id);
      },
    },
    {
      id: "session.reconnect",
      title: t("cmd.reconnect"),
      group: gConn,
      keywords: ["reconnect", "connect", "ket noi lai"],
      when: () => hasActive() && !isLive(),
      run: () => {
        const id = activeId();
        if (id != null) void reconnect(id);
      },
    },
    {
      id: "log.clear",
      title: t("cmd.clearLog"),
      group: gLog,
      shortcut: shortcut("L"),
      keywords: ["clear", "xoa"],
      when: hasActive,
      run: () => {
        const id = activeId();
        if (id != null) clearLog(id);
      },
    },
    {
      id: "log.find",
      title: t("cmd.find"),
      group: gLog,
      shortcut: shortcut("F"),
      keywords: ["search", "find", "tim"],
      when: hasActive,
      run: () => {
        const id = activeId();
        if (id != null) setTimeout(() => sendTerminalCommand(id, "find"), 0);
      },
    },
    ...(["txt", "csv", "bin"] as const).map(
      (f): PaletteCommand => ({
        id: `log.export.${f}`,
        title: t(`cmd.export.${f}`),
        group: gLog,
        keywords: ["export", "save", "xuat", "luu", f],
        when: hasActive,
        run: () => {
          const id = activeId();
          if (id != null) void exportLog(id, f);
        },
      }),
    ),
    {
      id: "log.file.start",
      title: t("cmd.fileLogStart"),
      group: gLog,
      keywords: ["record", "log", "ghi"],
      when: () => hasActive() && !active()?.fileLog,
      run: () => {
        const id = activeId();
        if (id != null) void startFileLog(id);
      },
    },
    {
      id: "log.file.stop",
      title: t("cmd.fileLogStop"),
      group: gLog,
      keywords: ["record", "log", "ghi", "stop", "dung"],
      when: () => !!active()?.fileLog,
      run: () => {
        const id = activeId();
        if (id != null) void stopFileLog(id);
      },
    },
    {
      id: "view.toggleHex",
      title: t("cmd.toggleHex"),
      group: gView,
      keywords: ["hex", "ascii", "view"],
      when: hasActive,
      run: () => {
        const s = active();
        if (s) useApp.getState().setView(s.info.id, { mode: s.view.mode === "hex" ? "text" : "hex" });
      },
    },
    {
      id: "view.toggleTimestamps",
      title: t("cmd.toggleTimestamps"),
      group: gView,
      keywords: ["time", "timestamp", "thoi gian", "gio"],
      when: hasActive,
      run: () => {
        const s = active();
        if (s) useApp.getState().setView(s.info.id, { timestamps: (s.view.timestamps ?? "absolute") === "off" ? "absolute" : "off" });
      },
    },
    {
      id: "view.toggleAnsi",
      title: t("cmd.toggleAnsi"),
      group: gView,
      keywords: ["ansi", "color", "mau"],
      when: hasActive,
      run: () => {
        const s = active();
        if (s) useApp.getState().setView(s.info.id, { ansiColors: s.view.ansiColors === false });
      },
    },
    {
      id: "tab.next",
      title: t("cmd.nextTab"),
      group: gTabs,
      shortcut: isMac ? "⌃⇥" : "Ctrl+Tab",
      when: () => useApp.getState().order.length > 1,
      run: () => cycleTab(1),
    },
    {
      id: "tab.prev",
      title: t("cmd.prevTab"),
      group: gTabs,
      shortcut: isMac ? "⌃⇧⇥" : "Ctrl+Shift+Tab",
      when: () => useApp.getState().order.length > 1,
      run: () => cycleTab(-1),
    },
    {
      id: "tab.close",
      title: t("cmd.closeTab"),
      group: gTabs,
      shortcut: shortcut("W"),
      when: hasActive,
      run: () => {
        const id = activeId();
        if (id != null) void closeTab(id);
      },
    },
  ];
  return registerCommands(cmds);
}

/** Global shortcuts owned by ui-core. Palette (Ctrl/Cmd+K) and F1–F12 are ui-panels'. */
export function onGlobalKeyDown(e: KeyboardEvent) {
  if (e.defaultPrevented || e.isComposing) return;
  if (usePalette.getState().open) return;
  const mod = isMac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;

  if (e.ctrlKey && e.key === "Tab") {
    e.preventDefault();
    cycleTab(e.shiftKey ? -1 : 1);
    return;
  }
  if (!mod || e.altKey) return;
  if (e.key === "PageDown" || e.key === "PageUp") {
    e.preventDefault();
    cycleTab(e.key === "PageDown" ? 1 : -1);
    return;
  }
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const id = activeId();
  switch (key) {
    case "f":
      if (id == null || e.shiftKey) return;
      e.preventDefault();
      sendTerminalCommand(id, "find");
      return;
    case "l":
      if (id == null || e.shiftKey) return;
      e.preventDefault();
      clearLog(id);
      return;
    case "t":
      if (e.shiftKey) return;
      e.preventDefault();
      useApp.getState().showStart();
      return;
    case "w":
      if (e.shiftKey) return;
      e.preventDefault();
      if (id != null) void closeTab(id);
      return;
    case "s":
      e.preventDefault();
      if (hasCommand(e.shiftKey && hasCommand("workspace.saveAs") ? "workspace.saveAs" : "workspace.save"))
        runCommand(e.shiftKey && hasCommand("workspace.saveAs") ? "workspace.saveAs" : "workspace.save");
      return;
    case "o":
      if (e.shiftKey) return;
      e.preventDefault();
      if (hasCommand("workspace.open")) runCommand("workspace.open");
      return;
    default:
      if (!e.shiftKey && /^[1-9]$/.test(key)) {
        e.preventDefault();
        switchToTab(Number(key) - 1);
      }
  }
}
