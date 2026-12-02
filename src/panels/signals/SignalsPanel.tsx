import { useEffect, useRef, useState, type ReactNode } from "react";
import { IconBroadcast, IconPlugConnected, IconSend, IconUsers } from "@tabler/icons-react";
import { api } from "../../api";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { onCoreEvent } from "../../store/events";
import { frames } from "../../store/frames";
import { Empty, Select, Switch } from "../ui/controls";
import { errorText } from "../ui/errors";
import type { PanelProps } from "../registry";
import "../ui/ui.css";
import "./signals.css";

export function SignalsPanel({ sessionId }: PanelProps) {
  const t = useT();
  const s = useApp((st) => st.sessions[sessionId]);
  if (!s) return <Empty title={t("panels.noSession")} />;
  const type = s.info.config.transport.type;
  return (
    <div className="pp-panel">
      <div className="pp-body">
        {type === "serial" ? (
          <SerialSignals sessionId={sessionId} />
        ) : type === "tcpServer" ? (
          <TcpPeers sessionId={sessionId} />
        ) : type === "udp" ? (
          <UdpPeers sessionId={sessionId} />
        ) : (
          <Empty icon={<IconPlugConnected size={24} />} title={t("signals.tcpClient")} hint={t("signals.tcpClientHint")} />
        )}
      </div>
    </div>
  );
}

function SerialSignals({ sessionId }: PanelProps) {
  const t = useT();
  const s = useApp((st) => st.sessions[sessionId])!;
  const patchSession = useApp((st) => st.patchSession);
  const connected = s.info.state === "connected";
  const cfg = s.info.config.transport.type === "serial" ? s.info.config.transport : null;
  const dtr = s.dtr ?? cfg?.dtr ?? true;
  const rts = s.rts ?? cfg?.rts ?? true;
  const sig = s.signals;
  const [breakMs, setBreakMs] = useState("250");
  const [error, setError] = useState<string | null>(null);
  const [breaking, setBreaking] = useState(false);

  const set = async (which: "dtr" | "rts", v: boolean) => {
    setError(null);
    try {
      await api.setSignals(sessionId, which === "dtr" ? v : null, which === "rts" ? v : null);
      patchSession(sessionId, { [which]: v });
    } catch (e) {
      setError(errorText(e));
    }
  };

  const sendBreak = async () => {
    setError(null);
    setBreaking(true);
    try {
      await api.sendBreak(sessionId, Number(breakMs));
    } catch (e) {
      setError(errorText(e));
    } finally {
      window.setTimeout(() => setBreaking(false), Number(breakMs));
    }
  };

  const leds: [string, boolean | undefined, string][] = [
    ["CTS", sig?.cts, t("signals.cts")],
    ["DSR", sig?.dsr, t("signals.dsr")],
    ["CD", sig?.cd, t("signals.cd")],
    ["RI", sig?.ri, t("signals.ri")],
  ];

  return (
    <div className="pp-sig">
      <div className="pp-section-title">{t("signals.outputs")}</div>
      <div className="pp-sig-outs">
        <div className="pp-sig-row">
          <Switch checked={dtr} onChange={(v) => void set("dtr", v)} disabled={!connected} label="DTR" />
          <span className="pp-muted">{t("signals.dtr")}</span>
        </div>
        <div className="pp-sig-row">
          <Switch checked={rts} onChange={(v) => void set("rts", v)} disabled={!connected} label="RTS" />
          <span className="pp-muted">{t("signals.rts")}</span>
        </div>
      </div>

      <div className="pp-section-title">{t("signals.inputs")}</div>
      <div className="pp-sig-leds">
        {leds.map(([name, on, desc]) => (
          <div key={name} className="pp-sig-led" title={desc}>
            <span className={`pp-led ${on ? "is-on" : ""}`} />
            <span className="pp-sig-led-name">{name}</span>
          </div>
        ))}
      </div>
      {!sig && connected && <div className="pp-field-hint">{t("signals.noInputs")}</div>}

      <div className="pp-section-title">{t("signals.break")}</div>
      <div className="pp-sig-break">
        <Select
          value={breakMs}
          options={["100", "250", "500", "1000"].map((v) => ({ value: v, label: `${v} ms` }))}
          onChange={setBreakMs}
        />
        <button className={`pp-btn ${breaking ? "pp-btn-primary" : ""}`} disabled={!connected || breaking} onClick={() => void sendBreak()}>
          {t("signals.sendBreak")}
        </button>
      </div>
      {!connected && <div className="pp-field-hint">{t("signals.offline")}</div>}
      {error && <div className="pp-sig-error">{error}</div>}
    </div>
  );
}

interface PeerRow {
  addr: string;
  live: boolean;
  /** ms since epoch: last activity / disconnect time */
  at: number;
  count?: number;
}

