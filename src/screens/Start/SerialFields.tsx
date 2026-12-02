// Building blocks shared by the Serial and Monitor tabs: device cards, baud input with the
// common-rates menu, and the line-settings grid (data bits / parity / stop bits / flow / DTR / RTS).
import {
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  IconBluetooth,
  IconCheck,
  IconChevronDown,
  IconCpu,
  IconPencil,
  IconUsb,
} from "@tabler/icons-react";
import type { DeviceProfile, FlowControl, Parity, PortInfo } from "../../api";
import { useT } from "../../i18n";
import { serialShort } from "../../lib/format";
import {
  aliasError,
  MAX_ALIAS_LEN,
  MAX_NOTE_LEN,
  portDisplayName,
} from "../../lib/portName";
import { renamePort } from "../../store/ports";
import { IconButton, Select } from "../../components/common/controls";
import { Menu } from "../../components/common/Popover";
import { COMMON_BAUDS, type Tri } from "./startStore";

export function PortIcon({ kind }: { kind: PortInfo["kind"] }) {
  if (kind === "bluetooth") return <IconBluetooth size={20} stroke={1.6} />;
  if (kind === "pci") return <IconCpu size={20} stroke={1.6} />;
  return <IconUsb size={20} stroke={1.6} />;
}

export interface DeviceCardsProps {
  ports: PortInfo[];
  selected: string | null;
  onSelect(port: PortInfo, byUser: boolean): void;
  /** Called when the already-selected card is clicked again. */
  onReselect?(port: PortInfo): void;
  onActivate?(): void;
  label: string;
  newPorts?: readonly string[];
  inUse?: ReadonlyMap<string, number> | ReadonlySet<string>;
  profiles?: Record<string, DeviceProfile | null>;
  /** Extra badges per port (e.g. "Adapter A" in the tap picker). */
  badges?: (port: PortInfo) => ReactNode;
  compact?: boolean;
  invalid?: boolean;
  describedBy?: string;
  /** Show the ✎ button to name devices (default true). */
  renamable?: boolean;
}

/** Inline "name this device" form shown in place of a device card. */
function RenameForm({ port, onDone }: { port: PortInfo; onDone(): void }) {
  const t = useT();
  const [name, setName] = useState(port.alias ?? "");
  const [note, setNote] = useState(port.aliasNote ?? "");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);
  const err = aliasError(name);
  const save = async (value = name) => {
    if (aliasError(value)) return;
    setBusy(true);
    const ok = await renamePort(port.name, value, value.trim() ? note : "");
    setBusy(false);
    if (ok) onDone();
  };
  return (
    // Not a <form>: the start screen is already one, and forms can't be nested.
    <div
      className="dev-card is-editing"
      role="group"
      aria-label={t("start.aliasLabel", { port: port.name })}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onDone();
        } else if (
          e.key === "Enter" &&
          (e.target as HTMLElement).tagName === "INPUT"
        ) {
          // Keep Enter from submitting the surrounding connect form.
          e.preventDefault();
          e.stopPropagation();
          void save();
        }
      }}
    >
      <span className="dev-icon" aria-hidden>
        <PortIcon kind={port.kind} />
      </span>
      <span className="dev-edit-fields">
        <input
          ref={inputRef}
          className="pl-input dev-edit-name"
          value={name}
          maxLength={MAX_ALIAS_LEN + 8}
          placeholder={t("start.aliasPlaceholder")}
          aria-label={t("start.aliasLabel", { port: port.name })}
          aria-invalid={err ? true : undefined}
          onChange={(e) => setName(e.target.value)}
        />
        <input
          className="pl-input dev-edit-note"
          value={note}
          maxLength={MAX_NOTE_LEN}
          placeholder={t("start.notePlaceholder")}
          aria-label={t("start.noteLabel")}
          onChange={(e) => setNote(e.target.value)}
        />
        <span className="dev-sub">
          {err ? (
            <span className="dev-edit-err">
              {t(`start.aliasError.${err}`, { n: MAX_ALIAS_LEN })}
            </span>
          ) : (
            <>
              <span className="pl-mono dev-port">{port.name}</span>
              <span className="dev-last">{port.friendlyName}</span>
            </>
          )}
        </span>
      </span>
      <span className="dev-edit-actions">
        <button
          type="submit"
          className="pl-btn pl-btn-primary pl-btn-sm"
          disabled={busy || !!err}
        >
          {t("start.save")}
        </button>
        {port.alias && (
          <button
            type="button"
            className="pl-btn pl-btn-sm"
            disabled={busy}
            onClick={() => void save("")}
          >
            {t("start.removeName")}
          </button>
        )}
        <button
          type="button"
          className="pl-btn pl-btn-ghost pl-btn-sm"
          disabled={busy}
          onClick={onDone}
        >
          {t("start.cancel")}
        </button>
      </span>
    </div>
  );
}

