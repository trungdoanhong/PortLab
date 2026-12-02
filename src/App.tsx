// OWNER: ui-core. App shell: tab bar, start screen / session screen, palette, toasts.
import { useEffect } from "react";
import { useApp } from "./store/app";
import { useT } from "./i18n";
import { StartScreen } from "./screens/Start/StartScreen";
import { SessionScreen } from "./screens/Session/SessionScreen";
import { TabBar } from "./screens/Session/TabBar";
import { onGlobalKeyDown, registerCoreCommands } from "./screens/commands";
import { CommandPalette } from "./components/palette/CommandPalette";
import { Toaster } from "./components/common/Toaster";
import { Spinner } from "./components/common/controls";
import { StartTools } from "./screens/Start/StartTools";
import { useMcpRoot } from "./components/mcp/useMcpRoot";
import { startWorkspaceAutosave } from "./workspace/autosave";
import "./App.css";

export function App() {
  const t = useT();
  const ready = useApp((s) => s.ready);
  const screen = useApp((s) => s.screen);
  const activeId = useApp((s) => s.activeSessionId);
  const hasActive = useApp(
    (s) => s.activeSessionId != null && !!s.sessions[s.activeSessionId],
  );
  const hasTabs = useApp((s) => s.order.length > 0);
  const lang = useApp((s) => s.settings?.language ?? "en");

  // Palette titles are translated at registration time → re-register on language change.
  useEffect(() => registerCoreCommands(), [lang]);
  // AI control (MCP): status, activity stream, palette commands.
  useMcpRoot();

  // Restore the last workspace (macros, rules, layout…) and keep saving it.
  useEffect(() => {
    if (ready) void startWorkspaceAutosave();
  }, [ready]);

  useEffect(() => {
    window.addEventListener("keydown", onGlobalKeyDown);
    return () => window.removeEventListener("keydown", onGlobalKeyDown);
  }, []);

  if (!ready) {
    return (
      <div className="app-loading">
        <Spinner size={18} label={t("common.loading")} />
      </div>
    );
  }

  const showSession = screen === "session" && hasActive;
  return (
    <div className="app">
      {hasTabs && <TabBar />}
      <div className="app-body">
        {hasActive && activeId != null && (
          <SessionScreen sessionId={activeId} hidden={!showSession} />
        )}
        {!showSession && <StartScreen />}
        {!hasTabs && <StartTools />}
      </div>
      <CommandPalette />
      <Toaster />
    </div>
  );
}
