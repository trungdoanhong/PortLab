// "+ Thêm bảng" popover: every registered panel with icon, name and one-line description.
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { IconCheck } from "@tabler/icons-react";
import { useT } from "../i18n";
import { useApp } from "../store/app";
import { usePanelRegistry } from "./registry";

export interface PanelLibraryProps {
  sessionId: number;
  openIds: string[];
  anchorRef: RefObject<HTMLElement | null>;
  onPick(id: string): void;
  onClose(): void;
}

export function PanelLibrary({ sessionId, openIds, anchorRef, onPick, onClose }: PanelLibraryProps) {
  const t = useT();
  const defs = usePanelRegistry((s) => s.defs);
  const info = useApp((s) => s.sessions[sessionId]?.info);
  const items = useMemo(() => defs.filter((d) => !info || !d.available || d.available(info)), [defs, info]);
  const [focus, setFocus] = useState(0);
  const boxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (boxRef.current?.contains(target) || anchorRef.current?.contains(target)) return;
      onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    boxRef.current?.querySelector<HTMLElement>("button")?.focus();
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [anchorRef, onClose]);

  const move = (delta: number) => {
    const next = (focus + delta + items.length) % items.length;
    setFocus(next);
    boxRef.current?.querySelectorAll<HTMLElement>(".pp-lib-item")[next]?.focus();
  };

  return (
    <div
      ref={boxRef}
      className="pp-lib"
      role="menu"
      aria-label={t("panels.library.title")}
      onKeyDown={(e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          move(1);
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          move(-1);
        }
      }}
    >
      <div className="pp-lib-head">{t("panels.library.title")}</div>
      <div className="pp-lib-list">
        {items.map((d, i) => {
          const Icon = d.icon;
          const isOpen = openIds.includes(d.id);
          return (
            <button
              key={d.id}
              role="menuitem"
              className={`pp-lib-item ${isOpen ? "is-open" : ""}`}
              onFocus={() => setFocus(i)}
              onClick={() => onPick(d.id)}
            >
              <span className="pp-lib-icon">
                <Icon size={17} stroke={1.7} />
              </span>
              <span className="pp-lib-text">
                <span className="pp-lib-name">{t(d.titleKey)}</span>
                <span className="pp-lib-desc">{t(d.descKey)}</span>
              </span>
              {isOpen && (
                <span className="pp-lib-open" title={t("panels.library.opened")}>
                  <IconCheck size={14} />
                </span>
              )}
            </button>
          );
        })}
      </div>
      <div className="pp-lib-foot">{t("panels.library.hint")}</div>
    </div>
  );
}
