// Shared, token-styled form controls for panels / settings / workspace dialogs.
import type { ReactNode, SelectHTMLAttributes } from "react";
import { IconChevronDown } from "@tabler/icons-react";
import "./ui.css";

export interface SelectOption<V extends string = string> {
  value: V;
  label: string;
  disabled?: boolean;
}

type NativeSelectProps = Omit<SelectHTMLAttributes<HTMLSelectElement>, "onChange" | "value">;

export function Select<V extends string>({
  value,
  options,
  onChange,
  className,
  groups,
  ...rest
}: NativeSelectProps & {
  value: V;
  options: SelectOption<V>[];
  onChange(v: V): void;
  /** Optional extra option groups appended after `options`. */
  groups?: { label: string; options: SelectOption<V>[] }[];
}) {
  return (
    <span className={`pp-select ${className ?? ""}`}>
      <select {...rest} value={value} onChange={(e) => onChange(e.target.value as V)}>
        {options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
        {groups?.map((g) => (
          <optgroup key={g.label} label={g.label}>
            {g.options.map((o) => (
              <option key={o.value} value={o.value} disabled={o.disabled}>
                {o.label}
              </option>
            ))}
          </optgroup>
        ))}
      </select>
      <IconChevronDown size={13} className="pp-select-chev" aria-hidden />
    </span>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  disabled,
  title,
}: {
  checked: boolean;
  onChange(v: boolean): void;
  label?: ReactNode;
  disabled?: boolean;
  title?: string;
}) {
  return (
    <label className={`pp-switch ${disabled ? "is-disabled" : ""}`} title={title}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="pp-switch-track" aria-hidden>
        <span className="pp-switch-thumb" />
      </span>
      {label != null && <span className="pp-switch-label">{label}</span>}
    </label>
  );
}

export function Field({ label, hint, children, wide }: { label: ReactNode; hint?: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <label className={`pp-field ${wide ? "pp-field-wide" : ""}`}>
      <span className="pp-field-label">{label}</span>
      {children}
      {hint && <span className="pp-field-hint">{hint}</span>}
    </label>
  );
}

export function Segmented<V extends string>({
  value,
  options,
  onChange,
  size,
}: {
  value: V;
  options: SelectOption<V>[];
  onChange(v: V): void;
  size?: "sm";
}) {
  return (
    <div className={`pp-seg ${size === "sm" ? "pp-seg-sm" : ""}`} role="radiogroup">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          className={value === o.value ? "is-on" : ""}
          onClick={() => onChange(o.value)}
          disabled={o.disabled}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Empty({ icon, title, hint, children }: { icon?: ReactNode; title: ReactNode; hint?: ReactNode; children?: ReactNode }) {
  return (
    <div className="pp-empty">
      {icon && <div className="pp-empty-icon">{icon}</div>}
      <div className="pp-empty-title">{title}</div>
      {hint && <div className="pp-empty-hint">{hint}</div>}
      {children && <div className="pp-empty-actions">{children}</div>}
    </div>
  );
}
