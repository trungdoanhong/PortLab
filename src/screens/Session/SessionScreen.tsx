// Session view: header (state, view toggles, settings, connect/disconnect) + PanelHost.
import { useRef, useState } from "react";
import {
  IconClock,
  IconDots,
  IconFileExport,
  IconPlugConnected,
  IconPlugX,
  IconPower,
  IconRecordMail,
  IconSearch,
  IconSettings,
  IconTrash,
  IconUsers,
} from "@tabler/icons-react";
import type { SessionId, TimestampMode, TransportConfig, ViewMode } from "../../api";
import { useApp, type SessionUi } from "../../store/app";
import { clearLog, disconnect, exportLog, reconnect, startFileLog, stopFileLog } from "../../store/sessions";
import { sendTerminalCommand } from "../../store/terminalBus";
import { useT } from "../../i18n";
import { describeError } from "../../lib/errors";
import { formatRate, serialShort } from "../../lib/format";
import { Banner, Button, IconButton, Segmented, shortcut } from "../../components/common/controls";
import { Menu, Popover } from "../../components/common/Popover";
import { PanelHost } from "../../panels/PanelHost";
import { SessionSettings } from "./SessionSettings";
import { MonitorChips } from "./MonitorChips";
import { ShareChips } from "./ShareChips";
import { toggleSessionStartup } from "../../store/startup";
import "./Session.css";

type Translate = ReturnType<typeof useT>;

function transportMeta(tr: TransportConfig, t: Translate): string {
  switch (tr.type) {
    case "serial":
      return `${tr.port} · ${tr.baud} ${serialShort(tr.dataBits, tr.parity, tr.stopBits)}`;
    case "tcpClient":
      return `TCP ${tr.host}:${tr.port}`;
    case "tcpServer":
      return `${t("net.server")} ${tr.bind}:${tr.port}`;
    case "udp":
      return `UDP :${tr.localPort}${tr.remoteHost ? ` → ${tr.remoteHost}:${tr.remotePort}` : ""}`;
    case "serialProxy":
      return `${tr.device.port} · ${tr.device.baud} ${serialShort(tr.device.dataBits, tr.device.parity, tr.device.stopBits)}`;
    case "serialTap":
      return `${tr.a.port} + ${tr.b.port} · ${tr.a.baud} ${serialShort(tr.a.dataBits, tr.a.parity, tr.a.stopBits)}`;
    // Shares: the header chip shows both ends; the meta only adds the line settings.
    case "serialShare":
      return `${tr.device.baud} ${serialShort(tr.device.dataBits, tr.device.parity, tr.device.stopBits)}`;
    case "virtualShare":
      return tr.line ? `${tr.line.baud} ${serialShort(tr.line.dataBits, tr.line.parity, tr.line.stopBits)}` : "";
  }
}

