import { useEffect, useRef, useState } from "react";
import { IconArrowDown, IconArrowUp } from "@tabler/icons-react";
import type { SessionState } from "../../api/types";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { Empty } from "../ui/controls";
import { formatBytes, formatCount, formatDuration, formatRate } from "../ui/format";
import type { PanelProps } from "../registry";
import { connectedSince } from "./uptime";
import "../ui/ui.css";
import "./stats.css";

const HISTORY = 60;

function Sparkline({ values, max }: { values: number[]; max: number }) {
  const w = 240;
  const h = 44;
  if (values.length < 2) return <svg className="pp-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" />;
  const step = w / (HISTORY - 1);
  const off = (HISTORY - values.length) * step;
  const y = (v: number) => h - 2 - (max > 0 ? (v / max) * (h - 6) : 0);
  const pts = values.map((v, i) => `${(off + i * step).toFixed(1)},${y(v).toFixed(1)}`);
  const area = `M${off.toFixed(1)},${h} L${pts.join(" L")} L${w},${h} Z`;
  return (
    <svg className="pp-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden>
      <path d={area} className="pp-spark-area" />
      <polyline points={pts.join(" ")} className="pp-spark-line" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

const STATE_CLASS: Record<SessionState, string> = {
  connected: "pp-badge-ok",
  connecting: "pp-badge-warn",
  reconnecting: "pp-badge-warn",
  closed: "",
  error: "pp-badge-err",
};

export function StatsPanel({ sessionId }: PanelProps) {
  const t = useT();
  const info = useApp((s) => s.sessions[sessionId]?.info);
  const [history, setHistory] = useState<number[]>([]);
  const [, tick] = useState(0);
  const rateRef = useRef(0);
  rateRef.current = info?.stats.rxRate ?? 0;

  useEffect(() => {
    const id = window.setInterval(() => {
      setHistory((h) => {
        const next = h.length >= HISTORY ? h.slice(1) : h.slice();
        next.push(rateRef.current);
        return next;
      });
      tick((n) => n + 1);
    }, 1000);
    return () => window.clearInterval(id);
  }, []);

  if (!info) return <Empty title={t("panels.noSession")} />;
  const s = info.stats;
  const connected = info.state === "connected";
  const since = connectedSince(sessionId, connected);
  const peak = Math.max(0, ...history);

  return (
    <div className="pp-panel">
      <div className="pp-body pp-stats">
        <div className="pp-stats-head">
          <span className={`pp-badge ${STATE_CLASS[info.state]}`}>{t(`pstate.${info.state}`)}</span>
          <span className="pp-stats-uptime" title={t("stats.uptime")}>
            {since != null ? formatDuration(Date.now() - since) : "—"}
          </span>
        </div>

        <div className="pp-stats-grid">
          <div className="pp-stat">
            <div className="pp-stat-label">
              <IconArrowUp size={12} className="pp-tx" /> {t("stats.tx")}
            </div>
            <div className="pp-stat-value">{formatBytes(s.txBytes)}</div>
            <div className="pp-stat-sub">
              {t("stats.frames", { n: formatCount(s.txFrames) })} · {formatRate(s.txRate)}
            </div>
          </div>
          <div className="pp-stat">
            <div className="pp-stat-label">
              <IconArrowDown size={12} className="pp-rx" /> {t("stats.rx")}
            </div>
            <div className="pp-stat-value">{formatBytes(s.rxBytes)}</div>
            <div className="pp-stat-sub">
              {t("stats.frames", { n: formatCount(s.rxFrames) })} · {formatRate(s.rxRate)}
            </div>
          </div>
        </div>

        <div className="pp-stats-chart">
          <div className="pp-stats-chart-head">
            <span>{t("stats.rxRate")}</span>
            <span className="pp-muted">{t("stats.peak", { v: formatRate(peak) })}</span>
          </div>
          <Sparkline values={history} max={Math.max(1, peak)} />
        </div>

        <dl className="pp-stats-list">
          <dt>{t("stats.errors")}</dt>
          <dd className={s.errors > 0 ? "pp-stats-err" : ""}>{formatCount(s.errors)}</dd>
          <dt>{t("stats.totalFrames")}</dt>
          <dd>{formatCount(s.txFrames + s.rxFrames)}</dd>
          <dt>{t("stats.avgFrame")}</dt>
          <dd>{s.rxFrames > 0 ? formatBytes(s.rxBytes / s.rxFrames) : "—"}</dd>
          {info.config.transport.type === "tcpServer" && (
            <>
              <dt>{t("stats.peers")}</dt>
              <dd>{info.peers.length}</dd>
            </>
          )}
        </dl>
      </div>
    </div>
  );
}
