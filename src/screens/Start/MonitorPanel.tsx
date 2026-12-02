// Start screen → Monitor tab: put PortLab in the middle of a serial link (virtual-port proxy)
// or listen to both lines with two adapters (hardware tap).
import { portDisplayName } from "../../lib/portName";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  IconArrowsLeftRight,
  IconChevronDown,
  IconChevronRight,
  IconCopy,
  IconEar,
  IconExternalLink,
  IconEye,
  IconPlugConnectedX,
  IconRefresh,
} from "@tabler/icons-react";
import type { PortInfo, SessionConfig } from "../../api";
import { useApp } from "../../store/app";
import { connect } from "../../store/sessions";
import { refreshPorts } from "../../store/eventLoop";
import { toast } from "../../store/toast";
import { useAppOs } from "../../store/appInfo";
import { useT } from "../../i18n";
import { describeError } from "../../lib/errors";
import { serialShort } from "../../lib/format";
import {
  buildProxyTransport,
  buildTapTransport,
  defaultVirtualPath,
  isCom0comPort,
  monitorTitle,
  validateProxy,
  validateTap,
  type MonitorErrors,
  type MonitorField,
  type MonitorKind,
} from "../../lib/monitor";
import {
  Banner,
  Button,
  IconButton,
  Spinner,
  Switch,
} from "../../components/common/controls";
import { FramingEditor } from "../../components/common/FramingEditor";
import { copyText, openExternal } from "../../components/mcp/util";
import { BaudInput, DeviceCards, LineOptionsGrid } from "./SerialFields";
import { portsInUse } from "./SerialPanel";
import { MONITOR_FRAMING, useStart } from "./startStore";

export const MONITOR_DOCS_URL =
  "https://github.com/trungdoanhong/PortLab/blob/main/docs/monitor.md";
export const COM0COM_URL = "https://sourceforge.net/projects/com0com/";

/** "Pick a device" style errors are only shown after the first submit. */
const PICK_ERRORS = new Set([
  "mon.err.pickDevice",
  "mon.err.pickAdapter",
  "mon.err.pickVirtual",
]);

export function FieldError({
  id,
  msg,
}: {
  id: string;
  msg: string | null | undefined;
}) {
  const t = useT();
  if (!msg) return null;
  return (
    <div id={id} className="mon-error" role="alert">
      {t(msg)}
    </div>
  );
}

// ── diagrams ──

export function Node({
  title,
  sub,
  side,
  accent,
}: {
  title: string;
  sub?: string;
  side?: 0 | 1;
  accent?: boolean;
}) {
  return (
    <span
      className={`mon-node${side != null ? ` side-${side}` : ""}${accent ? " is-portlab" : ""}`}
    >
      <span className="mon-node-title">{title}</span>
      {sub && <span className="mon-node-sub pl-mono">{sub}</span>}
    </span>
  );
}

export function Link({ label, arrow = "⇄" }: { label?: string; arrow?: string }) {
  return (
    <span className="mon-link">
      <span className="mon-link-arrow" aria-hidden>
        <span>{arrow}</span>
      </span>
      {label && <span className="mon-link-label pl-mono">{label}</span>}
    </span>
  );
}

function ProxyDiagram({
  app,
  device,
  virtualLabel,
  deviceLabel,
}: {
  app: string;
  device: string;
  virtualLabel: string;
  deviceLabel: string;
}) {
  const t = useT();
  return (
    <div
      className="mon-diagram"
      role="img"
      aria-label={t("mon.diagram.proxyAria", { app, device })}
    >
      <Node title={t("mon.diagram.program")} sub={app} side={0} />
      <Link label={virtualLabel} />
      <Node title="PortLab" accent />
      <Link label={deviceLabel} />
      <Node title={t("mon.diagram.device")} sub={device} side={1} />
    </div>
  );
}

