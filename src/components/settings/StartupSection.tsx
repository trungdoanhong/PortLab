// Settings → Startup: sessions PortLab opens by itself when it starts (shares, monitors, any
// session). Toggle or remove them here; add them from a session's ⋯ menu or the Share tab.
import { useEffect } from "react";
import { IconPower, IconTrash } from "@tabler/icons-react";
import type { StartupSession } from "../../api";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { loadStartup, removeStartup, setStartupEnabled, useStartup } from "../../store/startup";
import { transportLabel } from "../../store/sessions";
import { Empty, Switch } from "../../panels/ui/controls";

function entryName(e: StartupSession): string {
  return e.config.name?.trim() || transportLabel(e.config.transport);
}

export function StartupSection() {
  const t = useT();
  const entries = useStartup((s) => s.entries);
  const loaded = useStartup((s) => s.loaded);
  const error = useStartup((s) => s.error);
  const sessions = useApp((s) => s.sessions);

  useEffect(() => {
    void loadStartup();
  }, []);

  const openNow = (id: string) =>
    Object.values(sessions).some(
      (s) => s.info.startupId === id && s.info.state !== "closed" && s.info.state !== "error",
    );

  return (
    <>
      <h3 className="pp-settings-h">{t("startup.nav")}</h3>
      <p className="pp-settings-p">{t("startup.intro")}</p>
      {error && <div className="pp-settings-err">{t("startup.loadError", { error })}</div>}
      {!loaded ? (
        <div className="pp-muted">{t("pc.loading")}</div>
      ) : entries.length === 0 ? (
        <div className="pp-settings-empty pp-startup-empty">
          <Empty icon={<IconPower size={22} />} title={t("startup.empty.title")} hint={t("startup.empty.hint")} />
        </div>
      ) : (
        <ul className="pp-startup-list">
          {entries.map((e) => {
            const name = entryName(e);
            const on = e.enabled !== false;
            return (
              <li key={e.id} className={`pp-startup-item${on ? "" : " is-off"}`}>
                <div className="pp-startup-text">
                  <div className="pp-startup-name">
                    <span>{name}</span>
                    {!on && <span className="pp-badge">{t("startup.disabled")}</span>}
                    {openNow(e.id) && <span className="pp-badge pp-badge-ok">{t("startup.openNow")}</span>}
                  </div>
                  <div className="pp-startup-meta">
                    <span>{t(`workspace.transport.${e.config.transport.type}`)}</span>
                    {transportLabel(e.config.transport) !== name && (
                      <>
                        <span aria-hidden>·</span>
                        <span className="pp-startup-target">{transportLabel(e.config.transport)}</span>
                      </>
                    )}
                  </div>
                </div>
                <Switch
                  checked={on}
                  title={t("startup.toggle", { name })}
                  label={<span className="visually-hidden">{t("startup.toggle", { name })}</span>}
                  onChange={(v) => void setStartupEnabled(e.id, v)}
                />
                <button
                  type="button"
                  className="pp-icon-btn pp-icon-btn-danger"
                  aria-label={t("startup.remove", { name })}
                  title={t("startup.remove", { name })}
                  onClick={() => void removeStartup(e.id)}
                >
                  <IconTrash size={14} />
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}
