// Start screen → Share tab: expose a real COM port on the network (TCP server or client,
// optional RFC 2217), or create a virtual COM port backed by a network connection.
import { useEffect, useMemo, useState } from "react";
import {
  IconAlertTriangle,
  IconChevronDown,
  IconChevronRight,
  IconExternalLink,
  IconPlugConnectedX,
  IconRefresh,
  IconShare,
  IconWorldUpload,
  IconWorldDownload,
} from "@tabler/icons-react";
import type { SessionConfig } from "../../api";
import { useApp } from "../../store/app";
import { connect } from "../../store/sessions";
import { addStartup } from "../../store/startup";
import { refreshPorts } from "../../store/eventLoop";
import { toast } from "../../store/toast";
import { useAppOs } from "../../store/appInfo";
import { useT } from "../../i18n";
import { describeError } from "../../lib/errors";
import { serialShort } from "../../lib/format";
import { isCom0comPort, type OsFamily } from "../../lib/monitor";
import {
  BIND_ALL,
  BIND_LOCAL,
  buildComShareTransport,
  buildShareNet,
  buildVirtualShareTransport,
  DEFAULT_SHARE_LOCAL,
  DEFAULT_VSHARE_LOCAL,
  formVirtualPath,
  shareNetLabel,
  shareTitle,
  validateComShare,
  validateVirtualShare,
  type ShareErrors,
  type ShareField,
  type ShareKind,
  type ShareNetForm,
  type ShareRole,
} from "../../lib/share";
import { Banner, Button, IconButton, Segmented, Select, Spinner, Switch } from "../../components/common/controls";
import { FramingEditor } from "../../components/common/FramingEditor";
import { openExternal } from "../../components/mcp/util";
import { DeviceCards, LineOptionsGrid } from "./SerialFields";
import { portsInUse } from "./SerialPanel";
import {
  BaudRow,
  Com0comHelp,
  FieldError,
  Link,
  ModeCard,
  NameField,
  Node,
  VirtualPortPicker,
} from "./MonitorPanel";
import { MONITOR_FRAMING, useStart } from "./startStore";

export const SHARING_DOCS_URL = "https://github.com/trungdoanhong/PortLab/blob/main/docs/sharing.md";

/** "Pick a device" style errors are only shown after the first submit. */
const PICK_ERRORS = new Set(["share.err.pickDevice", "mon.err.pickVirtual"]);

function MiniDiagram({ left, right }: { left: string; right: string }) {
  return (
    <span className="share-mini pl-mono" aria-hidden>
      <span>{left}</span>
      <span className="share-mini-arrow">⇄</span>
      <span className="share-mini-pl">PortLab</span>
      <span className="share-mini-arrow">⇄</span>
      <span>{right}</span>
    </span>
  );
}

