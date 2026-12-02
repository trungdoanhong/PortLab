// Basic controls: buttons, segmented control, select, switch, spinner, banner, kbd.
import { forwardRef, type ButtonHTMLAttributes, type ReactNode, type SelectHTMLAttributes } from "react";
import { IconAlertTriangle, IconChevronDown, IconCircleCheck, IconInfoCircle, IconX } from "@tabler/icons-react";
import "./common.css";

type Variant = "primary" | "secondary" | "ghost" | "danger";
type Size = "sm" | "md" | "lg";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  icon?: ReactNode;
  block?: boolean;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "secondary", size = "md", icon, block, className, children, type = "button", ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      className={`pl-btn pl-btn-${variant} pl-btn-${size}${block ? " pl-btn-block" : ""}${className ? " " + className : ""}`}
      {...rest}
    >
      {icon}
      {children != null && children !== false && <span className="pl-btn-label">{children}</span>}
    </button>
  );
});

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  label: string;
  active?: boolean;
  size?: "sm" | "md";
}

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton(
  { label, active, size = "md", className, children, type = "button", ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      aria-label={label}
      title={label}
      aria-pressed={active === undefined ? undefined : active}
      className={`pl-iconbtn pl-iconbtn-${size}${active ? " is-active" : ""}${className ? " " + className : ""}`}
      {...rest}
    >
      {children}
    </button>
  );
});

export interface SegmentedOption<V extends string> {
  value: V;
  label: ReactNode;
  title?: string;
}

export function Segmented<V extends string>({
  options,
  value,
  onChange,
  size = "md",
  label,
  className,
}: {
  options: SegmentedOption<V>[];
  value: V;
  onChange(v: V): void;
  size?: "sm" | "md";
  label: string;
  className?: string;
}) {
  return (
    <div className={`pl-seg pl-seg-${size}${className ? " " + className : ""}`} role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          title={o.title}
          className={o.value === value ? "is-on" : ""}
          onClick={() => onChange(o.value)}
          onKeyDown={(e) => {
            if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
            e.preventDefault();
            const i = options.findIndex((x) => x.value === value);
            const n = options[(i + (e.key === "ArrowRight" ? 1 : options.length - 1)) % options.length];
            onChange(n.value);
            const sib = (e.currentTarget.parentElement?.children[options.indexOf(n)] as HTMLElement | undefined) ?? null;
            sib?.focus();
          }}
          tabIndex={o.value === value ? 0 : -1}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Select({ className, children, ...rest }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <span className={`pl-select${className ? " " + className : ""}`}>
      <select {...rest}>{children}</select>
      <IconChevronDown size={14} aria-hidden className="pl-select-chev" />
    </span>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange(v: boolean): void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      className={`pl-switch${checked ? " is-on" : ""}`}
      onClick={() => onChange(!checked)}
    >
      <span className="pl-switch-knob" />
    </button>
  );
}

export function Spinner({ size = 14, label }: { size?: number; label?: string }) {
  return (
    <span
      className="pl-spinner"
      style={{ width: size, height: size }}
      role={label ? "status" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}

export function Banner({
  kind = "info",
  children,
  onClose,
  closeLabel,
  action,
}: {
  kind?: "info" | "warning" | "danger" | "success";
  children: ReactNode;
  onClose?: () => void;
  closeLabel?: string;
  action?: ReactNode;
}) {
  const Icon = kind === "success" ? IconCircleCheck : kind === "info" ? IconInfoCircle : IconAlertTriangle;
  return (
    <div className={`pl-banner pl-banner-${kind}`} role={kind === "danger" ? "alert" : "status"}>
      <Icon size={16} className="pl-banner-icon" aria-hidden />
      <div className="pl-banner-text">{children}</div>
      {action}
      {onClose && (
        <IconButton label={closeLabel ?? "×"} size="sm" onClick={onClose}>
          <IconX size={14} />
        </IconButton>
      )}
    </div>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="pl-kbd">{children}</kbd>;
}

export const isMac = typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
/** "⌘F" on macOS, "Ctrl+F" elsewhere. */
export function shortcut(key: string, shift = false): string {
  return isMac ? `${shift ? "⇧" : ""}⌘${key}` : `Ctrl+${shift ? "Shift+" : ""}${key}`;
}