export function DeviceCards({
  ports,
  selected,
  onSelect,
  onReselect,
  onActivate,
  label,
  newPorts = [],
  inUse,
  profiles,
  badges,
  compact,
  invalid,
  describedBy,
  renamable = true,
}: DeviceCardsProps) {
  const t = useT();
  const [editing, setEditing] = useState<string | null>(null);
  const groupRef = useRef<HTMLDivElement>(null);
  return (
    <div
      ref={groupRef}
      className={`start-devices${compact ? " is-compact" : ""}${invalid ? " is-invalid" : ""}`}
      role="radiogroup"
      aria-label={label}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
    >
      {ports.map((p) => {
        const on = p.name === selected;
        const pp = profiles?.[p.name];
        const isNew = newPorts.includes(p.name);
        const busy = inUse?.has(p.name) ?? false;
        if (editing === p.name)
          return (
            <RenameForm key={p.name} port={p} onDone={() => setEditing(null)} />
          );
        const display = portDisplayName(p);
        return (
          <div key={p.name} className="dev-card-wrap">
            <button
              type="button"
              role="radio"
              aria-checked={on}
              className={`dev-card${on ? " is-selected" : ""}`}
              // Clicking the auto-selected card still makes it the user's choice,
              // so a device plugged in afterwards does not take the selection.
              onClick={() => (on ? onReselect?.(p) : onSelect(p, true))}
              onDoubleClick={() => onActivate?.()}
              onKeyDown={(e) => {
                if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
                e.preventDefault();
                const i = ports.indexOf(p);
                const n =
                  ports[
                    (i + (e.key === "ArrowDown" ? 1 : ports.length - 1)) %
                      ports.length
                  ];
                onSelect(n, true);
                const radios =
                  groupRef.current?.querySelectorAll<HTMLElement>(
                    "[role=radio]",
                  );
                radios?.[ports.indexOf(n)]?.focus();
              }}
              tabIndex={
                on ||
                (!ports.some((x) => x.name === selected) && p === ports[0])
                  ? 0
                  : -1
              }
              title={p.aliasNote ? `${display} — ${p.aliasNote}` : undefined}
            >
              <span className="dev-icon" aria-hidden>
                <PortIcon kind={p.kind} />
              </span>
              <span className="dev-main">
                <span className="dev-name">
                  <span className="dev-name-text">{display}</span>
                  {isNew && (
                    <span className="badge badge-new">
                      {t("start.justPlugged")}
                    </span>
                  )}
                  {busy && <span className="badge">{t("start.inUse")}</span>}
                  {badges?.(p)}
                </span>
                <span className="dev-sub">
                  <span className="pl-mono dev-port">{p.name}</span>
                  {p.alias ? (
                    <span className="dev-model">{p.friendlyName}</span>
                  ) : (
                    p.chip && <span className="chip">{p.chip}</span>
                  )}
                  {pp && !compact && (
                    <span className="dev-last">
                      {t("start.lastUsed", {
                        baud: pp.serial.baud,
                        fmt: serialShort(
                          pp.serial.dataBits,
                          pp.serial.parity,
                          pp.serial.stopBits,
                        ),
                      })}
                    </span>
                  )}
                </span>
              </span>
              <span className={`dev-radio${on ? " is-on" : ""}`} aria-hidden>
                {on && <IconCheck size={12} stroke={3} />}
              </span>
            </button>
            {renamable && (
              <IconButton
                size="sm"
                className="dev-rename"
                label={
                  p.alias
                    ? t("start.renameDevice", { name: display })
                    : t("start.nameDevice")
                }
                onClick={() => setEditing(p.name)}
              >
                <IconPencil size={14} />
              </IconButton>
            )}
          </div>
        );
      })}
    </div>
  );
}