/** Network side fields (role, address/port, bind, max clients). */
function NetFields({
  idPrefix,
  kind,
  net,
  onChange,
  shown,
}: {
  idPrefix: string;
  kind: ShareKind;
  net: ShareNetForm;
  onChange(p: Partial<ShareNetForm>): void;
  shown(k: ShareField): string | null;
}) {
  const t = useT();
  const id = (s: string) => `${idPrefix}-${s}`;
  const roles: { value: ShareRole; label: string }[] =
    kind === "com"
      ? [
          { value: "server", label: t("share.net.server") },
          { value: "client", label: t("share.net.client") },
        ]
      : [
          { value: "client", label: t("share.vnet.client") },
          { value: "server", label: t("share.vnet.server") },
        ];
  const help =
    kind === "com"
      ? net.role === "server"
        ? t("share.net.serverHelp")
        : t("share.net.clientHelp")
      : net.role === "server"
        ? t("share.vnet.serverHelp")
        : t("share.vnet.clientHelp");

  const input = (k: "listenPort" | "maxClients" | "host" | "port", label: string, placeholder: string, port = true) => {
    const err = shown(k);
    return (
      <div className={`net-field ${port ? "net-field-port" : "net-field-host"}`}>
        <label className="start-label" htmlFor={id(k)}>
          {label}
        </label>
        <input
          id={id(k)}
          className={`pl-input pl-mono${err ? " is-invalid" : ""}`}
          value={net[k]}
          placeholder={placeholder}
          inputMode={port ? "numeric" : undefined}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          aria-invalid={!!err}
          aria-describedby={err ? id(`${k}-err`) : undefined}
          onChange={(e) => onChange({ [k]: port ? e.target.value.replace(/[^\d]/g, "") : e.target.value })}
        />
        {err && (
          <span id={id(`${k}-err`)} className="net-error">
            {t(err)}
          </span>
        )}
      </div>
    );
  };

  const portText = /^\d+$/.test(net.listenPort.trim()) ? net.listenPort.trim() : "5000";
  const local = net.bind === BIND_LOCAL;

  return (
    <div className="share-net">
      <Segmented<ShareRole>
        label={t("share.net.roleLabel")}
        className="share-roles"
        value={net.role}
        onChange={(role) => onChange({ role })}
        options={roles}
      />
      <p className="net-help">{help}</p>
      {net.role === "server" ? (
        <>
          <div className="net-row share-net-row">
            <div className="net-field net-field-host">
              <label className="start-label" htmlFor={id("bind")}>
                {t("net.listenOn")}
              </label>
              <Select id={id("bind")} value={net.bind} onChange={(e) => onChange({ bind: e.target.value })}>
                <option value={BIND_ALL}>{t("net.bind.all")}</option>
                <option value={BIND_LOCAL}>{t("net.bind.local")}</option>
              </Select>
            </div>
            {input("listenPort", t("net.port"), kind === "com" ? "5000" : "4001")}
            {kind === "com" && input("maxClients", t("net.maxClients"), "8")}
          </div>
          <p className="mon-hint share-addr-hint">
            {local
              ? t("share.net.addrHintLocal", { port: portText })
              : t("share.net.addrHint", { addr: `${t("share.net.thisPcIp")}:${portText}` })}
          </p>
          {!local && kind === "com" && (
            <p className="share-warning" role="note">
              <IconAlertTriangle size={14} aria-hidden />
              <span>{t("share.net.openWarning", { port: portText })}</span>
            </p>
          )}
        </>
      ) : (
        <div className="net-row">
          {input("host", t("net.host"), "192.168.1.50", false)}
          {input("port", t("net.port"), kind === "com" ? "5000" : "4001")}
        </div>
      )}
    </div>
  );
}

function RfcSwitch({ label, hint, checked, onChange }: { label: string; hint: string; checked: boolean; onChange(v: boolean): void }) {
  return (
    <label className="mon-switch">
      <Switch label={label} checked={checked} onChange={onChange} />
      <span className="mon-switch-text">
        <span>{label}</span>
        <span className="mon-hint">{hint}</span>
      </span>
    </label>
  );
}

function safeNet(n: ShareNetForm, fallbackPort: number) {
  const num = (s: string) => (/^\d+$/.test(s.trim()) && Number(s) > 0 && Number(s) < 65536 ? Number(s) : fallbackPort);
  return buildShareNet({
    ...n,
    listenPort: String(num(n.listenPort)),
    port: String(num(n.port)),
    host: n.host.trim() || "host",
    maxClients: /^\d+$/.test(n.maxClients.trim()) ? n.maxClients : "",
  });
}

