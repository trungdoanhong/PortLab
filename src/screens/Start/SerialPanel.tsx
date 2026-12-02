import { portDisplayName } from "../../lib/portName";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  IconChevronDown,
  IconChevronRight,
  IconPlugConnectedX,
  IconRefresh,
  IconWand,
  IconWorld,
} from "@tabler/icons-react";
import {
  api,
  type PortInfo,
  type SerialConfig,
  type SessionConfig,
} from "../../api";
import { useApp } from "../../store/app";
import { connect, deviceKeyFor, saveDeviceProfile } from "../../store/sessions";
import { refreshPorts } from "../../store/eventLoop";
import { DEFAULT_SETTINGS } from "../../store/settings";
import { useT } from "../../i18n";
import { describeError, errorMessage } from "../../lib/errors";
import { serialShort } from "../../lib/format";
import { validateBaud } from "../../lib/validate";
import { transportPorts } from "../../lib/monitor";
import {
  Banner,
  Button,
  IconButton,
  Spinner,
} from "../../components/common/controls";
import { FramingEditor } from "../../components/common/FramingEditor";
import { BaudInput, DeviceCards, LineOptionsGrid } from "./SerialFields";
import { useStart, type Tri } from "./startStore";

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
  useStart.setState((s) => ({
    profiles: { ...s.profiles, [port.name]: prof },
  }));
  return prof;
}

/** Port name → id of the live session holding it (serial or monitor). */
export function portsInUse(
  sessions: ReturnType<typeof useApp.getState>["sessions"],
): Map<string, number> {
  const m = new Map<string, number>();
  for (const s of Object.values(sessions)) {
    if (s.info.state === "closed" || s.info.state === "error") continue;
    for (const p of transportPorts(s.info.config.transport))
      m.set(p, s.info.id);
  }
  return m;
}

function portInUse(name: string): number | null {
  return portsInUse(useApp.getState().sessions).get(name) ?? null;
}