/** Baud input + dropdown of common rates. */
export function BaudInput({
  id,
  value,
  onChange,
  invalid,
  describedBy,
}: {
  id: string;
  value: string;
  /** manual = typed or picked from the menu */
  onChange(v: string): void;
  invalid?: boolean;
  describedBy?: string;
}) {
  const t = useT();
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <div className="baud-field">
        <input
          id={id}
          className={`pl-input pl-mono${invalid ? " is-invalid" : ""}`}
          inputMode="numeric"
          value={value}
          aria-invalid={!!invalid}
          aria-describedby={describedBy}
          onChange={(e) => onChange(e.target.value.replace(/[^\d]/g, ""))}
        />
        <IconButton
          ref={anchor}
          label={t("start.baudPick")}
          size="sm"
          onClick={() => setOpen((v) => !v)}
          aria-haspopup="menu"
          aria-expanded={open}
        >
          <IconChevronDown size={14} />
        </IconButton>
      </div>
      <Menu
        open={open}
        onClose={() => setOpen(false)}
        anchor={anchor.current}
        label={t("start.baudPick")}
        items={COMMON_BAUDS.map((b) => ({
          id: String(b),
          label: <span className="pl-mono">{b}</span>,
          checked: value === String(b),
          onSelect: () => onChange(String(b)),
        }))}
      />
    </>
  );
}

export interface LineOptions {
  dataBits: number;
  parity: Parity;
  stopBits: number;
  flow: FlowControl;
  dtr?: Tri;
  rts?: Tri;
}

/** Grid of line-setting selects. DTR/RTS rows appear when their values are given. */
export function LineOptionsGrid({
  idPrefix,
  value,
  onChange,
  children,
}: {
  idPrefix: string;
  value: LineOptions;
  onChange(p: Partial<LineOptions>): void;
  children?: ReactNode;
}) {
  const t = useT();
  const id = (s: string) => `${idPrefix}-${s}`;
  return (
    <div className="start-adv-grid">
      <label className="pl-form-label" htmlFor={id("db")}>
        {t("serial.dataBits")}
      </label>
      <Select
        id={id("db")}
        value={value.dataBits}
        onChange={(e) => onChange({ dataBits: Number(e.target.value) })}
      >
        {[5, 6, 7, 8].map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </Select>
      <label className="pl-form-label" htmlFor={id("par")}>
        {t("serial.parity")}
      </label>
      <Select
        id={id("par")}
        value={value.parity}
        onChange={(e) => onChange({ parity: e.target.value as Parity })}
      >
        <option value="none">{t("serial.parity.none")}</option>
        <option value="even">{t("serial.parity.even")}</option>
        <option value="odd">{t("serial.parity.odd")}</option>
      </Select>
      <label className="pl-form-label" htmlFor={id("sb")}>
        {t("serial.stopBits")}
      </label>
      <Select
        id={id("sb")}
        value={value.stopBits}
        onChange={(e) => onChange({ stopBits: Number(e.target.value) })}
      >
        <option value={1}>1</option>
        <option value={2}>2</option>
      </Select>
      <label className="pl-form-label" htmlFor={id("flow")}>
        {t("serial.flow")}
      </label>
      <Select
        id={id("flow")}
        value={value.flow}
        onChange={(e) => onChange({ flow: e.target.value as FlowControl })}
      >
        <option value="none">{t("serial.flow.none")}</option>
        <option value="hardware">{t("serial.flow.hardware")}</option>
        <option value="software">{t("serial.flow.software")}</option>
      </Select>
      {value.dtr !== undefined && (
        <>
          <label className="pl-form-label" htmlFor={id("dtr")}>
            DTR
          </label>
          <Select
            id={id("dtr")}
            value={value.dtr}
            onChange={(e) => onChange({ dtr: e.target.value as Tri })}
          >
            <option value="default">{t("serial.signal.default")}</option>
            <option value="on">{t("serial.signal.on")}</option>
            <option value="off">{t("serial.signal.off")}</option>
          </Select>
        </>
      )}
      {value.rts !== undefined && (
        <>
          <label className="pl-form-label" htmlFor={id("rts")}>
            RTS
          </label>
          <Select
            id={id("rts")}
            value={value.rts}
            onChange={(e) => onChange({ rts: e.target.value as Tri })}
          >
            <option value="default">{t("serial.signal.default")}</option>
            <option value="on">{t("serial.signal.on")}</option>
            <option value="off">{t("serial.signal.off")}</option>
          </Select>
        </>
      )}
      {children}
    </div>
  );
}
