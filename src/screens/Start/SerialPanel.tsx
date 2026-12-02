import { useEffect, useMemo, useRef, useState } from "react";
import {
  IconBluetooth,
  IconCheck,
  IconChevronDown,
  IconChevronRight,
  IconCpu,
  IconPlugConnectedX,
  IconRefresh,
  IconUsb,
  IconWand,
  IconWorld,
} from "@tabler/icons-react";
import { api, type PortInfo, type SerialConfig, type SessionConfig } from "../../api";
import { useApp } from "../../store/app";
import { connect, deviceKeyFor, saveDeviceProfile } from "../../store/sessions";
import { refreshPorts } from "../../store/eventLoop";
import { DEFAULT_SETTINGS } from "../../store/settings";
import { useT } from "../../i18n";
import { describeError, errorMessage } from "../../lib/errors";
import { serialShort } from "../../lib/format";
import { validateBaud } from "../../lib/validate";
import { Banner, Button, IconButton, Select, Spinner } from "../../components/common/controls";
import { Menu } from "../../components/common/Popover";
import { FramingEditor } from "../../components/common/FramingEditor";
import { COMMON_BAUDS, useStart, type Tri } from "./startStore";

/** Below this the detected rate is only suggested, not applied. */
export const MIN_CONFIDENCE = 0.5;

let selectToken = 0;
let detectToken = 0;
/** just-plugged ports that were auto-selected once already */
const autoPickedNew = new Set<string>();

function triValue(v: Tri): boolean | null {
  return v === "default" ? null : v === "on";
}
function toTri(v: boolean | null | undefined): Tri {
  return v == null ? "default" : v ? "on" : "off";
}

async function profileFor(port: PortInfo) {
  const cache = useStart.getState().profiles;
  if (port.name in cache) return cache[port.name];
  const prof = await api.getProfile(deviceKeyFor(port)).catch(() => null);
  useStart.setState((s) => ({ profiles: { ...s.profiles, [port.name]: prof } }));
  return prof;
}

function portInUse(name: string): number | null {
  const { sessions } = useApp.getState();
  for (const s of Object.values(sessions)) {
    const tr = s.info.config.transport;
    if (tr.type === "serial" && tr.port === name && s.info.state !== "closed" && s.info.state !== "error") return s.info.id;
  }
  return null;
}

export async function runDetect(port: string) {
  const token = ++detectToken;
  useStart.getState().set({ detect: { status: "running", port } });
  try {
    const result = await api.detectBaud({ port });
    if (token !== detectToken || useStart.getState().selected !== port) return;
    const st = useStart.getState();
    const patch: Parameters<typeof st.set>[0] = { detect: { status: "done", port, result } };
    if (result.baud && result.confidence >= MIN_CONFIDENCE && st.baudSource !== "manual") {
      patch.baud = String(result.baud);
      patch.baudSource = "detected";
    }
    st.set(patch);
  } catch (e) {
    if (token !== detectToken) return;
    useStart.getState().set({ detect: { status: "error", port, error: errorMessage(e) } });
  }
}

async function selectPort(port: PortInfo, byUser: boolean) {
  const token = ++selectToken;
  detectToken++;
  const st = useStart.getState();
  st.set({
    selected: port.name,
    userPicked: byUser || st.userPicked,
    manual: false,
    error: null,
    detect: { status: "idle" },
  });
  const prof = await profileFor(port);
  if (token !== selectToken) return;
  if (useStart.getState().notice) return; // settings prefilled from a template: keep them
  if (prof) {
    st.set({
      baud: String(prof.serial.baud),
      baudSource: "profile",
      dataBits: prof.serial.dataBits ?? 8,
      parity: prof.serial.parity ?? "none",
      stopBits: prof.serial.stopBits ?? 1,
      flow: prof.serial.flow ?? "none",
      dtr: toTri(prof.serial.dtr),
      rts: toTri(prof.serial.rts),
      framing: prof.framing,
    });
  } else {
    st.set({
      baud: "115200",
      baudSource: "default",
      dataBits: 8,
      parity: "none",
      stopBits: 1,
      flow: "none",
      dtr: "default",
      rts: "default",
      framing: null,
    });
    if (portInUse(port.name) == null) void runDetect(port.name);
  }
}