function Header({ s }: { s: SessionUi }) {
  const t = useT();
  const id = s.info.id;
  const setView = useApp((st) => st.setView);
  const [pop, setPop] = useState<null | "ts" | "more" | "settings" | "peers">(null);
  const tsRef = useRef<HTMLButtonElement>(null);
  const moreRef = useRef<HTMLButtonElement>(null);
  const gearRef = useRef<HTMLButtonElement>(null);
  const peersRef = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);

  const state = s.info.state;
  const live = state === "connected" || state === "connecting" || state === "reconnecting";
  const tr = s.info.config.transport;
  const mode: ViewMode = s.view.mode ?? "text";
  const tsMode: TimestampMode = s.view.timestamps ?? "absolute";
  const st = s.info.stats;

  const toggleConnection = async () => {
    setBusy(true);
    try {
      if (live) await disconnect(id);
      else await reconnect(id);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="sess-head">
      <div className="sess-state">
        <span className={`pl-dot is-${state}`} aria-hidden />
        <span className="sess-state-text">{t(`state.${state}`)}</span>
        <span className="sess-meta pl-mono" title={transportMeta(tr, t)}>
          {transportMeta(tr, t)}
        </span>
        {state === "connected" && (st.rxRate > 0 || st.txRate > 0) && (
          <span className="sess-rate pl-mono" title={t("header.rate")}>
            ↓{formatRate(st.rxRate)} ↑{formatRate(st.txRate)}
          </span>
        )}
        {s.fileLog && (
          <span className="sess-rec" title={s.fileLog}>
            <span className="sess-rec-dot" aria-hidden />
            {t("header.recording")}
          </span>
        )}
        <MonitorChips s={s} />
        <ShareChips s={s} />
        {tr.type === "tcpServer" && (
          <button ref={peersRef} type="button" className="sess-peers-chip" onClick={() => setPop(pop === "peers" ? null : "peers")}>
            <IconUsers size={13} aria-hidden />
            {t("header.clients", { n: s.info.peers.length })}
          </button>
        )}
      </div>

      <div className="sess-tools">
        <Segmented<ViewMode>
          size="sm"
          label={t("header.viewMode")}
          value={mode}
          onChange={(v) => setView(id, { mode: v })}
          options={[
            { value: "text", label: t("header.text"), title: t("header.textTitle") },
            { value: "ascii", label: "ASCII", title: t("header.logTitle") },
            { value: "hex", label: "HEX" },
            { value: "both", label: t("header.both") },
          ]}
        />
        {mode !== "text" && (
          <IconButton
            ref={tsRef}
            size="sm"
            label={t("header.timestamps")}
            active={tsMode !== "off"}
            onClick={() => setPop(pop === "ts" ? null : "ts")}
            aria-haspopup="menu"
          >
            <IconClock size={15} />
          </IconButton>
        )}
        <IconButton size="sm" label={`${t("header.find")} (${shortcut("F")})`} onClick={() => sendTerminalCommand(id, "find")}>
          <IconSearch size={15} />
        </IconButton>
        <IconButton size="sm" label={`${t("header.clear")} (${shortcut("L")})`} onClick={() => clearLog(id)}>
          <IconTrash size={15} />
        </IconButton>
        <IconButton ref={moreRef} size="sm" label={t("header.more")} onClick={() => setPop(pop === "more" ? null : "more")} aria-haspopup="menu">
          <IconDots size={15} />
        </IconButton>
        <IconButton
          ref={gearRef}
          size="sm"
          label={t("header.sessionSettings")}
          active={pop === "settings"}
          onClick={() => setPop(pop === "settings" ? null : "settings")}
        >
          <IconSettings size={15} />
        </IconButton>
        <Button
          size="sm"
          variant={live ? "secondary" : "primary"}
          icon={live ? <IconPlugX size={14} /> : <IconPlugConnected size={14} />}
          disabled={busy}
          onClick={() => void toggleConnection()}
          className="sess-conn-btn"
        >
          {live ? t("header.disconnect") : t("header.reconnect")}
        </Button>
      </div>

      <Menu
        open={pop === "ts"}
        anchor={tsRef.current}
        align="end"
        onClose={() => setPop(null)}
        label={t("header.timestamps")}
        items={(["absolute", "delta", "off"] as TimestampMode[]).map((m) => ({
          id: m,
          label: t(`header.ts.${m}`),
          hint: m === "absolute" ? "12:04:05.120" : m === "delta" ? "+12ms" : undefined,
          checked: tsMode === m,
          onSelect: () => setView(id, { timestamps: m }),
        }))}
      />
      <Menu
        open={pop === "more"}
        anchor={moreRef.current}
        align="end"
        onClose={() => setPop(null)}
        label={t("header.more")}
        items={[
          { heading: t("header.export") },
          { id: "txt", label: t("header.exportTxt"), icon: <IconFileExport size={15} />, onSelect: () => void exportLog(id, "txt") },
          { id: "csv", label: t("header.exportCsv"), icon: <IconFileExport size={15} />, onSelect: () => void exportLog(id, "csv") },
          { id: "bin", label: t("header.exportBin"), icon: <IconFileExport size={15} />, onSelect: () => void exportLog(id, "bin") },
          "separator",
          s.fileLog
            ? { id: "stoplog", label: t("header.stopFileLog"), icon: <IconRecordMail size={15} />, onSelect: () => void stopFileLog(id) }
            : { id: "startlog", label: t("header.startFileLog"), icon: <IconRecordMail size={15} />, onSelect: () => void startFileLog(id) },
          "separator",
          {
            id: "startup",
            label: t("startup.menu"),
            icon: <IconPower size={15} />,
            checked: !!s.info.startupId,
            checkbox: true,
            onSelect: () => void toggleSessionStartup(id),
          },
        ]}
      />
      <Popover open={pop === "settings"} anchor={gearRef.current} align="end" onClose={() => setPop(null)} label={t("header.sessionSettings")} autoFocus={false}>
        <SessionSettings sessionId={id} onClose={() => setPop(null)} />
      </Popover>
      <Popover open={pop === "peers"} anchor={peersRef.current} onClose={() => setPop(null)} label={t("header.clients", { n: s.info.peers.length })} autoFocus={false}>
        <div className="sess-peers-pop">
          {s.info.peers.length === 0 ? (
            <p className="sess-settings-empty">{t("sess.noPeers")}</p>
          ) : (
            <ul className="sess-peers">
              {s.info.peers.map((p) => (
                <li key={p} className="pl-mono">
                  {p}
                </li>
              ))}
            </ul>
          )}
        </div>
      </Popover>
    </div>
  );
}

export function SessionScreen({ sessionId, hidden }: { sessionId: SessionId; hidden?: boolean }) {
  const t = useT();
  const s = useApp((st) => st.sessions[sessionId]);
  const patchSession = useApp((st) => st.patchSession);
  if (!s) return null;
  const reconnecting = s.info.state === "reconnecting";
  const showError = !!s.lastError && s.info.state !== "connected";
  return (
    <section className="sess" hidden={hidden} aria-label={s.info.name}>
      <Header s={s} />
      {(reconnecting || showError) && (
        <div className="sess-banners">
          {reconnecting && <Banner kind="warning">{t("header.reconnecting")}</Banner>}
          {showError && (
            <Banner kind="danger" onClose={() => patchSession(sessionId, { lastError: null })} closeLabel={t("common.close")}>
              {describeError(s.lastError, t)}
            </Banner>
          )}
        </div>
      )}
      <div className="sess-body">
        <PanelHost key={sessionId} sessionId={sessionId} />
      </div>
    </section>
  );
}
