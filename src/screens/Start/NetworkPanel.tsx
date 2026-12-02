import { useState } from "react";
import { IconChevronDown, IconChevronRight } from "@tabler/icons-react";
import type { SessionConfig, TransportConfig } from "../../api";
import { useApp } from "../../store/app";
import { connect } from "../../store/sessions";
import { DEFAULT_SETTINGS } from "../../store/settings";
import { useT } from "../../i18n";
import { describeError } from "../../lib/errors";
import { validateHost, validatePort } from "../../lib/validate";
import { Banner, Button, Segmented, Select, Spinner, Switch } from "../../components/common/controls";
import { FramingEditor } from "../../components/common/FramingEditor";
import { useStart, type NetForm, type NetType } from "./startStore";

type FieldKey = "host" | "port" | "serverPort" | "udpLocalPort" | "udpRemoteHost" | "udpRemotePort";

function errorsFor(n: NetForm): Partial<Record<FieldKey, string>> {
  const e: Partial<Record<FieldKey, string>> = {};
  const put = (k: FieldKey, v: string | null) => {
    if (v) e[k] = v;
  };
  if (n.type === "tcpClient") {
    put("host", validateHost(n.host));
    put("port", validatePort(n.port));
  } else if (n.type === "tcpServer") {
    put("serverPort", validatePort(n.serverPort));
  } else {
    put("udpLocalPort", validatePort(n.udpLocalPort, true));
    const hasRemote = n.udpRemoteHost.trim() !== "" || n.udpRemotePort.trim() !== "";
    if (hasRemote) {
      put("udpRemoteHost", validateHost(n.udpRemoteHost));
      put("udpRemotePort", validatePort(n.udpRemotePort));
    }
  }
  return e;
}

function toTransport(n: NetForm): TransportConfig {
  const num = (s: string, d: number) => (s.trim() === "" ? d : Number(s));
  if (n.type === "tcpClient")
    return {
      type: "tcpClient",
      host: n.host.trim(),
      port: Number(n.port),
      autoReconnect: n.autoReconnect,
      reconnectIntervalMs: 2000,
      connectTimeoutMs: num(n.connectTimeoutMs, 5000),
    };
  if (n.type === "tcpServer")
    return { type: "tcpServer", bind: n.bind, port: Number(n.serverPort), maxClients: num(n.maxClients, 8) };
  const hasRemote = n.udpRemoteHost.trim() !== "";
  return {
    type: "udp",
    bind: n.udpBind,
    localPort: Number(n.udpLocalPort),
    remoteHost: hasRemote ? n.udpRemoteHost.trim() : null,
    remotePort: hasRemote ? Number(n.udpRemotePort) : null,
    broadcast: n.broadcast,
  };
}

