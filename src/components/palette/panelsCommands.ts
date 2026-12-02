// Palette commands owned by ui-panels: panels, workspace, settings.
// Ids used by other modules: workspace.open / save / saveAs / new / templates,
// decoder.open, settings.open.
import { t } from "../../i18n";
import { useApp } from "../../store/app";
import { shortcut } from "../common/controls";
import { hasActiveSession, openPanel, openPanelLibrary, resetPanels } from "../../panels/host";
import { listPanels, panelCommandId } from "../../panels/registry";
import {
  exportWorkspace,
  importWorkspace,
  newWorkspace,
  openRecentWorkspace,
  openWorkspace,
  saveWorkspace,
  saveWorkspaceAs,
} from "../../workspace/files";
import { openTemplatesDialog } from "../../workspace/TemplatesDialog";
import { openSettings } from "../settings/SettingsDialog";
import { registerCommands, type PaletteCommand } from "./registry";

export function registerPanelsCommands(): () => void {
  const gPanels = t("palette.group.panels");
  const gWs = t("palette.group.workspace");
  const gApp = t("palette.group.app");

  const panelCmds: PaletteCommand[] = listPanels().map((def) => ({
    id: panelCommandId(def),
    title: t("palette.addPanel", { name: t(def.titleKey) }),
    group: gPanels,
    keywords: [def.id, t(def.descKey), "panel", "bang", "them", ...(def.keywords ?? [])],
    when: () => {
      if (!hasActiveSession()) return false;
      const s = useApp.getState();
      const info = s.sessions[s.activeSessionId!]?.info;
      return !def.available || !info || def.available(info);
    },
    run: () => {
      openPanel(def.id);
    },
  }));

  const cmds: PaletteCommand[] = [
    ...panelCmds,
    {
      id: "panels.library",
      title: t("palette.panelLibrary"),
      group: gPanels,
      keywords: ["panel", "add", "them bang", "library"],
      when: hasActiveSession,
      run: () => {
        openPanelLibrary();
      },
    },
    {
      id: "panels.reset",
      title: t("palette.resetPanels"),
      group: gPanels,
      keywords: ["layout", "reset", "close all", "bo cuc", "dong"],
      when: hasActiveSession,
      run: () => {
        resetPanels();
      },
    },
    {
      id: "workspace.new",
      title: t("palette.ws.new"),
      group: gWs,
      keywords: ["workspace", "new", "moi", "tao"],
      run: () => newWorkspace(),
    },
    {
      id: "workspace.open",
      title: t("palette.ws.open"),
      group: gWs,
      shortcut: shortcut("O"),
      keywords: ["workspace", "open", "mo", "file", "portlab.json"],
      run: () => openWorkspace(),
    },
    {
      id: "workspace.openRecent",
      title: t("palette.ws.openRecent"),
      group: gWs,
      keywords: ["workspace", "recent", "gan day", "last"],
      when: () => !!useApp.getState().settings?.lastWorkspace,
      run: () => openRecentWorkspace(),
    },
    {
      id: "workspace.save",
      title: t("palette.ws.save"),
      group: gWs,
      shortcut: shortcut("S"),
      keywords: ["workspace", "save", "luu"],
      run: async () => {
        await saveWorkspace();
      },
    },
    {
      id: "workspace.saveAs",
      title: t("palette.ws.saveAs"),
      group: gWs,
      shortcut: shortcut("S", true),
      keywords: ["workspace", "save as", "luu thanh"],
      run: async () => {
        await saveWorkspaceAs();
      },
    },
    {
      id: "workspace.templates",
      title: t("palette.ws.templates"),
      group: gWs,
      keywords: ["template", "mau", "gallery", "modbus", "nmea", "at", "iot"],
      run: () => openTemplatesDialog(),
    },
    {
      id: "workspace.export",
      title: t("palette.ws.export"),
      group: gWs,
      keywords: ["workspace", "export", "xuat", "copy", "sao chep"],
      run: () => exportWorkspace(),
    },
    {
      id: "workspace.import",
      title: t("palette.ws.import"),
      group: gWs,
      keywords: ["workspace", "import", "nhap", "merge", "gop"],
      run: () => importWorkspace(),
    },
    {
      id: "settings.open",
      title: t("palette.settings"),
      group: gApp,
      shortcut: shortcut(","),
      keywords: ["settings", "preferences", "cai dat", "tuy chon", "theme", "giao dien", "language", "ngon ngu"],
      run: () => openSettings(),
    },
    {
      id: "settings.plugins",
      title: t("palette.plugins"),
      group: gApp,
      keywords: ["plugin", "reload", "tai lai", "thu muc"],
      run: () => openSettings("plugins"),
    },
    {
      id: "app.checkUpdates",
      title: t("palette.checkUpdates"),
      group: gApp,
      keywords: ["update", "cap nhat", "version", "phien ban"],
      run: () => openSettings("updates"),
    },
    {
      id: "app.about",
      title: t("palette.about"),
      group: gApp,
      keywords: ["about", "gioi thieu", "version", "license", "github"],
      run: () => openSettings("about"),
    },
  ];
  return registerCommands(cmds);
}
