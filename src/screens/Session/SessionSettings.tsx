// Per-session settings popover: framing (live), serial parameters (re-open), modem
// signals, view options, TCP server peers.
import { useEffect, useState } from "react";
import { api, type Framing, type Parity, type FlowControl, type SessionId } from "../../api";
import { useApp } from "../../store/app";
import { reconnect } from "../../store/sessions";
import { toast } from "../../store/toast";
import { useT } from "../../i18n";
import { describeError } from "../../lib/errors";
import { validateBaud } from "../../lib/validate";
import { FramingEditor } from "../../components/common/FramingEditor";
import { Button, Select, Switch } from "../../components/common/controls";
import { DEFAULT_SETTINGS } from "../../store/settings";

function Led({ on, label }: { on: boolean | undefined; label: string }) {
  return (
    <span className="led" title={label}>
      <span className={`led-dot${on ? " is-on" : ""}`} aria-hidden />
      <span className="led-label">{label}</span>
      <span className="visually-hidden">{on ? "on" : "off"}</span>
    </span>
  );
}

export function SessionSettings({ sessionId, onClose }: { sessionId: SessionId; onClose(): void }) {
  const t = useT();
  const s = useApp((st) => st.sessions[sessionId]);
  const settings = useApp((st) => st.settings);
  const setView = useApp((st) => st.setView);
  const patchInfo = useApp((st) => st.patchInfo);
  const patchSession = useApp((st) => st.patchSession);
  const current = s?.info.config.framing ?? settings?.defaultFraming ?? DEFAULT_SETTINGS.defaultFraming;
  const [framing, setFraming] = useState<Framing>(current);
  const tr = s?.info.config.transport;
  const serial = tr?.type === "serial" ? tr : null;
  const [baud, setBaud] = useState(String(serial?.baud ?? 115200));
  const [dataBits, setDataBits] = useState(serial?.dataBits ?? 8);
  const [parity, setParity] = useState<Parity>(serial?.parity ?? "none");
  const [stopBits, setStopBits] = useState(serial?.stopBits ?? 1);
  const [flow, setFlow] = useState<FlowControl>(serial?.flow ?? "none");

  useEffect(() => setFraming(current), [current]);

  if (!s || !tr) return null;
  const connected = s.info.state === "connected";
  const framingDirty = JSON.stringify(framing) !== JSON.stringify(current);
  const serialDirty =
    !!serial &&
    (String(serial.baud) !== baud ||
      (serial.dataBits ?? 8) !== dataBits ||
      (serial.parity ?? "none") !== parity ||
      (serial.stopBits ?? 1) !== stopBits ||
      (serial.flow ?? "none") !== flow);
  const baudErr = serial ? validateBaud(baud) : null;

  const applyFraming = async () => {
    try {
      if (connected) await api.setFraming(sessionId, framing);
      patchInfo(sessionId, { config: { ...s.info.config, framing } });
      toast(t("sess.framingApplied"), "success");
    } catch (e) {
      toast(describeError(e, t), "error");
    }
  };

  const applySerial = async () => {
    if (!serial || baudErr) return;
    onClose();
    await reconnect(sessionId, {
      ...s.info.config,
      framing,
      transport: { ...serial, type: "serial", baud: Number(baud), dataBits, parity, stopBits, flow },
    });
  };

  const setSignal = async (which: "dtr" | "rts", v: boolean) => {
    try {
      await api.setSignals(sessionId, which === "dtr" ? v : null, which === "rts" ? v : null);
      patchSession(sessionId, { [which]: v });
    } catch (e) {
      toast(describeError(e, t), "error");
    }
  };

  return (
    <div className="sess-settings">
      <section>
        <h3 className="sess-settings-h">{t("sess.framing")}</h3>
        <div className="pl-form">
          <FramingEditor value={framing} onChange={setFraming} />
        </div>
        <div className="sess-settings-actions">
          <Button size="sm" variant="primary" disabled={!framingDirty} onClick={() => void applyFraming()}>
            {t("common.apply")}
          </Button>
        </div>
      </section>

      {serial && (
        <section>
          <h3 className="sess-settings-h">{t("sess.serial")}</h3>
          <div className="pl-form">
            <label className="pl-form-label" htmlFor="ss-baud">
              {t("start.baud")}
            </label>
            <input
              id="ss-baud"
              className={`pl-input pl-mono${baudErr ? " is-invalid" : ""}`}
              inputMode="numeric"
              value={baud}
              onChange={(e) => setBaud(e.target.value.replace(/[^\d]/g, ""))}
            />
            <span className="pl-form-label">{t("sess.format")}</span>
            <div className="pl-form-inline">
              <Select aria-label={t("serial.dataBits")} value={dataBits} onChange={(e) => setDataBits(Number(e.target.value))}>
                {[5, 6, 7, 8].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </Select>
              <Select aria-label={t("serial.parity")} value={parity} onChange={(e) => setParity(e.target.value as Parity)}>
                <option value="none">N</option>
                <option value="even">E</option>
                <option value="odd">O</option>
              </Select>
              <Select aria-label={t("serial.stopBits")} value={stopBits} onChange={(e) => setStopBits(Number(e.target.value))}>
                <option value={1}>1</option>
                <option value={2}>2</option>
              </Select>
            </div>
            <label className="pl-form-label" htmlFor="ss-flow">
              {t("serial.flow")}
            </label>
            <Select id="ss-flow" value={flow} onChange={(e) => setFlow(e.target.value as FlowControl)}>
              <option value="none">{t("serial.flow.none")}</option>
              <option value="hardware">{t("serial.flow.hardware")}</option>
              <option value="software">{t("serial.flow.software")}</option>
            </Select>
          </div>
          <div className="sess-settings-actions">
            <Button size="sm" variant="primary" disabled={!serialDirty || !!baudErr} onClick={() => void applySerial()}>
              {t("sess.applyReconnect")}
            </Button>
          </div>

          <h3 className="sess-settings-h">{t("sess.signals")}</h3>
          <div className="sess-signals">
            <span className="sess-signal">
              <Switch label="DTR" checked={s.dtr ?? true} disabled={!connected} onChange={(v) => void setSignal("dtr", v)} />
              DTR
            </span>
            <span className="sess-signal">
              <Switch label="RTS" checked={s.rts ?? true} disabled={!connected} onChange={(v) => void setSignal("rts", v)} />
              RTS
            </span>
            <span className="sess-leds">
              <Led on={s.signals?.cts} label="CTS" />
              <Led on={s.signals?.dsr} label="DSR" />
              <Led on={s.signals?.cd} label="CD" />
              <Led on={s.signals?.ri} label="RI" />
            </span>
          </div>
          <div className="sess-settings-actions">
            <Button
              size="sm"
              disabled={!connected}
              onClick={() => api.sendBreak(sessionId, 250).catch((e) => toast(describeError(e, t), "error"))}
            >
              {t("sess.sendBreak")}
            </Button>
          </div>
        </section>
      )}

      {tr.type === "tcpServer" && (
        <section>
          <h3 className="sess-settings-h">{t("sess.peers", { n: s.info.peers.length })}</h3>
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
        </section>
      )}

      <section>
        <h3 className="sess-settings-h">{t("sess.view")}</h3>
        <div className="sess-toggles">
          <label className="sess-toggle">
            <Switch
              label={t("sess.ansi")}
              checked={s.view.ansiColors !== false}
              onChange={(v) => setView(sessionId, { ansiColors: v })}
            />
            {t("sess.ansi")}
          </label>
          <label className="sess-toggle">
            <Switch label={t("sess.showTx")} checked={s.view.showTx !== false} onChange={(v) => setView(sessionId, { showTx: v })} />
            {t("sess.showTx")}
          </label>
        </div>
      </section>
    </div>
  );
}