export function NetworkPanel() {
  const t = useT();
  const st = useStart();
  const settings = useApp((s) => s.settings);
  const n = st.net;
  const [touched, setTouched] = useState<Partial<Record<FieldKey, boolean>>>({});
  const [submitted, setSubmitted] = useState(false);
  const errs = errorsFor(n);
  const show = (k: FieldKey) => (submitted || touched[k]) && errs[k];
  const framing = st.netFraming ?? settings?.defaultFraming ?? DEFAULT_SETTINGS.defaultFraming;

  const field = (k: FieldKey, label: string, opts: { placeholder?: string; width?: "port" | "host"; mono?: boolean } = {}) => {
    const err = show(k);
    return (
      <div className={`net-field net-field-${opts.width ?? "host"}`}>
        <label className="start-label" htmlFor={`net-${k}`}>
          {label}
        </label>
        <input
          id={`net-${k}`}
          className={`pl-input pl-mono${err ? " is-invalid" : ""}`}
          value={n[k]}
          placeholder={opts.placeholder}
          inputMode={opts.width === "port" ? "numeric" : undefined}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          aria-invalid={!!err}
          aria-describedby={err ? `net-${k}-err` : undefined}
          onChange={(e) => st.setNet({ [k]: e.target.value } as Partial<NetForm>)}
          onBlur={() => setTouched((x) => ({ ...x, [k]: true }))}
        />
        {err && (
          <span id={`net-${k}-err`} className="net-error">
            {t(err)}
          </span>
        )}
      </div>
    );
  };

  const doConnect = async () => {
    setSubmitted(true);
    if (Object.keys(errs).length || st.connecting) return;
    const config: SessionConfig = { transport: toTransport(n), framing };
    st.set({ connecting: true, error: null });
    try {
      await connect(config);
      st.set({ connecting: false });
      setSubmitted(false);
    } catch (e) {
      st.set({ connecting: false, error: describeError(e, t) });
    }
  };

  return (
    <form
      className="start-form"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void doConnect();
      }}
    >
      <Segmented<NetType>
        label={t("net.type")}
        value={n.type}
        onChange={(type) => {
          st.setNet({ type });
          setSubmitted(false);
        }}
        options={[
          { value: "tcpClient", label: t("net.tcpClient") },
          { value: "tcpServer", label: t("net.tcpServer") },
          { value: "udp", label: "UDP" },
        ]}
      />
      <p className="net-help">{t(`net.help.${n.type}`)}</p>

      {n.type === "tcpClient" && (
        <div className="net-row">
          {field("host", t("net.host"), { placeholder: "192.168.4.1" })}
          {field("port", t("net.port"), { placeholder: "8080", width: "port" })}
        </div>
      )}
      {n.type === "tcpServer" && (
        <div className="net-row">
          <div className="net-field net-field-host">
            <label className="start-label" htmlFor="net-bind">
              {t("net.listenOn")}
            </label>
            <Select id="net-bind" value={n.bind} onChange={(e) => st.setNet({ bind: e.target.value })}>
              <option value="0.0.0.0">{t("net.bind.all")}</option>
              <option value="127.0.0.1">{t("net.bind.local")}</option>
            </Select>
          </div>
          {field("serverPort", t("net.port"), { placeholder: "5000", width: "port" })}
        </div>
      )}
      {n.type === "udp" && (
        <>
          <div className="net-row">
            <div className="net-field net-field-host">
              <label className="start-label" htmlFor="net-ubind">
                {t("net.listenOn")}
              </label>
              <Select id="net-ubind" value={n.udpBind} onChange={(e) => st.setNet({ udpBind: e.target.value })}>
                <option value="0.0.0.0">{t("net.bind.all")}</option>
                <option value="127.0.0.1">{t("net.bind.local")}</option>
              </Select>
            </div>
            {field("udpLocalPort", t("net.localPort"), { placeholder: "5001", width: "port" })}
          </div>
          <div className="net-row">
            {field("udpRemoteHost", t("net.remoteHost"), { placeholder: t("net.optional") })}
            {field("udpRemotePort", t("net.port"), { placeholder: "5000", width: "port" })}
          </div>
        </>
      )}

      <div className="start-adv">
        <button
          type="button"
          className="start-adv-toggle"
          aria-expanded={st.showNetAdvanced}
          onClick={() => st.set({ showNetAdvanced: !st.showNetAdvanced })}
        >
          {st.showNetAdvanced ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
          <span>{t("start.advanced")}</span>
        </button>
        {st.showNetAdvanced && (
          <div className="start-adv-grid">
            {n.type === "tcpClient" && (
              <>
                <span className="pl-form-label">{t("net.autoReconnect")}</span>
                <Switch label={t("net.autoReconnect")} checked={n.autoReconnect} onChange={(v) => st.setNet({ autoReconnect: v })} />
                <label className="pl-form-label" htmlFor="net-cto">
                  {t("net.connectTimeout")}
                </label>
                <div className="pl-form-inline">
                  <input
                    id="net-cto"
                    className="pl-input pl-num"
                    inputMode="numeric"
                    value={n.connectTimeoutMs}
                    onChange={(e) => st.setNet({ connectTimeoutMs: e.target.value.replace(/[^\d]/g, "") })}
                  />
                  <span className="pl-unit">ms</span>
                </div>
              </>
            )}
            {n.type === "tcpServer" && (
              <>
                <label className="pl-form-label" htmlFor="net-max">
                  {t("net.maxClients")}
                </label>
                <input
                  id="net-max"
                  className="pl-input pl-num"
                  inputMode="numeric"
                  value={n.maxClients}
                  onChange={(e) => st.setNet({ maxClients: e.target.value.replace(/[^\d]/g, "") })}
                />
                <span />
                <span />
              </>
            )}
            {n.type === "udp" && (
              <>
                <span className="pl-form-label">{t("net.broadcast")}</span>
                <Switch label={t("net.broadcast")} checked={n.broadcast} onChange={(v) => st.setNet({ broadcast: v })} />
                <span />
                <span />
              </>
            )}
            <FramingEditor value={framing} onChange={(f) => st.set({ netFraming: f })} />
          </div>
        )}
      </div>

      <Button
        type="submit"
        variant="primary"
        size="lg"
        block
        disabled={st.connecting}
        icon={st.connecting ? <Spinner size={14} /> : undefined}
      >
        {st.connecting ? t("start.connecting") : n.type === "tcpClient" ? t("start.connect") : t("net.start")}
      </Button>
      {st.error && (
        <Banner kind="danger" onClose={() => st.set({ error: null })} closeLabel={t("common.close")}>
          {st.error}
        </Banner>
      )}
    </form>
  );
}
