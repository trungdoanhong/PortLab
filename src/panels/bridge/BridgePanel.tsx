import { useCallback, useEffect, useRef, useState } from "react";
import { IconArrowsExchange, IconArrowRight, IconPlayerStopFilled, IconPlugConnected } from "@tabler/icons-react";
import { api, type BridgeInfo, type JobId } from "../../api";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { onCoreEvent } from "../../store/events";
import { Empty, Field, Select } from "../ui/controls";
import { errorText } from "../ui/errors";
import { formatBytes } from "../ui/format";
import type { PanelProps } from "../registry";
import "../ui/ui.css";
import "./bridge.css";

interface Stopped {
  id: JobId;
  peer: number;
  reason: string;
  at: number;
}

export function BridgePanel({ sessionId }: PanelProps) {
  const t = useT();
  const order = useApp((s) => s.order);
  const sessions = useApp((s) => s.sessions);
  const others = order.filter((id) => id !== sessionId && sessions[id]);
  const [target, setTarget] = useState<string>("");
  const [bidi, setBidi] = useState(true);
  const [bridges, setBridges] = useState<BridgeInfo[]>([]);
  const [stopped, setStopped] = useState<Stopped[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (target && others.includes(Number(target))) return;
    setTarget(others.length ? String(others[0]) : "");
  }, [others, target]);

  const refresh = useCallback(() => {
    api
      .listBridges()
      .then((all) => setBridges(all.filter((b) => b.config.a === sessionId || b.config.b === sessionId)))
      .catch(() => {});
  }, [sessionId]);

  useEffect(() => {
    refresh();
    const id = window.setInterval(refresh, 1000);
    return () => window.clearInterval(id);
  }, [refresh]);

  const bridgesRef = useRef(bridges);
  bridgesRef.current = bridges;
  useEffect(
    () =>
      onCoreEvent("bridgeStopped", (e) => {
        const b = bridgesRef.current.find((x) => x.id === e.id);
        if (!b) return;
        const peer = b.config.a === sessionId ? b.config.b : b.config.a;
        setStopped((s) => [{ id: e.id, peer, reason: e.reason, at: Date.now() }, ...s].slice(0, 5));
        setBridges((prev) => prev.filter((x) => x.id !== e.id));
      }),
    [sessionId],
  );

  const name = (id: number) => sessions[id]?.info.name ?? `#${id}`;

  const start = async () => {
    if (!target) return;
    setBusy(true);
    setError(null);
    try {
      await api.startBridge({ a: sessionId, b: Number(target), bidirectional: bidi });
      refresh();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const stop = async (id: JobId) => {
    try {
      await api.stopBridge(id);
      setBridges((prev) => prev.filter((b) => b.id !== id));
    } catch (e) {
      setError(errorText(e));
    }
  };

  if (others.length === 0 && bridges.length === 0) {
    return (
      <div className="pp-panel">
        <Empty icon={<IconArrowsExchange size={24} />} title={t("bridge.needTwo")} hint={t("bridge.needTwoHint")}>
          <button className="pp-btn" onClick={() => useApp.getState().showStart()}>
            <IconPlugConnected size={14} /> {t("bridge.openAnother")}
          </button>
        </Empty>
      </div>
    );
  }

  return (
    <div className="pp-panel pp-bridge">
      <div className="pp-body">
        <div className="pp-bridge-form">
          <Field label={t("bridge.target")}>
            <Select
              value={target}
              options={others.map((id) => ({ value: String(id), label: name(id) }))}
              onChange={setTarget}
              disabled={others.length === 0}
            />
          </Field>
          <label className="pp-check">
            <input type="checkbox" checked={bidi} onChange={(e) => setBidi(e.target.checked)} />
            <span>{t("bridge.bidi")}</span>
          </label>
          <div className="pp-bridge-diagram" aria-hidden>
            <span>{name(sessionId)}</span>
            {bidi ? <IconArrowsExchange size={14} /> : <IconArrowRight size={14} />}
            <span>{target ? name(Number(target)) : "—"}</span>
          </div>
          <button className="pp-btn pp-btn-primary" onClick={() => void start()} disabled={!target || busy}>
            {t("bridge.start")}
          </button>
          {error && <div className="pp-bridge-error">{error}</div>}
        </div>

        {bridges.length > 0 && (
          <>
            <div className="pp-section-title">{t("bridge.active")}</div>
            <div className="pp-bridge-list">
              {bridges.map((b) => {
                const mineIsA = b.config.a === sessionId;
                const peer = mineIsA ? b.config.b : b.config.a;
                const out = mineIsA ? b.bytesAToB : b.bytesBToA;
                const inn = mineIsA ? b.bytesBToA : b.bytesAToB;
                const bidirectional = b.config.bidirectional !== false;
                return (
                  <div key={b.id} className="pp-bridge-row">
                    <span className="pp-bridge-live" />
                    <div className="pp-bridge-info">
                      <div className="pp-bridge-name">
                        {name(sessionId)} {bidirectional ? "⇄" : mineIsA ? "→" : "←"} {name(peer)}
                      </div>
                      <div className="pp-bridge-bytes">
                        {(bidirectional || mineIsA) && <span>→ {formatBytes(out)}</span>}
                        {(bidirectional || !mineIsA) && <span>← {formatBytes(inn)}</span>}
                      </div>
                    </div>
                    <button className="pp-btn pp-btn-sm" onClick={() => void stop(b.id)}>
                      <IconPlayerStopFilled size={11} /> {t("bridge.stop")}
                    </button>
                  </div>
                );
              })}
            </div>
          </>
        )}

        {stopped.length > 0 && (
          <>
            <div className="pp-section-title">{t("bridge.stopped")}</div>
            {stopped.map((s) => (
              <div key={`${s.id}-${s.at}`} className="pp-bridge-stopped">
                <span>{t("bridge.stoppedWith", { name: name(s.peer) })}</span>
                <span className="pp-muted">{s.reason}</span>
              </div>
            ))}
          </>
        )}
      </div>
    </div>
  );
}
