// Panel registry. Panels are referenced by id from layouts, templates
// (`workspace.layout = { "panels": ["macro", "decoder"] }`), palette commands and
// plugins. Built-in ids: macro, stats, chart, decoder, autorespond, script, bridge,
// signals. `registerPanel` lets other modules add more at runtime.

import type { ComponentType } from "react";
import { create } from "zustand";
import {
  IconActivity,
  IconArrowsExchange,
  IconBinaryTree,
  IconChartLine,
  IconCode,
  IconKeyboard,
  IconMessageReply,
  IconPlugConnected,
  type IconProps,
} from "@tabler/icons-react";
import type { SessionInfo } from "../api/types";
import { MacroPanel } from "./macro/MacroPanel";
import { StatsPanel } from "./stats/StatsPanel";
import { ChartPanel } from "./chart/ChartPanel";
import { DecoderPanel } from "./decoder/DecoderPanel";
import { AutoRespondPanel } from "./autorespond/AutoRespondPanel";
import { ScriptPanel } from "./script/ScriptPanel";
import { BridgePanel } from "./bridge/BridgePanel";
import { SignalsPanel } from "./signals/SignalsPanel";

export interface PanelProps {
  sessionId: number;
}

export interface PanelDef {
  id: string;
  icon: ComponentType<IconProps>;
  /** i18n keys (or literal text for plugin panels that pass `title`/`description`). */
  titleKey: string;
  descKey: string;
  component: ComponentType<PanelProps>;
  /** Extra palette search words (Vietnamese + English). */
  keywords?: string[];
  /** Palette command id for "add this panel"; default `panel.add.<id>`. */
  commandId?: string;
  initialWidth?: number;
  minimumWidth?: number;
  /** Hidden from the library when false for the session (still restorable). */
  available?: (info: SessionInfo) => boolean;
}

const BUILTIN: PanelDef[] = [
  {
    id: "macro",
    icon: IconKeyboard,
    titleKey: "panel.macro.title",
    descKey: "panel.macro.desc",
    component: MacroPanel,
    keywords: ["macro", "button", "nut", "gui nhanh", "f1", "phim tat"],
    initialWidth: 300,
  },
  {
    id: "stats",
    icon: IconActivity,
    titleKey: "panel.stats.title",
    descKey: "panel.stats.desc",
    component: StatsPanel,
    keywords: ["stats", "statistics", "thong ke", "toc do", "rate", "bytes"],
    initialWidth: 280,
  },
  {
    id: "chart",
    icon: IconChartLine,
    titleKey: "panel.chart.title",
    descKey: "panel.chart.desc",
    component: ChartPanel,
    keywords: ["chart", "plot", "graph", "bieu do", "do thi", "sensor"],
    initialWidth: 420,
  },
  {
    id: "decoder",
    icon: IconBinaryTree,
    titleKey: "panel.decoder.title",
    descKey: "panel.decoder.desc",
    component: DecoderPanel,
    keywords: ["decoder", "decode", "giai ma", "modbus", "nmea", "protocol", "giao thuc"],
    commandId: "decoder.open",
    initialWidth: 380,
  },
  {
    id: "autorespond",
    icon: IconMessageReply,
    titleKey: "panel.autorespond.title",
    descKey: "panel.autorespond.desc",
    component: AutoRespondPanel,
    keywords: ["auto", "respond", "reply", "tu tra loi", "phan hoi", "rule", "quy tac", "simulator"],
    initialWidth: 380,
  },
  {
    id: "script",
    icon: IconCode,
    titleKey: "panel.script.title",
    descKey: "panel.script.desc",
    component: ScriptPanel,
    keywords: ["script", "javascript", "js", "test", "kiem thu", "tu dong"],
    initialWidth: 440,
  },
  {
    id: "bridge",
    icon: IconArrowsExchange,
    titleKey: "panel.bridge.title",
    descKey: "panel.bridge.desc",
    component: BridgePanel,
    keywords: ["bridge", "cau noi", "forward", "chuyen tiep", "proxy"],
    initialWidth: 300,
  },
  {
    id: "signals",
    icon: IconPlugConnected,
    titleKey: "panel.signals.title",
    descKey: "panel.signals.desc",
    component: SignalsPanel,
    keywords: ["signals", "dtr", "rts", "cts", "break", "peer", "client", "tin hieu"],
    initialWidth: 280,
    // Monitors have no modem lines of their own to drive (tap: receive-only; proxy: mirrored);
    // shares forward the line settings themselves (RFC 2217).
    available: (info) =>
      !["tcpClient", "serialProxy", "serialTap", "serialShare", "virtualShare"].includes(info.config.transport.type),
  },
];

interface RegistryState {
  defs: PanelDef[];
}

export const usePanelRegistry = create<RegistryState>()(() => ({ defs: BUILTIN }));

export function getPanelDef(id: string): PanelDef | undefined {
  return usePanelRegistry.getState().defs.find((d) => d.id === id);
}

export function listPanels(): PanelDef[] {
  return usePanelRegistry.getState().defs;
}

export function isKnownPanel(id: string): boolean {
  return id === "terminal" || !!getPanelDef(id);
}

/** Add (or replace by id) a panel definition. Returns an unregister function. */
export function registerPanel(def: PanelDef): () => void {
  if (def.id === "terminal") throw new Error("panel id 'terminal' is reserved");
  usePanelRegistry.setState((s) => ({ defs: [...s.defs.filter((d) => d.id !== def.id), def] }));
  return () => usePanelRegistry.setState((s) => ({ defs: s.defs.filter((d) => d !== def) }));
}

export function panelCommandId(def: PanelDef): string {
  return def.commandId ?? `panel.add.${def.id}`;
}
