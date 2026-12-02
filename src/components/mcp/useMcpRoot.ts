// Mounted once by the app shell: starts MCP status/activity tracking and registers the
// palette commands `mcp.settings` and `mcp.toggle`.
import { useEffect } from "react";
import { useApp } from "../../store/app";
import { startMcp, useMcp } from "../../store/mcp";
import { toast } from "../../store/toast";
import { t } from "../../i18n";
import { registerCommands } from "../palette/registry";
import { openSettings } from "../settings/SettingsDialog";
import { errorText } from "../../panels/ui/errors";

const KEYWORDS = ["mcp", "ai", "claude", "cursor", "assistant", "agent", "tro ly", "dieu khien", "llm"];

async function toggleMcp() {
  const mcp = useMcp.getState();
  const on = !(mcp.status?.enabled ?? useApp.getState().settings?.mcpEnabled ?? false);
  try {
    const status = await mcp.setEnabled(on);
    toast(status.enabled ? t("mcp.toast.on") : t("mcp.toast.off"), status.error ? "error" : "success");
    // First time on: show what an AI can do (and the connection setup).
    if (status.enabled && (useMcp.getState().explain || status.error)) openSettings("mcp");
  } catch (e) {
    toast(errorText(e), "error");
  }
}

export function useMcpRoot() {
  const lang = useApp((s) => s.settings?.language ?? "en");
  const enabled = useMcp((s) => s.status?.enabled ?? false);
  const available = useMcp((s) => s.status != null);

  useEffect(() => startMcp(), []);

  useEffect(() => {
    if (!available) return;
    const group = t("palette.group.app");
    return registerCommands([
      {
        id: "mcp.settings",
        title: t("mcp.cmd.settings"),
        group,
        keywords: [...KEYWORDS, "settings", "token", "cai dat"],
        run: () => openSettings("mcp"),
      },
      {
        id: "mcp.toggle",
        title: enabled ? t("mcp.cmd.disable") : t("mcp.cmd.enable"),
        group,
        keywords: [...KEYWORDS, "enable", "disable", "on", "off", "bat", "tat"],
        run: toggleMcp,
      },
    ]);
  }, [lang, enabled, available]);
}