function PortIcon({ kind }: { kind: PortInfo["kind"] }) {
  if (kind === "bluetooth") return <IconBluetooth size={20} stroke={1.6} />;
  if (kind === "pci") return <IconCpu size={20} stroke={1.6} />;
  return <IconUsb size={20} stroke={1.6} />;
}

function manualPortInfo(path: string): PortInfo {
  return { name: path, kind: "virtual", friendlyName: path, chip: null };
}

export function SerialPanel() {
  const t = useT();
  const ports = useApp((s) => s.ports);
  const newPorts = useApp((s) => s.newPorts);
  const sessions = useApp((s) => s.sessions);
  const settings = useApp((s) => s.settings);
  const st = useStart();
  const baudMenuAnchor = useRef<HTMLButtonElement>(null);
  const manualRef = useRef<HTMLInputElement>(null);
  const [baudMenu, setBaudMenu] = useState(false);
  const [refreshing, setRefreshing] = useState(false);

  const inUse = useMemo(() => {
    const m = new Map<string, number>();
    for (const s of Object.values(sessions)) {
      const tr = s.info.config.transport;
      if (tr.type === "serial" && s.info.state !== "closed" && s.info.state !== "error") m.set(tr.port, s.info.id);
    }
    return m;
  }, [sessions]);

  // Fetch saved profiles for every listed port (for the "last used" hint).
  useEffect(() => {
    for (const p of ports) if (!(p.name in useStart.getState().profiles)) void profileFor(p);
  }, [ports]);

  const profilesReady = ports.every((p) => p.name in st.profiles);
  const sorted = useMemo(
    () => [...ports].sort((a, b) => Number(newPorts.includes(b.name)) - Number(newPorts.includes(a.name))),
    [ports, newPorts],
  );

  // Keep a sensible selection: a just-plugged device, else the most recently used one.
  useEffect(() => {
    const cur = useStart.getState();
    if (cur.manual) return; // a typed path is the user's explicit choice
    const exists = cur.selected != null && ports.some((p) => p.name === cur.selected);
    if (cur.selected != null && !exists) cur.set({ selected: null, userPicked: false, detect: { status: "idle" } });
    if (!profilesReady || ports.length === 0) return;
    const freshNew = newPorts.filter((n) => ports.some((p) => p.name === n) && !inUse.has(n) && !autoPickedNew.has(n));
    const newest = freshNew[freshNew.length - 1];
    if (newest && !(exists && cur.userPicked)) {
      autoPickedNew.add(newest);
      const p = ports.find((x) => x.name === newest);
      if (p && p.name !== cur.selected) void selectPort(p, false);
      return;
    }
    if (exists) return;
    const free = ports.filter((p) => !inUse.has(p.name));
    const byUse = [...free].sort((a, b) => (cur.profiles[b.name]?.lastUsed ?? 0) - (cur.profiles[a.name]?.lastUsed ?? 0));
    const pick = byUse[0] ?? ports[0];
    if (pick) void selectPort(pick, false);
  }, [ports, newPorts, profilesReady, inUse]);

  const selectedPort: PortInfo | null = st.manual
    ? st.selected
      ? (ports.find((p) => p.name === st.selected) ?? manualPortInfo(st.selected))
      : null
    : (ports.find((p) => p.name === st.selected) ?? null);
  const openTab = selectedPort ? inUse.get(selectedPort.name) : undefined;
  const baudErr = validateBaud(st.baud);
  const framing = st.framing ?? settings?.defaultFraming ?? DEFAULT_SETTINGS.defaultFraming;

  const doConnect = async () => {
    if (!selectedPort || baudErr || st.connecting) return;
    if (openTab != null) {
      useApp.getState().setActive(openTab);
      return;
    }
    detectToken++;
    st.set({ connecting: true, error: null, detect: st.detect.status === "running" ? { status: "idle" } : st.detect });
    const serial: SerialConfig = {
      port: selectedPort.name,
      baud: Number(st.baud),
      dataBits: st.dataBits,
      parity: st.parity,
      stopBits: st.stopBits,
      flow: st.flow,
      dtr: triValue(st.dtr),
      rts: triValue(st.rts),
    };
    const config: SessionConfig = { name: selectedPort.friendlyName, transport: { type: "serial", ...serial }, framing };
    try {
      const prof = st.profiles[selectedPort.name];
      const id = await connect(config, { device: deviceKeyFor(selectedPort), view: prof?.view ?? undefined });
      if (id != null) await saveDeviceProfile(id);
      useStart.setState((s) => {
        const profiles = { ...s.profiles };
        delete profiles[selectedPort.name]; // refetch next time
        return { profiles, connecting: false, notice: null };
      });
    } catch (e) {
      st.set({ connecting: false, error: describeError(e, t) });
    }
  };

  const refresh = async () => {
    setRefreshing(true);
    await refreshPorts();
    setTimeout(() => setRefreshing(false), 300);
  };

  const openManual = () => {
    st.set({ manualOpen: true });
    setTimeout(() => manualRef.current?.focus(), 0);
  };

  const prof = selectedPort && !st.manual ? st.profiles[selectedPort.name] : null;
  const detect = st.detect.port === st.selected ? st.detect : { status: "idle" as const };
  const res = detect.status === "done" ? detect.result : undefined;
  const confident = !!res?.baud && res.confidence >= MIN_CONFIDENCE;
  const candidates = res
    ? [...res.scores].filter((x) => x.score > 0 && x.bytes > 0).sort((a, b) => b.score - a.score).slice(0, 3)
    : [];
  const showForm = ports.length > 0 || st.manualOpen;

  return (
    <form
      className="start-form"
      onSubmit={(e) => {
        e.preventDefault();
        void doConnect();
      }}
    >
      {st.notice && (
        <Banner kind="info" onClose={() => st.set({ notice: null })} closeLabel={t("common.close")}>
          {st.notice}
        </Banner>
      )}
      {ports.length === 0 ? (
        <div className="start-empty">
          <IconPlugConnectedX size={28} stroke={1.5} className="start-empty-icon" aria-hidden />
          <div className="start-empty-title">{t("start.empty.title")}</div>
          <div className="start-empty-hint">{t("start.empty.hint")}</div>
          <div className="start-empty-actions">
            <Button size="sm" icon={refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />} onClick={refresh} disabled={refreshing}>
              {t("start.refresh")}
            </Button>
            <Button size="sm" variant="ghost" icon={<IconWorld size={14} />} onClick={() => st.set({ tab: "network" })}>
              {t("start.empty.useNetwork")}
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div className="start-section-head">
            <span>{t("start.devices")}</span>
            <IconButton label={t("start.refresh")} size="sm" onClick={refresh} disabled={refreshing}>
              {refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />}
            </IconButton>
          </div>
          <div className="start-devices" role="radiogroup" aria-label={t("start.devices")}>
            {sorted.map((p) => {
              const on = !st.manual && p.name === st.selected;
              const pp = st.profiles[p.name];
              const isNew = newPorts.includes(p.name);
              const busy = inUse.has(p.name);
              return (
                <button
                  key={p.name}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  className={`dev-card${on ? " is-selected" : ""}`}
                  // Clicking the auto-selected card still makes it the user's choice,
                  // so a device plugged in afterwards does not take the selection.
                  onClick={() => (on ? st.set({ userPicked: true }) : void selectPort(p, true))}
                  onDoubleClick={() => void doConnect()}
                  onKeyDown={(e) => {
                    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
                    e.preventDefault();
                    const i = sorted.indexOf(p);
                    const n = sorted[(i + (e.key === "ArrowDown" ? 1 : sorted.length - 1)) % sorted.length];
                    void selectPort(n, true);
                    const sib = e.currentTarget.parentElement?.children[sorted.indexOf(n)] as HTMLElement | undefined;
                    sib?.focus();
                  }}
                  tabIndex={on || ((!st.selected || st.manual) && p === sorted[0]) ? 0 : -1}
                >
                  <span className="dev-icon" aria-hidden>
                    <PortIcon kind={p.kind} />
                  </span>
                  <span className="dev-main">
                    <span className="dev-name">
                      <span className="dev-name-text">{p.friendlyName}</span>
                      {isNew && <span className="badge badge-new">{t("start.justPlugged")}</span>}
                      {busy && <span className="badge">{t("start.inUse")}</span>}
                    </span>
                    <span className="dev-sub">
                      <span className="pl-mono dev-port">{p.name}</span>
                      {p.chip && <span className="chip">{p.chip}</span>}
                      {pp && (
                        <span className="dev-last">
                          {t("start.lastUsed", {
                            baud: pp.serial.baud,
                            fmt: serialShort(pp.serial.dataBits, pp.serial.parity, pp.serial.stopBits),
                          })}
                        </span>
                      )}
                    </span>
                  </span>
                  <span className={`dev-radio${on ? " is-on" : ""}`} aria-hidden>
                    {on && <IconCheck size={12} stroke={3} />}
                  </span>
                </button>
              );
            })}
          </div>
        </>
      )}

      {st.manualOpen ? (
        <div className={`start-manual${st.manual && st.selected ? " is-active" : ""}`}>
          <label className="start-label" htmlFor="start-manual">
            {t("start.manualLabel")}
          </label>
          <input
            id="start-manual"
            ref={manualRef}
            className="pl-input pl-mono"
            value={st.manual ? (st.selected ?? "") : ""}
            placeholder={t("start.manualPlaceholder")}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(e) => {
              selectToken++;
              detectToken++;
              const v = e.target.value.trim();
              st.set({ manual: true, selected: v || null, userPicked: true, error: null, detect: { status: "idle" } });
            }}
          />
        </div>
      ) : (
        <button type="button" className="start-adv-toggle start-manual-link" onClick={openManual}>
          {t("start.manualOpen")}
        </button>
      )}

      {showForm && (
        <>
          <div className="start-baud">
            <label className="start-label" htmlFor="start-baud">
              {t("start.baud")}
            </label>
            <div className="baud-field">
              <input
                id="start-baud"
                className={`pl-input pl-mono${baudErr ? " is-invalid" : ""}`}
                inputMode="numeric"
                value={st.baud}
                aria-invalid={!!baudErr}
                aria-describedby="start-baud-status"
                onChange={(e) => st.set({ baud: e.target.value.replace(/[^\d]/g, ""), baudSource: "manual" })}
              />
              <IconButton
                ref={baudMenuAnchor}
                label={t("start.baudPick")}
                size="sm"
                onClick={() => setBaudMenu((v) => !v)}
                aria-haspopup="menu"
                aria-expanded={baudMenu}
              >
                <IconChevronDown size={14} />
              </IconButton>
            </div>
            <Menu
              open={baudMenu}
              onClose={() => setBaudMenu(false)}
              anchor={baudMenuAnchor.current}
              label={t("start.baudPick")}
              items={COMMON_BAUDS.map((b) => ({
                id: String(b),
                label: <span className="pl-mono">{b}</span>,
                checked: st.baud === String(b),
                onSelect: () => st.set({ baud: String(b), baudSource: "manual" }),
              }))}
            />
            <Button
              size="sm"
              variant="ghost"
              icon={detect.status === "running" ? <Spinner size={12} /> : <IconWand size={14} />}
              disabled={!selectedPort || detect.status === "running" || openTab != null}
              onClick={() => selectedPort && runDetect(selectedPort.name)}
            >
              {t("start.autoDetect")}
            </Button>
            <span id="start-baud-status" className="start-baud-status" aria-live="polite">
              {baudErr ? (
                <span className="is-error">{t(baudErr)}</span>
              ) : detect.status === "running" ? (
                t("start.detecting")
              ) : confident && res?.baud ? (
                <span className="is-ok">{t("start.detected", { baud: res.baud, pct: Math.round(res.confidence * 100) })}</span>
              ) : res && candidates.length ? (
                <>
                  <span className="is-warn">{t("start.detectUnsure")}</span>
                  {candidates.map((c) => (
                    <button
                      key={c.baud}
                      type="button"
                      className="baud-cand pl-mono"
                      title={t("start.useBaud", { baud: c.baud, pct: Math.round(c.score * 100) })}
                      onClick={() => st.set({ baud: String(c.baud), baudSource: "manual" })}
                    >
                      {c.baud}
                    </button>
                  ))}
                </>
              ) : res ? (
                t("start.detectNone", { baud: st.baud })
              ) : detect.status === "error" ? (
                t("start.detectFailed")
              ) : st.baudSource === "profile" && prof ? (
                t("start.fromProfile")
              ) : null}
            </span>
          </div>

          <div className="start-adv">
            <button
              type="button"
              className="start-adv-toggle"
              aria-expanded={st.showAdvanced}
              onClick={() => st.set({ showAdvanced: !st.showAdvanced })}
            >
              {st.showAdvanced ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
              <span>{t("start.advanced")}</span>
              {!st.showAdvanced && (
                <span className="start-adv-summary">
                  {serialShort(st.dataBits, st.parity, st.stopBits)}
                  {st.flow !== "none" ? ` · ${t(`serial.flow.${st.flow}`)}` : ""}
                </span>
              )}
            </button>
            {st.showAdvanced && (
              <div className="start-adv-grid">
                <label className="pl-form-label" htmlFor="adv-db">
                  {t("serial.dataBits")}
                </label>
                <Select id="adv-db" value={st.dataBits} onChange={(e) => st.set({ dataBits: Number(e.target.value) })}>
                  {[5, 6, 7, 8].map((n) => (
                    <option key={n} value={n}>
                      {n}
                    </option>
                  ))}
                </Select>
                <label className="pl-form-label" htmlFor="adv-par">
                  {t("serial.parity")}
                </label>
                <Select id="adv-par" value={st.parity} onChange={(e) => st.set({ parity: e.target.value as typeof st.parity })}>
                  <option value="none">{t("serial.parity.none")}</option>
                  <option value="even">{t("serial.parity.even")}</option>
                  <option value="odd">{t("serial.parity.odd")}</option>
                </Select>
                <label className="pl-form-label" htmlFor="adv-sb">
                  {t("serial.stopBits")}
                </label>
                <Select id="adv-sb" value={st.stopBits} onChange={(e) => st.set({ stopBits: Number(e.target.value) })}>
                  <option value={1}>1</option>
                  <option value={2}>2</option>
                </Select>
                <label className="pl-form-label" htmlFor="adv-flow">
                  {t("serial.flow")}
                </label>
                <Select id="adv-flow" value={st.flow} onChange={(e) => st.set({ flow: e.target.value as typeof st.flow })}>
                  <option value="none">{t("serial.flow.none")}</option>
                  <option value="hardware">{t("serial.flow.hardware")}</option>
                  <option value="software">{t("serial.flow.software")}</option>
                </Select>
                <label className="pl-form-label" htmlFor="adv-dtr">
                  DTR
                </label>
                <Select id="adv-dtr" value={st.dtr} onChange={(e) => st.set({ dtr: e.target.value as Tri })}>
                  <option value="default">{t("serial.signal.default")}</option>
                  <option value="on">{t("serial.signal.on")}</option>
                  <option value="off">{t("serial.signal.off")}</option>
                </Select>
                <label className="pl-form-label" htmlFor="adv-rts">
                  RTS
                </label>
                <Select id="adv-rts" value={st.rts} onChange={(e) => st.set({ rts: e.target.value as Tri })}>
                  <option value="default">{t("serial.signal.default")}</option>
                  <option value="on">{t("serial.signal.on")}</option>
                  <option value="off">{t("serial.signal.off")}</option>
                </Select>
                <FramingEditor value={framing} onChange={(f) => st.set({ framing: f })} />
              </div>
            )}
          </div>

          <Button
            type="submit"
            variant="primary"
            size="lg"
            block
            disabled={!selectedPort || !!baudErr || st.connecting}
            icon={st.connecting ? <Spinner size={14} /> : undefined}
          >
            {st.connecting ? t("start.connecting") : openTab != null ? t("start.goToTab") : t("start.connect")}
          </Button>
        </>
      )}
      {st.error && (
        <Banner kind="danger" onClose={() => st.set({ error: null })} closeLabel={t("common.close")}>
          {st.error}
        </Banner>
      )}
    </form>
  );
}