function TapDiagram({ a, b }: { a: string; b: string }) {
  const t = useT();
  return (
    <div
      className="mon-diagram mon-diagram-tap"
      role="img"
      aria-label={t("mon.diagram.tapAria", { a, b })}
    >
      <Node title={a} side={0} />
      <span className="mon-tap-wires">
        <span className="mon-tap-wire side-0">
          <span className="mon-tap-line" aria-hidden>
            <span>▶</span>
          </span>
          <span className="mon-tap-label">
            {t("mon.diagram.tapWire", { from: a, to: b, adapter: "A" })}
          </span>
        </span>
        <span className="mon-tap-wire side-1">
          <span className="mon-tap-line is-back" aria-hidden>
            <span>◀</span>
          </span>
          <span className="mon-tap-label">
            {t("mon.diagram.tapWire", { from: b, to: a, adapter: "B" })}
          </span>
        </span>
      </span>
      <Node title={b} side={1} />
      <span className="mon-tap-arrow" aria-hidden>
        →
      </span>
      <Node title="PortLab" sub={t("mon.diagram.readOnly")} accent />
    </div>
  );
}

/** One of two mode cards in a radiogroup (arrow keys move to the other one). */
export function ModeCard<M extends string>({
  mode,
  other,
  first,
  on,
  icon,
  title,
  desc,
  onPick,
  children,
}: {
  mode: M;
  /** The other card's mode (arrow keys). */
  other: M;
  /** This is the first of the two cards. */
  first: boolean;
  on: boolean;
  icon: ReactNode;
  title: string;
  desc: string;
  onPick(m: M): void;
  children?: ReactNode;
}) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={on}
      tabIndex={on ? 0 : -1}
      className={`mon-mode${on ? " is-selected" : ""}`}
      onClick={() => onPick(mode)}
      onKeyDown={(e) => {
        if (
          !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)
        )
          return;
        e.preventDefault();
        onPick(other);
        const sib = (
          first
            ? e.currentTarget.nextElementSibling
            : e.currentTarget.previousElementSibling
        ) as HTMLElement | null;
        sib?.focus();
      }}
    >
      <span className="mon-mode-icon" aria-hidden>
        {icon}
      </span>
      <span className="mon-mode-text">
        <span className="mon-mode-title">{title}</span>
        <span className="mon-mode-desc">{desc}</span>
        {children}
      </span>
    </button>
  );
}

function CodeLine({ code }: { code: string }) {
  const t = useT();
  return (
    <span className="mon-code">
      <code className="pl-mono">{code}</code>
      <IconButton
        size="sm"
        label={t("mon.copy")}
        onClick={async () => {
          if (await copyText(code)) toast(t("mon.copied"), "success");
        }}
      >
        <IconCopy size={13} />
      </IconButton>
    </span>
  );
}

