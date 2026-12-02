// Session header chips for monitor sessions: "App ⇄ Device" (opens a popover with the
// sides, the virtual port and line-change notices) and, for proxies on macOS/Linux, the
// virtual port path the program must open, with a copy button.
import { useRef, useState } from "react";
import { IconBell, IconCopy, IconPlug } from "@tabler/icons-react";
import { useT } from "../../i18n";
import type { SessionUi } from "../../store/app";
import { useMonitor, type Notice } from "../../store/monitor";
import { toast } from "../../store/toast";
import { monitorKind, monitorSides, programPortPath } from "../../lib/monitor";
import { copyText } from "../../components/mcp/util";
import { IconButton } from "../../components/common/controls";
import { Popover } from "../../components/common/Popover";

const EMPTY: Notice[] = [];

function clock(ms: number) {
  const d = new Date(ms);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function MonitorChips({ s }: { s: SessionUi }) {
  const t = useT();
  const id = s.info.id;
  const tr = s.info.config.transport;
  const kind = monitorKind(tr);
  const notices = useMonitor((m) => m.notices[id] ?? EMPTY);
  const unseen = useMonitor((m) => m.unseen[id] ?? 0);
  const ref = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  if (!kind) return null;
  const sides = monitorSides(tr) as [string, string];
  const path = programPortPath(tr);
  const winPartner = tr.type === "serialProxy" && !path ? (tr.virtualPort ?? null) : null;

  const copy = async () => {
    if (path && (await copyText(path))) toast(t("mon.sess.pathCopied", { path }), "success");
  };

  return (
    <>
      <button
        ref={ref}
        type="button"
        className="sess-mon-chip"
        aria-haspopup="dialog"
        aria-expanded={open}
        title={kind === "proxy" ? t("mon.sess.proxyTitle") : t("mon.sess.tapTitle")}
        onClick={() => {
          setOpen((v) => !v);
          useMonitor.getState().markSeen(id);
        }}
      >
        <span className="sess-mon-side side-0">{sides[0]}</span>
        <span className="sess-mon-sep" aria-hidden>
          ⇄
        </span>
        <span className="sess-mon-side side-1">{sides[1]}</span>
        {unseen > 0 && (
          <span className="sess-mon-badge" aria-label={t("mon.sess.unseen", { n: unseen })}>
            <IconBell size={11} aria-hidden />
            {unseen}
          </span>
        )}
      </button>
      {path && (
        <span className="sess-vport" title={t("mon.sess.openInProgram")}>
          <IconPlug size={13} aria-hidden />
          <span className="sess-vport-path pl-mono">{path}</span>
          <IconButton size="sm" label={t("mon.sess.copyPath")} onClick={() => void copy()} className="sess-vport-copy">
            <IconCopy size={13} />
          </IconButton>
        </span>
      )}
      <Popover open={open} anchor={ref.current} onClose={() => setOpen(false)} label={t("mon.sess.popTitle")} autoFocus={false}>
        <div className="sess-mon-pop">
          <p className="sess-mon-pop-head">{kind === "proxy" ? t("mon.sess.proxyTitle") : t("mon.sess.tapTitle")}</p>
          <ul className="sess-mon-sides">
            <li>
              <span className="sess-mon-dot side-0" aria-hidden />
              <b>{sides[0]}</b>
              <span>
                {kind === "proxy"
                  ? path
                    ? t("mon.sess.appViaPath", { path })
                    : winPartner
                      ? t("mon.sess.appViaCom0com", { port: winPartner })
                      : t("mon.sess.appVia")
                  : tr.type === "serialTap"
                    ? t("mon.sess.heardOn", { port: tr.a.port })
                    : ""}
              </span>
            </li>
            <li>
              <span className="sess-mon-dot side-1" aria-hidden />
              <b>{sides[1]}</b>
              <span>
                {tr.type === "serialProxy"
                  ? t("mon.sess.deviceOn", { port: tr.device.port })
                  : tr.type === "serialTap"
                    ? t("mon.sess.heardOn", { port: tr.b.port })
                    : ""}
              </span>
            </li>
          </ul>
          {path && (
            <div className="sess-mon-path">
              <span className="sess-mon-label">{t("mon.sess.openInProgram")}</span>
              <span className="sess-mon-code">
                <code className="pl-mono">{path}</code>
                <IconButton size="sm" label={t("mon.sess.copyPath")} onClick={() => void copy()}>
                  <IconCopy size={13} />
                </IconButton>
              </span>
            </div>
          )}
          {kind === "tap" && <p className="sess-mon-note">{t("mon.sess.tapReadOnly")}</p>}
          <div className="sess-mon-label">{t("mon.sess.notices")}</div>
          {notices.length === 0 ? (
            <p className="sess-mon-note">{kind === "proxy" ? t("mon.sess.noNotices") : t("mon.sess.noNoticesTap")}</p>
          ) : (
            <ul className="sess-mon-notices">
              {[...notices].reverse().map((n, i) => (
                <li key={`${n.at}-${i}`}>
                  <span className="sess-mon-time pl-mono">{clock(n.at)}</span>
                  <span>{n.message}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Popover>
    </>
  );
}
