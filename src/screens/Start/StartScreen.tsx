// First screen: pick a device (or a network endpoint) and connect.
import { IconFolderOpen, IconLayoutGrid, IconPlug, IconWorld } from "@tabler/icons-react";
import { useT } from "../../i18n";
import { runCommand } from "../../lib/palette";
import { Segmented } from "../../components/common/controls";
import { SerialPanel } from "./SerialPanel";
import { NetworkPanel } from "./NetworkPanel";
import { useStart } from "./startStore";
import "./Start.css";

export function StartScreen() {
  const t = useT();
  const tab = useStart((s) => s.tab);
  const set = useStart((s) => s.set);

  return (
    <main className="start" aria-labelledby="start-title">
      <div className="start-inner">
        <header className="start-head">
          <h1 id="start-title" className="start-title">
            {t("start.title")}
          </h1>
          <p className="start-sub">{tab === "serial" ? t("start.subtitle") : t("start.subtitleNet")}</p>
        </header>

        <Segmented<"serial" | "network">
          label={t("start.connectionType")}
          className="start-tabs"
          value={tab}
          onChange={(v) => set({ tab: v, error: null })}
          options={[
            {
              value: "serial",
              label: (
                <>
                  <IconPlug size={15} aria-hidden />
                  {t("start.tab.serial")}
                </>
              ),
            },
            {
              value: "network",
              label: (
                <>
                  <IconWorld size={15} aria-hidden />
                  {t("start.tab.network")}
                </>
              ),
            },
          ]}
        />

        {tab === "serial" ? <SerialPanel /> : <NetworkPanel />}

        <nav className="start-links" aria-label={t("start.more")}>
          <button type="button" className="start-link" onClick={() => runCommand("workspace.open")}>
            <IconFolderOpen size={14} aria-hidden />
            {t("start.openWorkspace")}
          </button>
          <span className="start-links-sep" aria-hidden>
            ·
          </span>
          <button type="button" className="start-link" onClick={() => runCommand("workspace.templates")}>
            <IconLayoutGrid size={14} aria-hidden />
            {t("start.templates")}
          </button>
        </nav>
      </div>
    </main>
  );
}