export function Com0comHelp({ open, onToggle }: { open: boolean; onToggle(): void }) {
  const t = useT();
  return (
    <div className="mon-help">
      <button
        type="button"
        className="start-adv-toggle"
        aria-expanded={open}
        onClick={onToggle}
      >
        {open ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
        <span>{t("mon.win.helpTitle")}</span>
      </button>
      {open && (
        <ol className="mon-steps">
          <li>
            {t("mon.win.step1")}{" "}
            <button
              type="button"
              className="mon-link-btn"
              onClick={() => void openExternal(COM0COM_URL)}
            >
              sourceforge.net/projects/com0com{" "}
              <IconExternalLink size={12} aria-hidden />
            </button>
          </li>
          <li>
            {t("mon.win.step2")}
            <CodeLine code="install - -" />
            <span className="mon-step-note">{t("mon.win.step2note")}</span>
          </li>
          <li>{t("mon.win.step3")}</li>
          <li>
            {t("mon.win.step4")}
            <CodeLine code="change CNCA0 PortName=COM3" />
          </li>
          <li>{t("mon.win.step5")}</li>
          <li className="mon-step-revert">
            {t("mon.win.revert")}
            <CodeLine code="change CNCA0 PortName=CNCA0" />
          </li>
        </ol>
      )}
    </div>
  );
}

// ── panel ──

export function MonitorPanel() {
  const t = useT();
  const os = useAppOs();
  const ports = useApp((s) => s.ports);
  const newPorts = useApp((s) => s.newPorts);
  const sessions = useApp((s) => s.sessions);
  const mon = useStart((s) => s.mon);
  const connecting = useStart((s) => s.connecting);
  const error = useStart((s) => s.error);
  const { set, setMon, setProxy, setTap } = useStart.getState();
  const [submitted, setSubmitted] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);

  const win = os === "windows";
  const inUse = useMemo(() => portsInUse(sessions), [sessions]);
  const virtualPorts = useMemo(() => ports.filter(isCom0comPort), [ports]);
  const realPorts = useMemo(
    () => (win ? ports.filter((p) => !isCom0comPort(p)) : ports),
    [ports, win],
  );
  const sorted = useMemo(
    () =>
      [...realPorts].sort(
        (a, b) =>
          Number(newPorts.includes(b.name)) - Number(newPorts.includes(a.name)),
      ),
    [realPorts, newPorts],
  );
  const known = (name: string | null) =>
    name && ports.some((p) => p.name === name) ? name : null;

  const proxy = { ...mon.proxy, device: known(mon.proxy.device) };
  const tap = { ...mon.tap, a: known(mon.tap.a), b: known(mon.tap.b) };
  const virtualPath = mon.virtualTouched
    ? proxy.virtualPath
    : proxy.device
      ? defaultVirtualPath(proxy.device)
      : "";

  // Pre-select a free device (proxy) and a com0com partner port (Windows).
  useEffect(() => {
    const cur = useStart.getState().mon;
    if (!known(cur.proxy.device)) {
      const free = sorted.find((p) => !inUse.has(p.name));
      if (free) setProxy({ device: free.name });
    }
    if (win && !cur.proxy.winPort && virtualPorts.length) {
      const pick =
        virtualPorts.find((p) => /^CNCB/i.test(p.name)) ??
        virtualPorts[virtualPorts.length - 1];
      setProxy({ winPort: pick.name });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sorted, inUse, win, virtualPorts]);

  const errs: MonitorErrors =
    mon.mode === "proxy" ? validateProxy(proxy, os) : validateTap(tap);
  // A port open in another tab can't be opened again.
  if (
    mon.mode === "proxy" &&
    !errs.device &&
    proxy.device &&
    inUse.has(proxy.device)
  )
    errs.device = "mon.err.inUse";
  if (mon.mode === "tap") {
    if (!errs.a && tap.a && inUse.has(tap.a)) errs.a = "mon.err.inUse";
    if (!errs.b && tap.b && inUse.has(tap.b)) errs.b = "mon.err.inUse";
  }
  const shown = (k: MonitorField) => {
    const e = errs[k];
    return e && (submitted || !PICK_ERRORS.has(e)) ? e : null;
  };
  const hasErrors = Object.keys(errs).length > 0;
  const framing = mon.framing ?? MONITOR_FRAMING;

  const start = async () => {
    setSubmitted(true);
    if (connecting) return;
    if (hasErrors) {
      if (errs.appName || errs.deviceName || errs.aName || errs.bName)
        setMon({ showAdvanced: true });
      return;
    }
    const transport =
      mon.mode === "proxy"
        ? buildProxyTransport(
            {
              ...proxy,
              virtualPath: mon.virtualTouched ? proxy.virtualPath : "",
            },
            os,
          )
        : buildTapTransport(tap);
    const config: SessionConfig = {
      name: monitorTitle(transport, ports),
      transport,
      framing,
    };
    set({ connecting: true, error: null });
    try {
      await connect(config);
      set({ connecting: false });
      setSubmitted(false);
    } catch (e) {
      set({ connecting: false, error: describeError(e, t) });
    }
  };

  const refresh = async () => {
    setRefreshing(true);
    await refreshPorts();
    setTimeout(() => setRefreshing(false), 300);
  };

  const lines = mon.mode === "proxy" ? proxy : tap;
  const setLines = mon.mode === "proxy" ? setProxy : setTap;
  const sides: [string, string] =
    mon.mode === "proxy"
      ? [proxy.appName || "App", proxy.deviceName || "Device"]
      : [tap.aName || "A", tap.bName || "B"];

  const refreshBtn = (
    <IconButton
      label={t("start.refresh")}
      size="sm"
      onClick={refresh}
      disabled={refreshing}
    >
      {refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />}
    </IconButton>
  );

  const noDevices = (
    <div className="start-empty">
      <IconPlugConnectedX
        size={28}
        stroke={1.5}
        className="start-empty-icon"
        aria-hidden
      />
      <div className="start-empty-title">{t("start.empty.title")}</div>
      <div className="start-empty-hint">
        {mon.mode === "tap" ? t("mon.tap.emptyHint") : t("start.empty.hint")}
      </div>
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
  );

  return (
    <form
      className="start-form"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void start();
      }}
    >
      <div
        className="mon-modes"
        role="radiogroup"
        aria-label={t("mon.modeLabel")}
      >
        <ModeCard<MonitorKind>
          mode="proxy"
          other="tap"
          first
          on={mon.mode === "proxy"}
          icon={<IconArrowsLeftRight size={20} stroke={1.6} />}
          title={t("mon.mode.proxy")}
          desc={t("mon.mode.proxyDesc")}
          onPick={(m) => {
            setMon({ mode: m });
            setSubmitted(false);
          }}
        />
        <ModeCard<MonitorKind>
          mode="tap"
          other="proxy"
          first={false}
          on={mon.mode === "tap"}
          icon={<IconEar size={20} stroke={1.6} />}
          title={t("mon.mode.tap")}
          desc={t("mon.mode.tapDesc")}
          onPick={(m) => {
            setMon({ mode: m });
            setSubmitted(false);
          }}
        />
      </div>

      {mon.mode === "proxy" ? (
        <ProxyDiagram
          app={sides[0]}
          device={sides[1]}
          virtualLabel={
            win
              ? proxy.winPort || t("mon.diagram.virtual")
              : t("mon.diagram.virtual")
          }
          deviceLabel={proxy.device ?? t("mon.diagram.realPort")}
        />
      ) : (
        <TapDiagram a={sides[0]} b={sides[1]} />
      )}

      {mon.mode === "proxy" ? (
        <>
          <div className="start-section-head">
            <span>{t("mon.proxy.device")}</span>
            {refreshBtn}
          </div>
          {sorted.length === 0 ? (
            noDevices
          ) : (
            <DeviceCards
              ports={sorted}
              selected={proxy.device}
              label={t("mon.proxy.device")}
              newPorts={newPorts}
              inUse={inUse}
              invalid={!!shown("device")}
              describedBy="mon-device-err"
              onSelect={(p) => setProxy({ device: p.name })}
              onActivate={() => void start()}
            />
          )}
          <FieldError id="mon-device-err" msg={shown("device")} />

          <div className="mon-field">
            <label className="start-label" htmlFor="mon-virtual">
              {t("mon.proxy.virtual")}
            </label>
            {win ? (
              virtualPorts.length ? (
                <VirtualPortPicker
                  ports={virtualPorts}
                  value={proxy.winPort}
                  onChange={(v) => setProxy({ winPort: v })}
                  invalid={!!shown("virtualPort")}
                />
              ) : (
                <input
                  id="mon-virtual"
                  className={`pl-input pl-mono${shown("virtualPort") ? " is-invalid" : ""}`}
                  value={proxy.winPort}
                  placeholder="CNCB0"
                  spellCheck={false}
                  aria-describedby="mon-virtual-hint mon-virtual-err"
                  onChange={(e) => setProxy({ winPort: e.target.value.trim() })}
                />
              )
            ) : (
              <input
                id="mon-virtual"
                className={`pl-input pl-mono${shown("virtualPort") ? " is-invalid" : ""}`}
                value={virtualPath}
                placeholder={defaultVirtualPath(proxy.device ?? "port")}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                aria-describedby="mon-virtual-hint mon-virtual-err"
                onChange={(e) =>
                  setMon({
                    virtualTouched: true,
                    proxy: { ...mon.proxy, virtualPath: e.target.value },
                  })
                }
              />
            )}
            <span id="mon-virtual-hint" className="mon-hint">
              {win
                ? virtualPorts.length
                  ? t("mon.win.virtualHint")
                  : t("mon.win.noCom0com")
                : t("mon.proxy.virtualHint")}
            </span>
            <FieldError id="mon-virtual-err" msg={shown("virtualPort")} />
          </div>
          {win && (
            <Com0comHelp
              open={helpOpen || virtualPorts.length === 0}
              onToggle={() => setHelpOpen((v) => !v)}
            />
          )}

          <BaudRow
            value={proxy.baud}
            onChange={(v) => setProxy({ baud: v })}
            error={shown("baud")}
            hint={proxy.mirror && !win ? t("mon.proxy.baudMirrorHint") : null}
          />

          <label className="mon-switch">
            <Switch
              label={t("mon.proxy.mirror")}
              checked={proxy.mirror}
              onChange={(v) => setProxy({ mirror: v })}
            />
            <span className="mon-switch-text">
              <span>{t("mon.proxy.mirror")}</span>
              <span className="mon-hint">
                {win ? t("mon.proxy.mirrorHintWin") : t("mon.proxy.mirrorHint")}
              </span>
            </span>
          </label>
        </>
      ) : (
        <>
          <div className="start-section-head">
            <span>{t("mon.tap.adapters")}</span>
            {refreshBtn}
          </div>
          {sorted.length === 0 ? (
            noDevices
          ) : (
            <div className="mon-tap-pickers">
              {(["a", "b"] as const).map((k) => {
                const other = k === "a" ? tap.b : tap.a;
                const otherLabel = k === "a" ? "B" : "A";
                const name = k === "a" ? sides[0] : sides[1];
                return (
                  <div key={k} className="mon-tap-picker">
                    <div className="mon-tap-picker-head">
                      <span
                        className={`mon-side-dot side-${k === "a" ? 0 : 1}`}
                        aria-hidden
                      />
                      <span className="mon-tap-picker-title">
                        {t("mon.tap.adapter", { x: k.toUpperCase() })}
                      </span>
                      <span className="mon-hint">
                        {t("mon.tap.adapterHint", { side: name })}
                      </span>
                    </div>
                    <DeviceCards
                      compact
                      ports={sorted}
                      selected={tap[k]}
                      label={t("mon.tap.adapter", { x: k.toUpperCase() })}
                      inUse={inUse}
                      invalid={!!shown(k)}
                      describedBy={`mon-${k}-err`}
                      badges={(p) =>
                        p.name === other ? (
                          <span className="badge">
                            {t("mon.tap.adapter", { x: otherLabel })}
                          </span>
                        ) : null
                      }
                      onSelect={(p) => setTap({ [k]: p.name })}
                    />
                    <FieldError id={`mon-${k}-err`} msg={shown(k)} />
                  </div>
                );
              })}
            </div>
          )}
          <BaudRow
            value={tap.baud}
            onChange={(v) => setTap({ baud: v })}
            error={shown("baud")}
            hint={t("mon.tap.baudHint")}
          />
        </>
      )}

      <div className="start-adv">
        <button
          type="button"
          className="start-adv-toggle"
          aria-expanded={mon.showAdvanced}
          onClick={() => setMon({ showAdvanced: !mon.showAdvanced })}
        >
          {mon.showAdvanced ? (
            <IconChevronDown size={14} />
          ) : (
            <IconChevronRight size={14} />
          )}
          <span>{t("start.advanced")}</span>
          {!mon.showAdvanced && (
            <span className="start-adv-summary">
              {serialShort(lines.dataBits, lines.parity, lines.stopBits)} ·{" "}
              {sides[0]} ⇄ {sides[1]}
            </span>
          )}
        </button>
        {mon.showAdvanced && (
          <LineOptionsGrid
            idPrefix="mon"
            value={{
              dataBits: lines.dataBits,
              parity: lines.parity,
              stopBits: lines.stopBits,
              flow: lines.flow,
            }}
            onChange={(p) => setLines(p)}
          >
            <NameField
              id="mon-name1"
              label={mon.mode === "proxy" ? t("mon.name.app") : t("mon.name.a")}
              value={mon.mode === "proxy" ? proxy.appName : tap.aName}
              error={shown(mon.mode === "proxy" ? "appName" : "aName")}
              onChange={(v) =>
                mon.mode === "proxy"
                  ? setProxy({ appName: v })
                  : setTap({ aName: v })
              }
            />
            <NameField
              id="mon-name2"
              label={
                mon.mode === "proxy" ? t("mon.name.device") : t("mon.name.b")
              }
              value={mon.mode === "proxy" ? proxy.deviceName : tap.bName}
              error={shown(mon.mode === "proxy" ? "deviceName" : "bName")}
              onChange={(v) =>
                mon.mode === "proxy"
                  ? setProxy({ deviceName: v })
                  : setTap({ bName: v })
              }
            />
            <FramingEditor
              value={framing}
              onChange={(f) => setMon({ framing: f })}
            />
          </LineOptionsGrid>
        )}
      </div>

      <Button
        type="submit"
        variant="primary"
        size="lg"
        block
        disabled={connecting || (submitted && hasErrors)}
        icon={connecting ? <Spinner size={14} /> : <IconEye size={16} />}
      >
        {connecting ? t("start.connecting") : t("mon.start")}
      </Button>
      {mon.mode === "proxy" && !win && (
        <p className="mon-footnote">{t("mon.proxy.footnote")}</p>
      )}
      {mon.mode === "tap" && (
        <p className="mon-footnote">{t("mon.tap.footnote")}</p>
      )}
      <p className="mon-footnote">
        <button
          type="button"
          className="mon-link-btn"
          onClick={() => void openExternal(MONITOR_DOCS_URL)}
        >
          {t("mon.learnMore")} <IconExternalLink size={12} aria-hidden />
        </button>
      </p>
      {error && (
        <Banner
          kind="danger"
          onClose={() => set({ error: null })}
          closeLabel={t("common.close")}
        >
          {error}
        </Banner>
      )}
    </form>
  );
}

