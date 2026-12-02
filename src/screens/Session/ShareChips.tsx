// Session header chip for port shares: "COM3 ⇄ TCP :5000 · 2 clients" or
// "/tmp/portlab-net-… ⇄ 192.168.1.50:4001", with copy buttons for the virtual path and the
// network address, an RFC 2217 badge, and a popover with both sides, connected peers and
// line-change notices (RFC 2217).
import { useRef, useState } from "react";
import { IconBell, IconCopy, IconWorld } from "@tabler/icons-react";
import { useT } from "../../i18n";
import type { SessionUi } from "../../store/app";
import { useMonitor, type Notice } from "../../store/monitor";
import { toast } from "../../store/toast";
import {
  BIND_ALL,
  shareCopyAddress,
  shareKind,
  shareLocalLabel,
  shareLocalName,
  shareNetLabel,
  shareNetPeers,
  sharePeerColor,
  shareVirtualPath,
} from "../../lib/share";
import { copyText } from "../../components/mcp/util";
import { IconButton } from "../../components/common/controls";
import { Popover } from "../../components/common/Popover";

const EMPTY: Notice[] = [];

function clock(ms: number) {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function ShareChips({ s }: { s: SessionUi }) {
  const t = useT();
  const id = s.info.id;
  const tr = s.info.config.transport;
  const kind = shareKind(tr);
  const notices = useMonitor((m) => m.notices[id] ?? EMPTY);
  const unseen = useMonitor((m) => m.unseen[id] ?? 0);
  const ref = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  if (!kind || (tr.type !== "serialShare" && tr.type !== "virtualShare")) return null;

  const local = shareLocalName(tr);
  const net = tr.net;
  const netLabel = shareNetLabel(net);
  const path = shareVirtualPath(tr);
  const localLabel = shareLocalLabel(tr);
  const peers = shareNetPeers(s.info.peers, local);
  const live = s.info.state === "connected";
  const rfc = !!tr.rfc2217;
  const addr = shareCopyAddress(net, rfc);
  const server = net.mode === "tcpServer";
  const allIfaces = server && (net.bind?.trim() || BIND_ALL) === BIND_ALL;
  const max = server ? (net.maxClients ?? 8) : 0;
  const count = !live
    ? null
    : server
      ? peers.length === 0
        ? t("share.sess.noClients")
        : peers.length === 1
          ? t("share.sess.clients1")
          : t("share.sess.clientsN", { n: peers.length })
      : peers.length === 0
        ? t("share.sess.notLinked")
        : null;

  const copy = async (text: string) => {
    if (await copyText(text)) toast(t("share.sess.copied", { text }), "success");
  };

  const othersAddr = server && allIfaces ? `${rfc ? "rfc2217://" : ""}${t("share.net.thisPcIp")}:${net.port}` : null;

  return (
    <>
      <span className="sess-share" title={kind === "com" ? t("share.sess.comTitle") : t("share.sess.virtualTitle")}>
        <button
          ref={ref}
          type="button"
          className="sess-share-main"
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => {
            setOpen((v) => !v);
            useMonitor.getState().markSeen(id);
          }}
        >
          <IconWorld size={13} aria-hidden className="sess-share-icon" />
          <span className="sess-share-local pl-mono">{localLabel || local}</span>
        </button>
        {path && (
          <IconButton size="sm" className="sess-share-copy" label={t("mon.sess.copyPath")} onClick={() => void copy(path)}>
            <IconCopy size={12} />
          </IconButton>
        )}
        <span className="sess-share-sep" aria-hidden>
          ⇄
        </span>
        <button
          type="button"
          className="sess-share-net pl-mono"
          aria-haspopup="dialog"
          aria-expanded={open}
          tabIndex={-1}
          onClick={() => {
            setOpen((v) => !v);
            useMonitor.getState().markSeen(id);
          }}
        >
          {netLabel}
          {count && <span className="sess-share-count"> · {count}</span>}
        </button>
        <IconButton size="sm" className="sess-share-copy" label={`${t("share.sess.copyAddr")}: ${addr}`} onClick={() => void copy(addr)}>
          <IconCopy size={12} />
        </IconButton>
        {rfc && (
          <span className="sess-share-rfc" title={t("share.sess.rfcTitle")}>
            RFC 2217
          </span>
        )}
        {unseen > 0 && (
          <span className="sess-mon-badge" aria-label={t("mon.sess.unseen", { n: unseen })}>
            <IconBell size={11} aria-hidden />
            {unseen}
          </span>
        )}
      </span>
      <Popover open={open} anchor={ref.current} onClose={() => setOpen(false)} label={t("share.sess.popTitle")} autoFocus={false}>
        <div className="sess-mon-pop sess-share-pop">
          <p className="sess-mon-pop-head">
            {kind === "com" ? t("share.sess.comTitle") : t("share.sess.virtualTitle")}
            {rfc && <span className="sess-share-rfc">RFC 2217</span>}
          </p>
          <div className="sess-mon-label">{t("share.sess.local")}</div>
          <ul className="sess-mon-sides">
            <li>
              <span className="sess-mon-dot side-0" aria-hidden />
              <b>{local}</b>
              <span>
                {tr.type === "serialShare"
                  ? t("share.sess.localDevice", { port: tr.device.port })
                  : path
                    ? t("mon.sess.appVia")
                    : t("share.sess.localProgramWin", { port: tr.virtualPort ?? "" })}
              </span>
            </li>
          </ul>
          {path && (
            <div className="sess-mon-path">
              <span className="sess-mon-label">{t("share.sess.openInProgram")}</span>
              <span className="sess-mon-code">
                <code className="pl-mono">{path}</code>
                <IconButton size="sm" label={t("mon.sess.copyPath")} onClick={() => void copy(path)}>
                  <IconCopy size={13} />
                </IconButton>
              </span>
            </div>
          )}

          <div className="sess-mon-label">{t("share.sess.network")}</div>
          <p className="sess-mon-note sess-share-netline">
            {server
              ? allIfaces
                ? t("share.sess.listenAll", { port: net.port, max })
                : t("share.sess.listenLocal", { port: net.port, max })
              : t("share.sess.connectTo", { addr: netLabel })}
          </p>
          {server && (
            <div className="sess-mon-path">
              <span className="sess-mon-label">{t("share.sess.connectFrom")}</span>
              <span className="sess-share-addr">
                <span className="sess-share-addr-k">{t("share.sess.fromThisPc")}</span>
                <span className="sess-mon-code">
                  <code className="pl-mono">{addr}</code>
                  <IconButton size="sm" label={t("share.sess.copyAddr")} onClick={() => void copy(addr)}>
                    <IconCopy size={13} />
                  </IconButton>
                </span>
              </span>
              {othersAddr && (
                <span className="sess-share-addr">
                  <span className="sess-share-addr-k">{t("share.sess.fromOthers")}</span>
                  <span className="sess-mon-code">
                    <code className="pl-mono">{othersAddr}</code>
                  </span>
                </span>
              )}
            </div>
          )}
          <div className="sess-mon-label">{t("share.sess.peers")}</div>
          {peers.length === 0 ? (
            <p className="sess-mon-note">{t("share.sess.noPeers")}</p>
          ) : (
            <ul className="sess-mon-sides">
              {peers.map((p) => (
                <li key={p}>
                  <span className={`sess-mon-dot sess-share-dot dot-${sharePeerColor(p)}`} aria-hidden />
                  <span className="pl-mono sess-share-peer">{p}</span>
                  <IconButton size="sm" label={t("share.sess.copyAddr")} onClick={() => void copy(p)}>
                    <IconCopy size={12} />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}

          <div className="sess-mon-label">{t("mon.sess.notices")}</div>
          {notices.length === 0 ? (
            <p className="sess-mon-note">{rfc ? t("share.sess.noNotices") : t("share.sess.noNoticesRaw")}</p>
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
