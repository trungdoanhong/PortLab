// Top-right tools on the start screen when no session is open (the tab bar, which
// normally holds them, is hidden then): AI chip, command palette, settings.
import { IconCommand, IconSettings } from "@tabler/icons-react";
import { useT } from "../../i18n";
import { IconButton, shortcut } from "../../components/common/controls";
import { usePalette } from "../../components/palette/registry";
import { runCommand } from "../../lib/palette";
import { AiChip } from "../../components/mcp/AiChip";

export function StartTools() {
  const t = useT();
  const hasSettings = usePalette((s) => !!s.commands["settings.open"]);
  return (
    <div className="start-tools">
      <AiChip />
      <IconButton
        label={`${t("tabs.palette")} (${shortcut("K")})`}
        size="sm"
        onClick={() => usePalette.getState().setOpen(true)}
      >
        <IconCommand size={15} />
      </IconButton>
      {hasSettings && (
        <IconButton
          label={`${t("tabs.settings")} (${shortcut(",")})`}
          size="sm"
          onClick={() => runCommand("settings.open")}
        >
          <IconSettings size={15} />
        </IconButton>
      )}
    </div>
  );
}
