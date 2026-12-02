// First screen: pick a device (or a network endpoint) and connect.
import { IconEye, IconFolderOpen, IconLayoutGrid, IconPlug, IconShare, IconWorld } from "@tabler/icons-react";
import { useT } from "../../i18n";
import { runCommand } from "../../lib/palette";
import { Segmented } from "../../components/common/controls";
import { SerialPanel } from "./SerialPanel";
import { NetworkPanel } from "./NetworkPanel";
import { MonitorPanel } from "./MonitorPanel";
import { SharePanel } from "./SharePanel";
import { useStart, type StartTab } from "./startStore";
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
          <p className="start-sub">
            {tab === "serial"
              ? t("start.subtitle")
              : tab === "network"
                ? t("start.subtitleNet")
                : tab === "monitor"
                  ? t("mon.subtitle")
                  : t("share.subtitle")}
          </p>
        </header>

        <Segmented<StartTab>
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
            {
              value: "monitor",
              label: (
                <>
                  <IconEye size={15} aria-hidden />
                  {t("mon.tab")}
                </>
              ),
              title: t("mon.tabTitle"),
            },
            {
              value: "share",
              label: (
                <>
                  <IconShare size={15} aria-hidden />
                  {t("share.tab")}
                </>
              ),
              title: t("share.tabTitle"),
            },
          ]}
        />

        {tab === "serial" ? (
          <SerialPanel />
        ) : tab === "network" ? (
          <NetworkPanel />
        ) : tab === "monitor" ? (
          <MonitorPanel />
        ) : (
          <SharePanel />
        )}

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
