// Command registry for the Ctrl/Cmd+K palette. Any module registers commands;
// ui-panels owns the palette UI (CommandPalette.tsx) and global shortcut handling.

import { create } from "zustand";

export interface PaletteCommand {
  id: string;
  /** Already translated title. */
  title: string;
  /** Group heading, translated: "Kết nối", "Hiển thị", "Bảng"... */
  group: string;
  keywords?: string[];
  /** Display hint, e.g. "⌘E". Global key handling is separate. */
  shortcut?: string;
  /** Hidden when returns false (e.g. needs an active session). */
  when?: () => boolean;
  run: () => void | Promise<void>;
}

interface RegistryState {
  commands: Record<string, PaletteCommand>;
  open: boolean;
  setOpen(open: boolean): void;
}

export const usePalette = create<RegistryState>()((set) => ({
  commands: {},
  open: false,
  setOpen: (open) => set({ open }),
}));

/** Register (or replace by id). Returns an unregister function. */
export function registerCommands(cmds: PaletteCommand[]): () => void {
  usePalette.setState((s) => {
    const next = { ...s.commands };
    for (const c of cmds) next[c.id] = c;
    return { commands: next };
  });
  return () =>
    usePalette.setState((s) => {
      const next = { ...s.commands };
      for (const c of cmds) delete next[c.id];
      return { commands: next };
    });
}
