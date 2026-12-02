// "AI" chip shown while the MCP server runs: pulses on each AI tool call, shows the
// connected-clients count and opens the recent AI activity log.
import { useRef, useState } from "react";
import { IconAlertTriangle, IconCheck, IconSettings, IconSparkles, IconTrash, IconX } from "@tabler/icons-react";
import type { SessionId } from "../../api";
import { useMcp } from "../../store/mcp";
import { useApp } from "../../store/app";
import { useT } from "../../i18n";
import { chipVisible, formatActivityTime, MCP_LOG_MAX, mcpStatusKind, type McpLogEntry } from "../../lib/mcp";
import { Popover } from "../common/Popover";
import { openSettings } from "../settings/SettingsDialog";
import "./mcp.css";

export function AiChip({ floating }: { floating?: boolean }) {
  const t = useT();
  const status = useMcp((s) => s.status);
  const pulse = useMcp((s) => s.pulse);
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  if (!chipVisible(status) || !status) return null;
  const kind = mcpStatusKind(status);
  const title =
    kind === "error" ? t("mcp.chip.titleError", { error: status.error ?? "" }) : t("mcp.chip.title", { n: status.clients });

  const chip = (
    <button
      ref={ref}
      type="button"
      className={`mcp-chip is-${kind}${open ? " is-open" : ""}`}
      title={title}
      aria-label={title}
      aria-haspopup="dialog"
      aria-expanded={open}
      onClick={() => setOpen((v) => !v)}
    >
      {pulse > 0 && <span key={pulse} className="mcp-chip-pulse" aria-hidden />}
      {kind === "error" ? <IconAlertTriangle size={13} aria-hidden /> : <IconSparkles size={13} aria-hidden />}
      <span className="mcp-chip-label">AI</span>
      {kind === "running" && status.clients > 0 && <span className="mcp-chip-count">{status.clients}</span>}
    </button>
  );

  return (
    <>
      {floating ? <div className="mcp-chip-float">{chip}</div> : chip}
      <Popover open={open} anchor={ref.current} align="end" onClose={() => setOpen(false)} label={t("mcp.pop.title")} autoFocus={false}>
        <ActivityPanel onClose={() => setOpen(false)} />
      </Popover>
    </>
  );
}

function ActivityPanel({ onClose }: { onClose(): void }) {
  const t = useT();
  const status = useMcp((s) => s.status);
  const log = useMcp((s) => s.log);
  const clearLog = useMcp((s) => s.clearLog);
  const kind = mcpStatusKind(status);
  return (
    <div className="mcp-pop">
      <div className="mcp-pop-head">
        <span className="mcp-pop-title">
          <IconSparkles size={14} aria-hidden />
          {t("mcp.pop.title")}
        </span>
        <span className={`mcp-pop-status is-${kind}`}>
          {kind === "error"
            ? t("mcp.status.error", { error: status?.error ?? "" })
            : kind === "running"
              ? t("mcp.pop.clients", { n: status?.clients ?? 0 })
              : kind === "starting"
                ? t("mcp.status.starting")
                : t("mcp.status.stopped")}
        </span>
      </div>
      {log.length === 0 ? (
        <p className="mcp-pop-empty">{t("mcp.pop.empty")}</p>
      ) : (
        <ol className="mcp-log" aria-label={t("mcp.pop.limit", { n: MCP_LOG_MAX })}>
          {log.map((e) => (
            <ActivityRow key={e.id} e={e} onNavigate={onClose} />
          ))}
        </ol>
      )}
      <div className="mcp-pop-foot">
        <button
          type="button"
          className="mcp-link"
          onClick={() => {
            onClose();
            openSettings("mcp");
          }}
        >
          <IconSettings size={13} aria-hidden />
          {t("mcp.pop.settings")}
        </button>
        <span className="mcp-spacer" />
        {log.length > 0 && (
          <button type="button" className="mcp-link" onClick={clearLog}>
            <IconTrash size={13} aria-hidden />
            {t("mcp.pop.clear")}
          </button>
        )}
      </div>
    </div>
  );
}

function ActivityRow({ e, onNavigate }: { e: McpLogEntry; onNavigate(): void }) {
  const t = useT();
  return (
    <li className={`mcp-log-row${e.ok ? "" : " is-err"}`}>
      <div className="mcp-log-line">
        <span className="mcp-log-time pl-mono">{formatActivityTime(e.ts)}</span>
        <span className={`mcp-log-ok${e.ok ? "" : " is-err"}`} title={e.ok ? t("mcp.pop.ok") : t("mcp.pop.failed")}>
          {e.ok ? <IconCheck size={12} aria-label={t("mcp.pop.ok")} /> : <IconX size={12} aria-label={t("mcp.pop.failed")} />}
        </span>
        <span className="mcp-log-tool pl-mono">{e.tool}</span>
        {e.session != null && <SessionLink id={e.session} onNavigate={onNavigate} />}
      </div>
      {e.summary && <div className="mcp-log-summary">{e.summary}</div>}
    </li>
  );
}

function SessionLink({ id, onNavigate }: { id: SessionId; onNavigate(): void }) {
  const t = useT();
  const name = useApp((s) => s.sessions[id]?.info.name);
  if (name == null) return <span className="mcp-log-session is-gone">{t("mcp.pop.gone", { id })}</span>;
  return (
    <button
      type="button"
      className="mcp-log-session"
      title={t("mcp.pop.goTo", { name })}
      onClick={() => {
        useApp.getState().setActive(id);
        onNavigate();
      }}
    >
      #{id} {name}
    </button>
  );
}

/** Tiny "AI" badge on tabs of sessions an AI assistant opened. */
export function AiTabBadge({ id }: { id: SessionId }) {
  const t = useT();
  const mine = useMcp((s) => !!s.aiSessions[id]);
  if (!mine) return null;
  return (
    <span className="mcp-tab-badge" title={t("mcp.badge.title")} aria-label={t("mcp.badge.title")}>
      AI
    </span>
  );
}
