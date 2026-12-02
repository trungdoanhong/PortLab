// Anchored popover + menu (used for dropdowns, context menus and settings popovers).
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { IconCheck } from "@tabler/icons-react";
import "./common.css";

export interface PopoverProps {
  open: boolean;
  onClose(): void;
  /** Element to anchor to, or a point (context menus). */
  anchor: HTMLElement | null | { x: number; y: number };
  align?: "start" | "end";
  children: ReactNode;
  className?: string;
  label?: string;
  role?: string;
  /** Focus the first focusable child on open (default true). */
  autoFocus?: boolean;
}

export function Popover({ open, onClose, anchor, align = "start", children, className, label, role = "dialog", autoFocus = true }: PopoverProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    if (!open || !anchor || !ref.current) {
      setPos(null);
      return;
    }
    const el = ref.current;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let top: number;
    let left: number;
    if (anchor instanceof HTMLElement) {
      const r = anchor.getBoundingClientRect();
      top = r.bottom + 4;
      if (top + h > vh - 8 && r.top - h - 4 >= 8) top = r.top - h - 4;
      left = align === "end" ? r.right - w : r.left;
    } else {
      top = anchor.y;
      left = anchor.x;
      if (top + h > vh - 8) top = Math.max(8, anchor.y - h);
    }
    left = Math.max(8, Math.min(left, vw - w - 8));
    top = Math.max(8, Math.min(top, vh - h - 8));
    setPos((prev) => (prev && prev.top === top && prev.left === left ? prev : { top, left }));
  }, [open, anchor, align]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (ref.current?.contains(t)) return;
      if (anchor instanceof HTMLElement && anchor.contains(t)) return;
      closeRef.current();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeRef.current();
        if (anchor instanceof HTMLElement) anchor.focus();
      }
    };
    const onResize = () => closeRef.current();
    document.addEventListener("mousedown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", onResize);
    };
  }, [open, anchor]);

  useEffect(() => {
    if (!open || !pos || !autoFocus) return;
    const el = ref.current?.querySelector<HTMLElement>(
      '[role="menuitem"]:not([disabled]), [role="menuitemradio"]:not([disabled]), input, select, button, textarea',
    );
    el?.focus({ preventScroll: true });
    // focus only once per open
  }, [open, pos !== null, autoFocus]);

  if (!open) return null;
  return createPortal(
    <div
      ref={ref}
      className={`pl-popover${className ? " " + className : ""}`}
      style={{ top: pos?.top ?? -9999, left: pos?.left ?? -9999, visibility: pos ? "visible" : "hidden" }}
      role={role}
      aria-label={label}
    >
      {children}
    </div>,
    document.body,
  );
}

export interface MenuItem {
  id: string;
  label: ReactNode;
  icon?: ReactNode;
  hint?: ReactNode;
  checked?: boolean;
  /** An on/off item (menuitemcheckbox) instead of one choice of a group (menuitemradio). */
  checkbox?: boolean;
  disabled?: boolean;
  danger?: boolean;
  onSelect?: () => void;
}
export type MenuEntry = MenuItem | "separator" | { heading: string };

export function Menu({
  items,
  onClose,
  open,
  anchor,
  align,
  label,
}: {
  items: MenuEntry[];
  onClose(): void;
  open: boolean;
  anchor: PopoverProps["anchor"];
  align?: "start" | "end";
  label?: string;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const hasChecks = items.some((i) => typeof i === "object" && "id" in i && i.checked !== undefined);

  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") return;
    e.preventDefault();
    const els = Array.from(listRef.current?.querySelectorAll<HTMLElement>(".pl-menu-item:not([disabled])") ?? []);
    if (!els.length) return;
    const i = els.indexOf(document.activeElement as HTMLElement);
    let n = 0;
    if (e.key === "ArrowDown") n = (i + 1) % els.length;
    else if (e.key === "ArrowUp") n = (i - 1 + els.length) % els.length;
    else if (e.key === "End") n = els.length - 1;
    els[n].focus();
  };

  return (
    <Popover open={open} onClose={onClose} anchor={anchor} align={align} className="pl-menu" role="menu" label={label}>
      <div ref={listRef} onKeyDown={onKeyDown}>
        {items.map((it, idx) => {
          if (it === "separator") return <div key={`sep${idx}`} className="pl-menu-sep" role="separator" />;
          if ("heading" in it)
            return (
              <div key={`h${idx}`} className="pl-menu-heading">
                {it.heading}
              </div>
            );
          return (
            <button
              key={it.id}
              type="button"
              role={it.checked !== undefined ? (it.checkbox ? "menuitemcheckbox" : "menuitemradio") : "menuitem"}
              aria-checked={it.checked}
              disabled={it.disabled}
              className={`pl-menu-item${it.danger ? " is-danger" : ""}`}
              onClick={() => {
                onClose();
                it.onSelect?.();
              }}
            >
              {hasChecks && (
                <span className="pl-menu-check">{it.checked ? <IconCheck size={14} aria-hidden /> : null}</span>
              )}
              {it.icon && <span className="pl-menu-icon">{it.icon}</span>}
              <span className="pl-menu-label">{it.label}</span>
              {it.hint && <span className="pl-menu-hint">{it.hint}</span>}
            </button>
          );
        })}
      </div>
    </Popover>
  );
}
