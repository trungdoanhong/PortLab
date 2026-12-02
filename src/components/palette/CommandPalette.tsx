// OWNER: ui-panels. Ctrl/Cmd+K palette over usePalette().commands.
// Also hosts the app-wide overlays owned by ui-panels (settings, templates gallery,
// update notice) and their global shortcuts (Ctrl/Cmd+K, Ctrl/Cmd+, , F1–F12).
import { useEffect, useMemo, useRef, useState } from "react";
import { Command } from "cmdk";
import { IconCommand, IconSearch } from "@tabler/icons-react";
import { isTauri } from "../../api";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { installMacroKeys } from "../../panels/macro/macroRun";
import { usePanelRegistry } from "../../panels/registry";
import { TemplatesDialog } from "../../workspace/TemplatesDialog";
import { openSettings, SettingsDialog } from "../settings/SettingsDialog";
import { UpdateNotice } from "../settings/updater";
import { isMac } from "../common/controls";
import { filterAndRank } from "./match";
import { registerPanelsCommands } from "./panelsCommands";
import { usePalette, type PaletteCommand } from "./registry";
import "../../panels/ui/ui.css";
import "./palette.css";

function isMod(e: KeyboardEvent) {
  return isMac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

function useGlobalShortcuts() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.altKey) return;
      if (!isMod(e)) return;
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      const palette = usePalette.getState();
      if (key === "k" && !e.shiftKey) {
        e.preventDefault();
        palette.setOpen(!palette.open);
      } else if (key === "," && !e.shiftKey) {
        e.preventDefault();
        palette.setOpen(false);
        openSettings();
      } else if ((key === "s" || key === "o") && !palette.open) {
        // ui-core's handler normally runs these first (it checks defaultPrevented too).
        const id = key === "o" ? (e.shiftKey ? null : "workspace.open") : e.shiftKey ? "workspace.saveAs" : "workspace.save";
        const cmd = id ? palette.commands[id] : undefined;
        if (cmd) {
          e.preventDefault();
          void cmd.run();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    const offMacros = installMacroKeys();

    let unlisten: (() => void)[] = [];
    let cancelled = false;
    if (isTauri) {
      import("@tauri-apps/api/event")
        .then(async ({ listen }) => {
          const offs = await Promise.all([
            listen("menu://palette", () => usePalette.getState().setOpen(true)),
            listen("menu://settings", () => openSettings()),
          ]);
          if (cancelled) offs.forEach((f) => f());
          else unlisten = offs;
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
      window.removeEventListener("keydown", onKey);
      offMacros();
      unlisten.forEach((f) => f());
    };
  }, []);
}

function usePanelsCommands() {
  const lang = useApp((s) => s.settings?.language ?? "en");
  const defs = usePanelRegistry((s) => s.defs);
  useEffect(() => registerPanelsCommands(), [lang, defs]);
}

export function CommandPalette() {
  useGlobalShortcuts();
  usePanelsCommands();
  return (
    <>
      <PaletteOverlay />
      <SettingsDialog />
      <TemplatesDialog />
      <UpdateNotice />
    </>
  );
}

function PaletteOverlay() {
  const t = useT();
  const open = usePalette((s) => s.open);
  const setOpen = usePalette((s) => s.setOpen);
  const commands = usePalette((s) => s.commands);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const restoreFocus = useRef<HTMLElement | null>(null);

  // Snapshot visible commands when opening (when() is evaluated against current state).
  const visible = useMemo(() => {
    if (!open) return [];
    return Object.values(commands).filter((c) => {
      try {
        return !c.when || c.when();
      } catch {
        return false;
      }
    });
  }, [open, commands]);

  const ranked = useMemo(() => filterAndRank(visible, query), [visible, query]);

  // Group: with a query, keep rank order but cluster by first appearance of the group.
  const groups = useMemo(() => {
    const map = new Map<string, PaletteCommand[]>();
    for (const c of ranked) {
      const list = map.get(c.group) ?? [];
      list.push(c);
      map.set(c.group, list);
    }
    return [...map.entries()];
  }, [ranked]);

  useEffect(() => {
    if (open) {
      restoreFocus.current = document.activeElement as HTMLElement | null;
      inputRef.current?.focus();
    } else {
      setQuery("");
      restoreFocus.current?.focus?.();
    }
  }, [open]);

  useEffect(() => {
    setSelected(ranked[0]?.id ?? "");
  }, [ranked]);

  if (!open) return null;

  const run = (c: PaletteCommand) => {
    setOpen(false);
    // Let the palette close (and focus return) before the command opens its own UI.
    window.setTimeout(() => {
      Promise.resolve()
        .then(() => c.run())
        .catch((e) => console.error("[palette] command failed", c.id, e));
    }, 0);
  };

  return (
    <div
      className="pp-palette-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setOpen(false);
      }}
    >
      <Command
        className="pp-palette"
        label={t("palette.label")}
        shouldFilter={false}
        loop
        value={selected}
        onValueChange={setSelected}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            setOpen(false);
          }
        }}
      >
        <div className="pp-palette-input">
          <IconSearch size={16} />
          <Command.Input ref={inputRef} autoFocus value={query} onValueChange={setQuery} placeholder={t("palette.placeholder")} />
          <span className="pp-kbd">Esc</span>
        </div>
        <Command.List className="pp-palette-list">
          <Command.Empty className="pp-palette-empty">{t("palette.empty")}</Command.Empty>
          {groups.map(([group, items]) => (
            <Command.Group key={group} heading={group} className="pp-palette-group">
              {items.map((c) => (
                <Command.Item key={c.id} value={c.id} onSelect={() => run(c)} className="pp-palette-item">
                  <span className="pp-palette-title">{c.title}</span>
                  {c.shortcut && <span className="pp-kbd">{c.shortcut}</span>}
                </Command.Item>
              ))}
            </Command.Group>
          ))}
        </Command.List>
        <div className="pp-palette-foot">
          <IconCommand size={12} />
          <span>{t("palette.footer")}</span>
        </div>
      </Command>
    </div>
  );
}