export function SharePanel() {
  const t = useT();
  const os: OsFamily = useAppOs();
  const ports = useApp((s) => s.ports);
  const newPorts = useApp((s) => s.newPorts);
  const sessions = useApp((s) => s.sessions);
  const form = useStart((s) => s.share);
  const connecting = useStart((s) => s.connecting);
  const error = useStart((s) => s.error);
  const { set, setShare, setComShare, setVirtShare } = useStart.getState();
  const [submitted, setSubmitted] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);

  const win = os === "windows";
  const inUse = useMemo(() => portsInUse(sessions), [sessions]);
  const virtualPorts = useMemo(() => ports.filter(isCom0comPort), [ports]);
  const realPorts = useMemo(() => (win ? ports.filter((p) => !isCom0comPort(p)) : ports), [ports, win]);
  const sorted = useMemo(
    () => [...realPorts].sort((a, b) => Number(newPorts.includes(b.name)) - Number(newPorts.includes(a.name))),
    [realPorts, newPorts],
  );
  const known = (name: string | null) => (name && ports.some((p) => p.name === name) ? name : null);

  const com = { ...form.com, device: known(form.com.device) };
  const virt = form.virt;
  const virtualPath = form.virtualTouched ? virt.virtualPath : formVirtualPath(virt.net);

  // Pre-select a free device and a com0com port (Windows).
  useEffect(() => {
    const cur = useStart.getState().share;
    if (!known(cur.com.device)) {
      const free = sorted.find((p) => !inUse.has(p.name));
      if (free) setComShare({ device: free.name });
    }
    if (win && !cur.virt.winPort && virtualPorts.length) {
      const pick = virtualPorts.find((p) => /^CNCB/i.test(p.name)) ?? virtualPorts[virtualPorts.length - 1];
      setVirtShare({ winPort: pick.name });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sorted, inUse, win, virtualPorts]);

  const virtForm = { ...virt, virtualPath: form.virtualTouched ? virt.virtualPath : "" };
  const errs: ShareErrors = form.mode === "com" ? validateComShare(com) : validateVirtualShare(virtForm, os);
  if (form.mode === "com" && !errs.device && com.device && inUse.has(com.device)) errs.device = "mon.err.inUse";
  if (form.mode === "virtual" && win && !errs.virtualPort && virt.winPort && inUse.has(virt.winPort))
    errs.virtualPort = "mon.err.inUse";
  const shown = (k: ShareField) => {
    const e = errs[k];
    return e && (submitted || !PICK_ERRORS.has(e)) ? e : null;
  };
  const hasErrors = Object.keys(errs).length > 0;
  const framing = form.framing ?? MONITOR_FRAMING;
  const lines = form.mode === "com" ? com : virt;
  const setLines = form.mode === "com" ? setComShare : setVirtShare;

  // Live preview values for the diagram and the automatic session name.
  const previewNet = form.mode === "com" ? safeNet(com.net, 5000) : safeNet(virt.net, 4001);
  const netLabel = shareNetLabel(previewNet);
  const autoName =
    form.mode === "com"
      ? shareTitle({ type: "serialShare", device: { port: com.device ?? "COM", baud: 0 }, net: previewNet }, ports)
      : shareTitle(
          { type: "virtualShare", virtualPort: win ? virt.winPort || "COM" : virtualPath, net: previewNet },
          ports,
        );

  const start = async () => {
    setSubmitted(true);
    if (connecting) return;
    if (hasErrors) {
      if (errs.localName) setShare({ showAdvanced: true });
      return;
    }
    const transport = form.mode === "com" ? buildComShareTransport(com) : buildVirtualShareTransport(virtForm, os);
    const config: SessionConfig = { name: form.name.trim() || shareTitle(transport, ports), transport, framing };
    set({ connecting: true, error: null });
    try {
      const id = await connect(config);
      set({ connecting: false });
      setSubmitted(false);
      if (form.autoStart && id != null) {
        // Save the config the backend resolved (e.g. the actual virtual port path).
        const live = useApp.getState().sessions[id]?.info.config ?? config;
        try {
          await addStartup({ ...live, name: live.name || config.name }, id);
          toast(t("startup.on", { name: config.name ?? "" }), "success");
        } catch (e) {
          toast(t("startup.error", { error: describeError(e, t) }), "error");
        }
        setShare({ autoStart: false, name: "" });
      } else setShare({ name: "" });
    } catch (e) {
      set({ connecting: false, error: describeError(e, t) });
    }
  };

  const refresh = async () => {
    setRefreshing(true);
    await refreshPorts();
    setTimeout(() => setRefreshing(false), 300);
  };

  const pickMode = (m: ShareKind) => {
    setShare({ mode: m });
    setSubmitted(false);
  };

  const rfcOn = form.mode === "com" ? com.rfc2217 : virt.rfc2217;

  return (
    <form
      className="start-form"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void start();
      }}
    >
      <div className="mon-modes" role="radiogroup" aria-label={t("share.modeLabel")}>
        <ModeCard<ShareKind>
          mode="com"
          other="virtual"
          first
          on={form.mode === "com"}
          icon={<IconWorldUpload size={20} stroke={1.6} />}
          title={t("share.mode.com")}
          desc={t("share.mode.comDesc")}
          onPick={pickMode}
        >
          <MiniDiagram left="COM" right="TCP" />
        </ModeCard>
        <ModeCard<ShareKind>
          mode="virtual"
          other="com"
          first={false}
          on={form.mode === "virtual"}
          icon={<IconWorldDownload size={20} stroke={1.6} />}
          title={t("share.mode.virtual")}
          desc={t("share.mode.virtualDesc")}
          onPick={pickMode}
        >
          <MiniDiagram left={t("share.diagram.program")} right="TCP" />
        </ModeCard>
      </div>

      {form.mode === "com" ? (
        <div className="mon-diagram" role="img" aria-label={t("share.diagram.comAria", { port: com.device ?? "COM", net: netLabel })}>
          <Node
            title={t("share.diagram.device")}
            sub={com.localName.trim() && com.localName.trim() !== DEFAULT_SHARE_LOCAL ? com.localName.trim() : undefined}
            side={0}
          />
          <Link label={com.device ?? t("share.diagram.realPort")} />
          <Node title="PortLab" accent />
          <Link label={netLabel} />
          <Node
            title={com.net.role === "server" ? t("share.diagram.clients") : t("share.diagram.server")}
            sub={rfcOn ? "RFC 2217" : "TCP"}
            side={1}
          />
        </div>
      ) : (
        <div className="mon-diagram" role="img" aria-label={t("share.diagram.virtualAria", { net: netLabel })}>
          <Node
            title={t("share.diagram.program")}
            sub={virt.localName.trim() && virt.localName.trim() !== DEFAULT_VSHARE_LOCAL ? virt.localName.trim() : undefined}
            side={0}
          />
          <Link label={win ? virt.winPort || t("share.diagram.virtualPort") : t("share.diagram.virtualPort")} />
          <Node title="PortLab" accent />
          <Link label={netLabel} />
          <Node
            title={virt.net.role === "client" ? t("share.diagram.remote") : t("share.diagram.clients")}
            sub={rfcOn ? "RFC 2217" : "TCP"}
            side={1}
          />
        </div>
      )}

      {form.mode === "com" ? (
        <>
          <div className="start-section-head">
            <span>{t("share.com.device")}</span>
            <IconButton label={t("start.refresh")} size="sm" onClick={refresh} disabled={refreshing}>
              {refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />}
            </IconButton>
          </div>
          {sorted.length === 0 ? (
            <div className="start-empty">
              <IconPlugConnectedX size={28} stroke={1.5} className="start-empty-icon" aria-hidden />
              <div className="start-empty-title">{t("start.empty.title")}</div>
              <div className="start-empty-hint">{t("start.empty.hint")}</div>
              <div className="start-empty-actions">
                <Button
                  size="sm"
                  icon={refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />}
                  onClick={refresh}
                  disabled={refreshing}
                >
                  {t("start.refresh")}
                </Button>
              </div>
            </div>
          ) : (
            <DeviceCards
              compact
              ports={sorted}
              selected={com.device}
              label={t("share.com.device")}
              newPorts={newPorts}
              inUse={inUse}
              invalid={!!shown("device")}
              describedBy="share-device-err"
              onSelect={(p) => setComShare({ device: p.name })}
              onActivate={() => void start()}
            />
          )}
          <FieldError id="share-device-err" msg={shown("device")} />
          <BaudRow
            id="share-baud"
            value={com.baud}
            onChange={(v) => setComShare({ baud: v })}
            error={shown("baud")}
            hint={com.rfc2217 ? t("share.com.baudHintRfc") : null}
          />

          <div className="start-section-head">
            <span>{t("share.net.title")}</span>
          </div>
          <NetFields
            idPrefix="share-net"
            kind="com"
            net={com.net}
            onChange={(p) => setComShare({ net: { ...com.net, ...p } })}
            shown={shown}
          />
          <RfcSwitch
            label={t("share.rfc.com")}
            hint={t("share.rfc.comHint")}
            checked={com.rfc2217}
            onChange={(v) => setComShare({ rfc2217: v })}
          />
        </>
      ) : (
        <>
          <div className="start-section-head">
            <span>{t("share.net.title")}</span>
          </div>
          <NetFields
            idPrefix="vshare-net"
            kind="virtual"
            net={virt.net}
            onChange={(p) => setVirtShare({ net: { ...virt.net, ...p } })}
            shown={shown}
          />

          <div className="mon-field">
            <label className="start-label" htmlFor="share-virtual">
              {t("share.virtual.label")}
            </label>
            {win ? (
              virtualPorts.length ? (
                <VirtualPortPicker
                  label={t("share.virtual.label")}
                  ports={virtualPorts}
                  value={virt.winPort}
                  onChange={(v) => setVirtShare({ winPort: v })}
                  invalid={!!shown("virtualPort")}
                />
              ) : (
                <input
                  id="share-virtual"
                  className={`pl-input pl-mono${shown("virtualPort") ? " is-invalid" : ""}`}
                  value={virt.winPort}
                  placeholder="CNCB0"
                  spellCheck={false}
                  aria-describedby="share-virtual-hint share-virtual-err"
                  onChange={(e) => setVirtShare({ winPort: e.target.value.trim() })}
                />
              )
            ) : (
              <input
                id="share-virtual"
                className={`pl-input pl-mono${shown("virtualPort") ? " is-invalid" : ""}`}
                value={virtualPath}
                placeholder={formVirtualPath(virt.net)}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                aria-describedby="share-virtual-hint share-virtual-err"
                onChange={(e) =>
                  setShare({ virtualTouched: e.target.value.trim() !== "", virt: { ...virt, virtualPath: e.target.value } })
                }
              />
            )}
            <span id="share-virtual-hint" className="mon-hint">
              {win ? (virtualPorts.length ? t("mon.win.virtualHint") : t("mon.win.noCom0com")) : t("share.virtual.hint")}
            </span>
            <FieldError id="share-virtual-err" msg={shown("virtualPort")} />
          </div>
          {win && <Com0comHelp open={helpOpen || virtualPorts.length === 0} onToggle={() => setHelpOpen((v) => !v)} />}

          <BaudRow
            id="share-baud"
            value={virt.baud}
            onChange={(v) => setVirtShare({ baud: v })}
            error={shown("baud")}
            hint={virt.rfc2217 ? t("share.virtual.baudHintRfc") : t("share.virtual.baudHint")}
          />
          <RfcSwitch
            label={t("share.rfc.virtual")}
            hint={t("share.rfc.virtualHint")}
            checked={virt.rfc2217}
            onChange={(v) => setVirtShare({ rfc2217: v })}
          />
        </>
      )}

      <div className="start-adv">
        <button
          type="button"
          className="start-adv-toggle"
          aria-expanded={form.showAdvanced}
          onClick={() => setShare({ showAdvanced: !form.showAdvanced })}
        >
          {form.showAdvanced ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
          <span>{t("start.advanced")}</span>
          {!form.showAdvanced && (
            <span className="start-adv-summary">
              {serialShort(lines.dataBits, lines.parity, lines.stopBits)} · {lines.localName.trim() || "—"}
            </span>
          )}
        </button>
        {form.showAdvanced && (
          <LineOptionsGrid
            idPrefix="share"
            value={{ dataBits: lines.dataBits, parity: lines.parity, stopBits: lines.stopBits, flow: lines.flow }}
            onChange={(p) => setLines(p)}
          >
            <NameField
              id="share-local"
              label={form.mode === "com" ? t("share.localName.com") : t("share.localName.virtual")}
              value={lines.localName}
              error={shown("localName")}
              onChange={(v) => setLines({ localName: v })}
            />
            <FramingEditor value={framing} onChange={(f) => setShare({ framing: f })} />
          </LineOptionsGrid>
        )}
      </div>

      <div className="share-common">
        <div className="share-name">
          <label className="start-label" htmlFor="share-name">
            {t("share.name")}
          </label>
          <input
            id="share-name"
            className="pl-input"
            value={form.name}
            placeholder={autoName}
            maxLength={80}
            onChange={(e) => setShare({ name: e.target.value })}
          />
        </div>
        <label className="mon-switch">
          <Switch label={t("share.autoStart")} checked={form.autoStart} onChange={(v) => setShare({ autoStart: v })} />
          <span className="mon-switch-text">
            <span>{t("share.autoStart")}</span>
            <span className="mon-hint">{t("share.autoStartHint")}</span>
          </span>
        </label>
      </div>

      <Button
        type="submit"
        variant="primary"
        size="lg"
        block
        disabled={connecting || (submitted && hasErrors)}
        icon={connecting ? <Spinner size={14} /> : <IconShare size={16} />}
      >
        {connecting ? t("start.connecting") : t("share.start")}
      </Button>
      <p className="mon-footnote">
        {t("share.footnote")}{" "}
        <button type="button" className="mon-link-btn" onClick={() => void openExternal(SHARING_DOCS_URL)}>
          {t("share.learnMore")} <IconExternalLink size={12} aria-hidden />
        </button>
      </p>
      {error && (
        <Banner kind="danger" onClose={() => set({ error: null })} closeLabel={t("common.close")}>
          {error}
        </Banner>
      )}
    </form>
  );
}