function PeerList({ sessionId, peers, emptyTitle, emptyHint, icon }: { sessionId: number; peers: PeerRow[]; emptyTitle: string; emptyHint: string; icon: ReactNode }) {
  const t = useT();
  const [open, setOpen] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);

  const send = async (addr: string) => {
    if (!text) return;
    setError(null);
    try {
      await api.send({ session: sessionId, payload: { data: text, format: "escaped" }, target: { kind: "peer", addr } });
      setText("");
    } catch (e) {
      setError(errorText(e));
    }
  };

  if (peers.length === 0) return <Empty icon={icon} title={emptyTitle} hint={emptyHint} />;
  return (
    <div className="pp-peers">
      {peers.map((p) => (
        <div key={p.addr} className={`pp-peer ${p.live ? "" : "is-gone"}`}>
          <div className="pp-peer-row">
            <span className={`pp-led ${p.live ? "is-on" : ""}`} />
            <span className="pp-peer-addr">{p.addr}</span>
            {p.count != null && <span className="pp-muted pp-peer-meta">{t("signals.packets", { n: p.count })}</span>}
            {!p.live && <span className="pp-muted pp-peer-meta">{t("signals.disconnected")}</span>}
            {p.live && (
              <button className={`pp-icon-btn ${open === p.addr ? "is-on" : ""}`} title={t("signals.sendTo")} onClick={() => setOpen(open === p.addr ? null : p.addr)}>
                <IconSend size={14} />
              </button>
            )}
          </div>
          {open === p.addr && p.live && (
            <form
              className="pp-peer-send"
              onSubmit={(e) => {
                e.preventDefault();
                void send(p.addr);
              }}
            >
              <input
                className="pp-input pp-mono"
                autoFocus
                value={text}
                placeholder={t("signals.sendPlaceholder")}
                onChange={(e) => setText(e.target.value)}
              />
              <button className="pp-btn pp-btn-sm pp-btn-primary" disabled={!text}>
                {t("signals.send")}
              </button>
            </form>
          )}
        </div>
      ))}
      {error && <div className="pp-sig-error">{error}</div>}
    </div>
  );
}

function TcpPeers({ sessionId }: PanelProps) {
  const t = useT();
  const live = useApp((st) => st.sessions[sessionId]?.info.peers ?? []);
  const [gone, setGone] = useState<{ addr: string; at: number }[]>([]);

  useEffect(() => {
    const off1 = onCoreEvent("peerDisconnected", (e) => {
      if (e.session !== sessionId) return;
      setGone((g) => [{ addr: e.peer, at: Date.now() }, ...g.filter((x) => x.addr !== e.peer)].slice(0, 8));
    });
    const off2 = onCoreEvent("peerConnected", (e) => {
      if (e.session !== sessionId) return;
      setGone((g) => g.filter((x) => x.addr !== e.peer));
    });
    const id = window.setInterval(() => setGone((g) => (g.some((x) => Date.now() - x.at > 30_000) ? g.filter((x) => Date.now() - x.at <= 30_000) : g)), 5000);
    return () => {
      off1();
      off2();
      window.clearInterval(id);
    };
  }, [sessionId]);

  const rows: PeerRow[] = [
    ...live.map((addr) => ({ addr, live: true, at: Date.now() })),
    ...gone.filter((g) => !live.includes(g.addr)).map((g) => ({ addr: g.addr, live: false, at: g.at })),
  ];
  return (
    <>
      <div className="pp-section-title">{t("signals.clients", { n: live.length })}</div>
      <PeerList sessionId={sessionId} peers={rows} icon={<IconUsers size={24} />} emptyTitle={t("signals.noClients")} emptyHint={t("signals.noClientsHint")} />
      {live.length > 0 && <div className="pp-field-hint pp-sig-note">{t("signals.disconnectHint")}</div>}
    </>
  );
}

function UdpPeers({ sessionId }: PanelProps) {
  const t = useT();
  const [peers, setPeers] = useState<{ addr: string; at: number; count: number }[]>([]);
  const mapRef = useRef(new Map<string, { at: number; count: number }>());

  useEffect(() => {
    const map = mapRef.current;
    map.clear();
    const add = (list: readonly { dir: string; peer?: string; ts: number }[]) => {
      let changed = false;
      for (const f of list) {
        if (f.dir !== "rx" || !f.peer) continue;
        const cur = map.get(f.peer);
        map.set(f.peer, { at: f.ts / 1000, count: (cur?.count ?? 0) + 1 });
        changed = true;
      }
      return changed;
    };
    const publish = () =>
      setPeers(
        [...map.entries()]
          .map(([addr, v]) => ({ addr, ...v }))
          .sort((a, b) => b.at - a.at)
          .slice(0, 12),
      );
    add(frames.get(sessionId).slice(-5000));
    publish();
    let dirty = false;
    const unsub = frames.subscribe(sessionId, (added) => {
      if (add(added)) dirty = true;
    });
    const id = window.setInterval(() => {
      if (dirty) {
        dirty = false;
        publish();
      }
    }, 500);
    return () => {
      unsub();
      window.clearInterval(id);
    };
  }, [sessionId]);

  return (
    <>
      <div className="pp-section-title">{t("signals.udpPeers")}</div>
      <PeerList
        sessionId={sessionId}
        peers={peers.map((p) => ({ addr: p.addr, live: true, at: p.at, count: p.count }))}
        icon={<IconBroadcast size={24} />}
        emptyTitle={t("signals.noUdp")}
        emptyHint={t("signals.noUdpHint")}
      />
    </>
  );
}