export function BaudRow({
  value,
  onChange,
  error,
  hint,
  id = "mon-baud",
}: {
  id?: string;
  value: string;
  onChange(v: string): void;
  error: string | null;
  hint: string | null;
}) {
  const t = useT();
  return (
    <div className="start-baud">
      <label className="start-label" htmlFor={id}>
        {t("start.baud")}
      </label>
      <BaudInput
        id={id}
        value={value}
        invalid={!!error}
        describedBy={`${id}-status`}
        onChange={onChange}
      />
      <span
        id={`${id}-status`}
        className="start-baud-status"
        aria-live="polite"
      >
        {error ? <span className="is-error">{t(error)}</span> : hint}
      </span>
    </div>
  );
}

export function NameField({
  id,
  label,
  value,
  error,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  error: string | null;
  onChange(v: string): void;
}) {
  const t = useT();
  return (
    <>
      <label className="pl-form-label" htmlFor={id}>
        {label}
      </label>
      <span className="mon-name-field">
        <input
          id={id}
          className={`pl-input${error ? " is-invalid" : ""}`}
          value={value}
          maxLength={24}
          aria-invalid={!!error}
          aria-describedby={error ? `${id}-err` : undefined}
          onChange={(e) => onChange(e.target.value)}
        />
        {error && (
          <span id={`${id}-err`} className="mon-error">
            {t(error)}
          </span>
        )}
      </span>
    </>
  );
}

export function VirtualPortPicker({
  ports,
  value,
  onChange,
  invalid,
  label,
}: {
  label?: string;
  ports: PortInfo[];
  value: string;
  onChange(v: string): void;
  invalid: boolean;
}) {
  const t = useT();
  return (
    <div
      className="mon-vports"
      role="radiogroup"
      aria-label={label ?? t("mon.proxy.virtual")}
      aria-invalid={invalid || undefined}
    >
      {ports.map((p) => (
        <button
          key={p.name}
          type="button"
          role="radio"
          aria-checked={p.name === value}
          className={`mon-vport${p.name === value ? " is-selected" : ""}`}
          title={portDisplayName(p)}
          onClick={() => onChange(p.name)}
        >
          <span className="pl-mono">{p.name}</span>
          {p.chip && <span className="chip">{p.chip}</span>}
        </button>
      ))}
    </div>
  );
}
