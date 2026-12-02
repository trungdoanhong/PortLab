// Minimal modal dialog used by panels, settings and the templates gallery.
import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { IconX } from "@tabler/icons-react";
import { useT } from "../../i18n";
import "./ui.css";

export interface DialogProps {
  open: boolean;
  title: ReactNode;
  onClose(): void;
  children: ReactNode;
  footer?: ReactNode;
  /** CSS width, default 460px (clamped to the viewport). */
  width?: number;
  className?: string;
}

export function Dialog({ open, title, onClose, children, footer, width = 460, className }: DialogProps) {
  const t = useT();
  const boxRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    if (!open) return;
    const prev = document.activeElement as HTMLElement | null;
    const box = boxRef.current;
    const first = box?.querySelector<HTMLElement>("[data-autofocus], input, textarea, select, button:not(.pp-dialog-x)");
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        e.preventDefault();
        closeRef.current();
      } else if (e.key === "Tab" && box) {
        const items = Array.from(
          box.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href], [tabindex]:not([tabindex='-1'])"),
        ).filter((el) => !el.hasAttribute("disabled"));
        if (items.length === 0) return;
        const firstEl = items[0];
        const lastEl = items[items.length - 1];
        if (e.shiftKey && document.activeElement === firstEl) {
          e.preventDefault();
          lastEl.focus();
        } else if (!e.shiftKey && document.activeElement === lastEl) {
          e.preventDefault();
          firstEl.focus();
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      prev?.focus?.();
    };
  }, [open]);

  if (!open) return null;
  return createPortal(
    <div
      className="pp-dialog-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={boxRef}
        className={`pp-dialog ${className ?? ""}`}
        style={{ width: `min(${width}px, calc(100vw - 32px))` }}
        role="dialog"
        aria-modal="true"
      >
        <div className="pp-dialog-head">
          <div className="pp-dialog-title">{title}</div>
          <button className="pp-icon-btn pp-dialog-x" onClick={onClose} aria-label={t("pc.close")} title={t("pc.close")}>
            <IconX size={15} />
          </button>
        </div>
        <div className="pp-dialog-body">{children}</div>
        {footer && <div className="pp-dialog-foot">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
}
