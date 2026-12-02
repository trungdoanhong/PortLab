// Session tabs (status dot, name, unread badge, close) + new-connection / palette buttons.
import { IconCommand, IconPlus, IconSettings, IconX } from "@tabler/icons-react";
import { useApp } from "../../store/app";
import { closeTab } from "../../store/sessions";
import { usePalette } from "../../components/palette/registry";
import { useT } from "../../i18n";
import { runCommand } from "../../lib/palette";
import { IconButton, shortcut } from "../../components/common/controls";
import { AiChip, AiTabBadge } from "../../components/mcp/AiChip";
import "./Session.css";

export function TabBar() {
  const t = useT();
  const order = useApp((s) => s.order);
  const sessions = useApp((s) => s.sessions);
  const active = useApp((s) => (s.screen === "session" ? s.activeSessionId : null));
  const setActive = useApp((s) => s.setActive);
  const showStart = useApp((s) => s.showStart);
  const hasSettings = usePalette((s) => !!s.commands["settings.open"]);

  return (
    <div className="tabbar">
      <div className="tabbar-tabs" role="tablist" aria-label={t("tabs.label")}>
        {order.map((id, i) => {
          const s = sessions[id];
          if (!s) return null;
          const on = id === active;
          return (
            <div
              key={id}
              className={`tab${on ? " is-active" : ""}`}
              onMouseDown={(e) => {
                if (e.button === 1) {
                  e.preventDefault();
                  void closeTab(id);
                }
              }}
            >
              <button
                type="button"
                role="tab"
                aria-selected={on}
                className="tab-main"
                title={`${s.info.name} — ${t(`state.${s.info.state}`)}${i < 9 ? ` (${shortcut(String(i + 1))})` : ""}`}
                onClick={() => setActive(id)}
              >
                <span className={`pl-dot is-${s.info.state}`} aria-hidden />
                <span className="tab-name">{s.info.name}</span>
                <AiTabBadge id={id} />
                {s.unread > 0 && !on && (
                  <span className="tab-unread" aria-label={t("tabs.unread", { n: s.unread })}>
                    {s.unread > 999 ? "999+" : s.unread}
                  </span>
                )}
              </button>
              <button
                type="button"
                className="tab-close"
                aria-label={t("tabs.close", { name: s.info.name })}
                title={`${t("tabs.closeShort")} (${shortcut("W")})`}
                onClick={() => void closeTab(id)}
              >
                <IconX size={12} />
              </button>
            </div>
          );
        })}
        {active == null && (
          <div className="tab is-active is-new">
            <span className="tab-main">
              <IconPlus size={12} aria-hidden />
              <span className="tab-name">{t("tabs.new")}</span>
            </span>
          </div>
        )}
      </div>
      <IconButton label={`${t("tabs.newConnection")} (${shortcut("T")})`} size="sm" onClick={showStart}>
        <IconPlus size={15} />
      </IconButton>
      <span className="tabbar-spacer" />
      <AiChip />
      <IconButton label={`${t("tabs.palette")} (${shortcut("K")})`} size="sm" onClick={() => usePalette.getState().setOpen(true)}>
        <IconCommand size={15} />
      </IconButton>
      {hasSettings && (
        <IconButton label={t("tabs.settings")} size="sm" onClick={() => runCommand("settings.open")}>
          <IconSettings size={15} />
        </IconButton>
      )}
    </div>
  );
}