export async function runDetect(port: string) {
  const token = ++detectToken;
  useStart.getState().set({ detect: { status: "running", port } });
  try {
    const result = await api.detectBaud({ port });
    if (token !== detectToken || useStart.getState().selected !== port) return;
    const st = useStart.getState();
    const patch: Parameters<typeof st.set>[0] = {
      detect: { status: "done", port, result },
    };
    if (
      result.baud &&
      result.confidence >= MIN_CONFIDENCE &&
      st.baudSource !== "manual"
    ) {
      patch.baud = String(result.baud);
      patch.baudSource = "detected";
    }
    st.set(patch);
  } catch (e) {
    if (token !== detectToken) return;
    useStart
      .getState()
      .set({ detect: { status: "error", port, error: errorMessage(e) } });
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
  const manualRef = useRef<HTMLInputElement>(null);
  const [refreshing, setRefreshing] = useState(false);

  const inUse = useMemo(() => portsInUse(sessions), [sessions]);

  // Fetch saved profiles for every listed port (for the "last used" hint).
  useEffect(() => {
    for (const p of ports)
      if (!(p.name in useStart.getState().profiles)) void profileFor(p);
  }, [ports]);

  const profilesReady = ports.every((p) => p.name in st.profiles);
  const sorted = useMemo(
    () =>
      [...ports].sort(
        (a, b) =>
          Number(newPorts.includes(b.name)) - Number(newPorts.includes(a.name)),
      ),
    [ports, newPorts],
  );

  // Keep a sensible selection: a just-plugged device, else the most recently used one.
  useEffect(() => {
    const cur = useStart.getState();
    if (cur.manual) return; // a typed path is the user's explicit choice
    const exists =
      cur.selected != null && ports.some((p) => p.name === cur.selected);
    if (cur.selected != null && !exists)
      cur.set({
        selected: null,
        userPicked: false,
        detect: { status: "idle" },
      });
    if (!profilesReady || ports.length === 0) return;
    const freshNew = newPorts.filter(
      (n) =>
        ports.some((p) => p.name === n) &&
        !inUse.has(n) &&
        !autoPickedNew.has(n),
    );
    const newest = freshNew[freshNew.length - 1];
    if (newest && !(exists && cur.userPicked)) {
      autoPickedNew.add(newest);
      const p = ports.find((x) => x.name === newest);
      if (p && p.name !== cur.selected) void selectPort(p, false);
      return;
    }
    if (exists) return;
    const free = ports.filter((p) => !inUse.has(p.name));
    const byUse = [...free].sort(
      (a, b) =>
        (cur.profiles[b.name]?.lastUsed ?? 0) -
        (cur.profiles[a.name]?.lastUsed ?? 0),
    );
    const pick = byUse[0] ?? ports[0];
    if (pick) void selectPort(pick, false);
  }, [ports, newPorts, profilesReady, inUse]);

  const selectedPort: PortInfo | null = st.manual
    ? st.selected
      ? (ports.find((p) => p.name === st.selected) ??
        manualPortInfo(st.selected))
      : null
    : (ports.find((p) => p.name === st.selected) ?? null);
  const openTab = selectedPort ? inUse.get(selectedPort.name) : undefined;
  const baudErr = validateBaud(st.baud);
  const framing =
    st.framing ?? settings?.defaultFraming ?? DEFAULT_SETTINGS.defaultFraming;

  const doConnect = async () => {
    if (!selectedPort || baudErr || st.connecting) return;
    if (openTab != null) {
      useApp.getState().setActive(openTab);
      return;
    }
    detectToken++;
    st.set({
      connecting: true,
      error: null,
      detect: st.detect.status === "running" ? { status: "idle" } : st.detect,
    });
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
    const config: SessionConfig = {
      name: portDisplayName(selectedPort),
      transport: { type: "serial", ...serial },
      framing,
    };
    try {
      const prof = st.profiles[selectedPort.name];
      const id = await connect(config, {
        device: deviceKeyFor(selectedPort),
        view: prof?.view ?? undefined,
      });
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

  const prof =
    selectedPort && !st.manual ? st.profiles[selectedPort.name] : null;
  const detect =
    st.detect.port === st.selected ? st.detect : { status: "idle" as const };
  const res = detect.status === "done" ? detect.result : undefined;
  const confident = !!res?.baud && res.confidence >= MIN_CONFIDENCE;
  const candidates = res
    ? [...res.scores]
        .filter((x) => x.score > 0 && x.bytes > 0)
        .sort((a, b) => b.score - a.score)
        .slice(0, 3)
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
        <Banner
          kind="info"
          onClose={() => st.set({ notice: null })}
          closeLabel={t("common.close")}
        >
          {st.notice}
        </Banner>
      )}
      {ports.length === 0 ? (
        <div className="start-empty">
          <IconPlugConnectedX
            size={28}
            stroke={1.5}
            className="start-empty-icon"
            aria-hidden
          />
          <div className="start-empty-title">{t("start.empty.title")}</div>
          <div className="start-empty-hint">{t("start.empty.hint")}</div>
          <div className="start-empty-actions">
            <Button
              size="sm"
              icon={
                refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />
              }
              onClick={refresh}
              disabled={refreshing}
            >
              {t("start.refresh")}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              icon={<IconWorld size={14} />}
              onClick={() => st.set({ tab: "network" })}
            >
              {t("start.empty.useNetwork")}
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div className="start-section-head">
            <span>{t("start.devices")}</span>
            <IconButton
              label={t("start.refresh")}
              size="sm"
              onClick={refresh}
              disabled={refreshing}
            >
              {refreshing ? <Spinner size={12} /> : <IconRefresh size={14} />}
            </IconButton>
          </div>
          <DeviceCards
            ports={sorted}
            selected={st.manual ? null : st.selected}
            label={t("start.devices")}
            newPorts={newPorts}
            inUse={inUse}
            profiles={st.profiles}
            onSelect={(p, byUser) => void selectPort(p, byUser)}
            onReselect={() => st.set({ userPicked: true })}
            onActivate={() => void doConnect()}
          />
        </>
      )}

      {st.manualOpen ? (
        <div
          className={`start-manual${st.manual && st.selected ? " is-active" : ""}`}
        >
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
              st.set({
                manual: true,
                selected: v || null,
                userPicked: true,
                error: null,
                detect: { status: "idle" },
              });
            }}
          />
        </div>
      ) : (
        <button
          type="button"
          className="start-adv-toggle start-manual-link"
          onClick={openManual}
        >
          {t("start.manualOpen")}
        </button>
      )}

      {showForm && (
        <>
          <div className="start-baud">
            <label className="start-label" htmlFor="start-baud">
              {t("start.baud")}
            </label>
            <BaudInput
              id="start-baud"
              value={st.baud}
              invalid={!!baudErr}
              describedBy="start-baud-status"
              onChange={(v) => st.set({ baud: v, baudSource: "manual" })}
            />
            <Button
              size="sm"
              variant="ghost"
              icon={
                detect.status === "running" ? (
                  <Spinner size={12} />
                ) : (
                  <IconWand size={14} />
                )
              }
              disabled={
                !selectedPort || detect.status === "running" || openTab != null
              }
              onClick={() => selectedPort && runDetect(selectedPort.name)}
            >
              {t("start.autoDetect")}
            </Button>
            <span
              id="start-baud-status"
              className="start-baud-status"
              aria-live="polite"
            >
              {baudErr ? (
                <span className="is-error">{t(baudErr)}</span>
              ) : detect.status === "running" ? (
                t("start.detecting")
              ) : confident && res?.baud ? (
                <span className="is-ok">
                  {t("start.detected", {
                    baud: res.baud,
                    pct: Math.round(res.confidence * 100),
                  })}
                </span>
              ) : res && candidates.length ? (
                <>
                  <span className="is-warn">{t("start.detectUnsure")}</span>
                  {candidates.map((c) => (
                    <button
                      key={c.baud}
                      type="button"
                      className="baud-cand pl-mono"
                      title={t("start.useBaud", {
                        baud: c.baud,
                        pct: Math.round(c.score * 100),
                      })}
                      onClick={() =>
                        st.set({ baud: String(c.baud), baudSource: "manual" })
                      }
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
              {st.showAdvanced ? (
                <IconChevronDown size={14} />
              ) : (
                <IconChevronRight size={14} />
              )}
              <span>{t("start.advanced")}</span>
              {!st.showAdvanced && (
                <span className="start-adv-summary">
                  {serialShort(st.dataBits, st.parity, st.stopBits)}
                  {st.flow !== "none"
                    ? ` · ${t(`serial.flow.${st.flow}`)}`
                    : ""}
                </span>
              )}
            </button>
            {st.showAdvanced && (
              <LineOptionsGrid
                idPrefix="adv"
                value={{
                  dataBits: st.dataBits,
                  parity: st.parity,
                  stopBits: st.stopBits,
                  flow: st.flow,
                  dtr: st.dtr,
                  rts: st.rts,
                }}
                onChange={(p) => st.set(p)}
              >
                <FramingEditor
                  value={framing}
                  onChange={(f) => st.set({ framing: f })}
                />
              </LineOptionsGrid>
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
            {st.connecting
              ? t("start.connecting")
              : openTab != null
                ? t("start.goToTab")
                : t("start.connect")}
          </Button>
        </>
      )}
      {st.error && (
        <Banner
          kind="danger"
          onClose={() => st.set({ error: null })}
          closeLabel={t("common.close")}
        >
          {st.error}
        </Banner>
      )}
    </form>
  );
}
