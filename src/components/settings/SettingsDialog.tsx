// Settings dialog: appearance, log defaults, startup sessions, updates, plugins, AI control (MCP), about.
import { useEffect, useState, type ReactNode } from "react";
import { create } from "zustand";
import {
  IconAdjustments,
  IconAlertTriangle,
  IconBrandGithub,
  IconDownload,
  IconFolderOpen,
  IconInfoCircle,
  IconPower,
  IconPuzzle,
  IconRefresh,
  IconSparkles,
  IconTerminal2,
} from "@tabler/icons-react";
import { api, isTauri, type AppInfo, type AppSettings, type Framing, type PluginInfo, type TimestampMode, type ViewMode } from "../../api";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { FramingEditor } from "../common/FramingEditor";
import { Dialog } from "../../panels/ui/Dialog";
import { Segmented, Select, Switch, type SelectOption } from "../../panels/ui/controls";
import { errorText } from "../../panels/ui/errors";
import { notify } from "../../panels/ui/notice";
import { checkForUpdate, installUpdate, type CheckResult } from "./updater";
import { McpSettingsSection } from "../mcp/McpSettings";
import { StartupSection } from "./StartupSection";
import "../../panels/ui/ui.css";
import "./settings.css";

export const REPO_URL = "https://github.com/trungdoanhong/PortLab";

type Section = "general" | "log" | "startup" | "updates" | "plugins" | "mcp" | "about";

export const useSettingsDialog = create<{ open: boolean; section: Section; setOpen(v: boolean, section?: Section): void }>()((set) => ({
  open: false,
  section: "general",
  setOpen: (open, section) => set((s) => ({ open, section: section ?? s.section })),
}));

export function openSettings(section?: Section) {
  useSettingsDialog.getState().setOpen(true, section);
}

async function openExternal(url: string) {
  if (isTauri) {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
      return;
    } catch {
      /* fall back */
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

export function SettingsDialog() {
  const t = useT();
  const open = useSettingsDialog((s) => s.open);
  const section = useSettingsDialog((s) => s.section);
  const setOpen = useSettingsDialog((s) => s.setOpen);
  const nav: { id: Section; label: string; icon: ReactNode }[] = [
    { id: "general", label: t("settings.nav.general"), icon: <IconAdjustments size={15} /> },
    { id: "log", label: t("settings.nav.log"), icon: <IconTerminal2 size={15} /> },
    { id: "startup", label: t("startup.nav"), icon: <IconPower size={15} /> },
    { id: "updates", label: t("settings.nav.updates"), icon: <IconDownload size={15} /> },
    { id: "plugins", label: t("settings.nav.plugins"), icon: <IconPuzzle size={15} /> },
    { id: "mcp", label: t("settings.nav.mcp"), icon: <IconSparkles size={15} /> },
    { id: "about", label: t("settings.nav.about"), icon: <IconInfoCircle size={15} /> },
  ];
  return (
    <Dialog open={open} onClose={() => setOpen(false)} title={t("settings.title")} width={680} className="pp-settings">
      <div className="pp-settings-layout">
        <nav className="pp-settings-nav" aria-label={t("settings.title")}>
          {nav.map((n) => (
            <button key={n.id} className={section === n.id ? "is-on" : ""} onClick={() => setOpen(true, n.id)} aria-current={section === n.id}>
              {n.icon}
              <span>{n.label}</span>
            </button>
          ))}
        </nav>
        <div className="pp-settings-page">
          {section === "general" && <GeneralSection />}
          {section === "log" && <LogSection />}
          {section === "startup" && <StartupSection />}
          {section === "updates" && <UpdatesSection />}
          {section === "plugins" && <PluginsSection />}
          {section === "mcp" && <McpSettingsSection />}
          {section === "about" && <AboutSection />}
        </div>
      </div>
    </Dialog>
  );
}

function useSettingsUpdate() {
  const settings = useApp((s) => s.settings);
  const updateSettings = useApp((s) => s.updateSettings);
  const [error, setError] = useState<string | null>(null);
  const update = (patch: Partial<AppSettings>) => {
    setError(null);
    updateSettings(patch).catch((e) => setError(errorText(e)));
  };
  return { settings, update, error };
}

function SaveError({ error }: { error: string | null }) {
  const t = useT();
  if (!error) return null;
  return (
    <div className="pp-settings-err">
      <IconAlertTriangle size={14} /> {t("settings.saveError", { error })}
    </div>
  );
}

function Row({ label, hint, children }: { label: ReactNode; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="pp-settings-row">
      <div className="pp-settings-row-text">
        <div className="pp-settings-row-label">{label}</div>
        {hint && <div className="pp-settings-row-hint">{hint}</div>}
      </div>
      <div className="pp-settings-row-ctl">{children}</div>
    </div>
  );
}

function GeneralSection() {
  const t = useT();
  const { settings, update, error } = useSettingsUpdate();
  if (!settings) return <div className="pp-muted">{t("pc.loading")}</div>;
  const fontOptions: SelectOption[] = [11, 12, 13, 14, 15, 16, 18].map((n) => ({ value: String(n), label: `${n} px` }));
  return (
    <>
      <h3 className="pp-settings-h">{t("settings.nav.general")}</h3>
      <Row label={t("settings.theme")}>
        <Segmented
          value={settings.theme}
          options={[
            { value: "system", label: t("settings.theme.system") },
            { value: "light", label: t("settings.theme.light") },
            { value: "dark", label: t("settings.theme.dark") },
          ]}
          onChange={(theme) => update({ theme })}
        />
      </Row>
      <Row label={t("settings.language")}>
        <Segmented
          value={settings.language}
          options={[
            { value: "en", label: "English" },
            { value: "vi", label: "Tiếng Việt" },
          ]}
          onChange={(language) => update({ language })}
        />
      </Row>
      <Row label={t("settings.fontSize")} hint={t("settings.fontSize.hint")}>
        <Select value={String(settings.fontSize)} options={fontOptions} onChange={(v) => update({ fontSize: Number(v) })} />
      </Row>
      <SaveError error={error} />
    </>
  );
}

function LogSection() {
  const t = useT();
  const { settings, update, error } = useSettingsUpdate();
  if (!settings) return <div className="pp-muted">{t("pc.loading")}</div>;
  const maxOptions: SelectOption[] = [10_000, 50_000, 100_000, 250_000, 500_000, 1_000_000].map((n) => ({
    value: String(n),
    label: t("settings.lines", { n: n.toLocaleString("en-US").replace(/,/g, ".") }),
  }));
  if (!maxOptions.some((o) => o.value === String(settings.maxLogFrames)))
    maxOptions.unshift({ value: String(settings.maxLogFrames), label: t("settings.lines", { n: settings.maxLogFrames }) });
  const view = settings.defaultView;
  return (
    <>
      <h3 className="pp-settings-h">{t("settings.nav.log")}</h3>
      <Row label={t("settings.maxLines")} hint={t("settings.maxLines.hint")}>
        <Select value={String(settings.maxLogFrames)} options={maxOptions} onChange={(v) => update({ maxLogFrames: Number(v) })} />
      </Row>
      <Row label={t("settings.viewMode")} hint={t("settings.viewMode.hint")}>
        <Segmented<ViewMode>
          value={view.mode ?? "text"}
          options={[
            { value: "text", label: t("settings.view.text") },
            { value: "ascii", label: t("settings.view.ascii") },
            { value: "hex", label: "Hex" },
            { value: "both", label: t("settings.view.both") },
          ]}
          onChange={(mode) => update({ defaultView: { ...view, mode } })}
        />
      </Row>
      <Row label={t("settings.timestamps")}>
        <Select<TimestampMode>
          value={view.timestamps ?? "absolute"}
          options={[
            { value: "absolute", label: t("settings.ts.absolute") },
            { value: "delta", label: t("settings.ts.delta") },
            { value: "off", label: t("settings.ts.off") },
          ]}
          onChange={(timestamps) => update({ defaultView: { ...view, timestamps } })}
        />
      </Row>
      <div className="pp-settings-block">
        <div className="pp-settings-row-label">{t("settings.framing")}</div>
        <div className="pp-settings-row-hint">{t("settings.framing.hint")}</div>
        <div className="pp-settings-framing">
          <FramingEditor value={settings.defaultFraming} onChange={(defaultFraming: Framing) => update({ defaultFraming })} />
        </div>
      </div>
      <SaveError error={error} />
    </>
  );
}

function UpdatesSection() {
  const t = useT();
  const { settings, update, error } = useSettingsUpdate();
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<CheckResult | null>(null);
  const [installing, setInstalling] = useState(false);
  const [pct, setPct] = useState<number | null>(null);
  if (!settings) return <div className="pp-muted">{t("pc.loading")}</div>;

  const check = async () => {
    setChecking(true);
    setResult(null);
    setResult(await checkForUpdate());
    setChecking(false);
  };
  const install = async () => {
    setInstalling(true);
    try {
      await installUpdate(setPct);
    } catch (e) {
      setResult({ kind: "error", message: errorText(e) });
      setInstalling(false);
    }
  };

  return (
    <>
      <h3 className="pp-settings-h">{t("settings.nav.updates")}</h3>
      <Row label={t("settings.autoCheck")} hint={t("settings.autoCheck.hint")}>
        <Switch checked={settings.checkUpdates} onChange={(checkUpdates) => update({ checkUpdates })} />
      </Row>
      <div className="pp-settings-update">
        <button className="pp-btn" onClick={() => void check()} disabled={checking || installing}>
          <IconRefresh size={14} className={checking ? "pp-spin" : ""} /> {t("settings.checkNow")}
        </button>
        <div className="pp-settings-update-msg">
          {result?.kind === "unavailable" && <span className="pp-muted">{t("settings.update.unavailable")}</span>}
          {result?.kind === "upToDate" && <span className="pp-ok">{t("settings.update.upToDate")}</span>}
          {result?.kind === "error" && <span className="pp-err">{t("settings.update.error", { error: result.message })}</span>}
          {result?.kind === "available" && (
            <div className="pp-settings-update-avail">
              <span>{t("update.available", { version: result.version })}</span>
              <button className="pp-btn pp-btn-primary pp-btn-sm" disabled={installing} onClick={() => void install()}>
                {installing ? (pct != null ? t("update.downloadingPct", { pct }) : t("update.downloading")) : t("update.install")}
              </button>
            </div>
          )}
        </div>
      </div>
      {result?.kind === "available" && result.notes && <pre className="pp-settings-notes">{result.notes}</pre>}
      <SaveError error={error} />
    </>
  );
}

function PluginsSection() {
  const t = useT();
  const [plugins, setPlugins] = useState<PluginInfo[] | null>(null);
  const [dir, setDir] = useState<string>("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.listPlugins().then(setPlugins).catch((e) => (setPlugins([]), setError(errorText(e))));
    api.pluginsDir().then(setDir).catch(() => {});
  }, []);

  const reload = async () => {
    setBusy(true);
    setError(null);
    try {
      const list = await api.reloadPlugins();
      setPlugins(list);
      notify("success", t("settings.plugins.reloaded", { n: list.length }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const openDir = async () => {
    const path = dir || (await api.pluginsDir().catch(() => ""));
    if (!path) return;
    if (!isTauri) {
      notify("info", t("settings.plugins.dirInfo", { path }));
      return;
    }
    try {
      const { openPath } = await import("@tauri-apps/plugin-opener");
      await openPath(path);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <>
      <h3 className="pp-settings-h">{t("settings.nav.plugins")}</h3>
      <p className="pp-settings-p">{t("settings.plugins.intro")}</p>
      <div className="pp-settings-actions">
        <button className="pp-btn" onClick={() => void openDir()}>
          <IconFolderOpen size={14} /> {t("settings.plugins.openDir")}
        </button>
        <button className="pp-btn" onClick={() => void reload()} disabled={busy}>
          <IconRefresh size={14} className={busy ? "pp-spin" : ""} /> {t("settings.plugins.reload")}
        </button>
      </div>
      {dir && (
        <div className="pp-settings-path" title={dir}>
          {dir}
        </div>
      )}
      {error && <div className="pp-settings-err">{error}</div>}
      {plugins === null ? (
        <div className="pp-muted">{t("pc.loading")}</div>
      ) : plugins.length === 0 ? (
        <div className="pp-settings-empty">{t("settings.plugins.none")}</div>
      ) : (
        <div className="pp-settings-plugins">
          {plugins.map((p) => (
            <div key={p.id} className={`pp-settings-plugin ${p.error ? "is-err" : ""}`}>
              <div className="pp-settings-plugin-head">
                <IconPuzzle size={15} />
                <span className="pp-settings-plugin-name">{p.name}</span>
                <span className="pp-muted">v{p.version}</span>
                {p.error ? <span className="pp-badge pp-badge-err">{t("settings.plugins.error")}</span> : <span className="pp-badge pp-badge-ok">{t("settings.plugins.ok")}</span>}
              </div>
              {p.description && <div className="pp-settings-plugin-desc">{p.description}</div>}
              {p.error ? (
                <div className="pp-settings-plugin-err">{p.error}</div>
              ) : (
                <div className="pp-settings-plugin-meta">
                  {t("settings.plugins.contents", { d: p.decoders.length, tp: p.templates.length, s: p.scripts.length })}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </>
  );
}

function AboutSection() {
  const t = useT();
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => {
    api.appInfo().then(setInfo).catch(() => {});
  }, []);
  return (
    <>
      <div className="pp-settings-about">
        <div className="pp-settings-logo" aria-hidden>
          <IconTerminal2 size={26} />
        </div>
        <div>
          <div className="pp-settings-app">PortLab</div>
          <div className="pp-muted">{t("settings.about.version", { v: info?.version ?? "…" })}</div>
        </div>
      </div>
      <p className="pp-settings-p">{t("settings.about.tagline")}</p>
      <dl className="pp-settings-dl">
        <dt>{t("settings.about.license")}</dt>
        <dd>MIT</dd>
        {info && (
          <>
            <dt>{t("settings.about.platform")}</dt>
            <dd>
              {info.os} · {info.arch}
            </dd>
            <dt>{t("settings.about.data")}</dt>
            <dd className="pp-settings-path-inline" title={info.dataDir}>
              {info.dataDir}
            </dd>
          </>
        )}
      </dl>
      <div className="pp-settings-actions">
        <button className="pp-btn" onClick={() => void openExternal(REPO_URL)}>
          <IconBrandGithub size={14} /> GitHub
        </button>
        <button className="pp-btn" onClick={() => void openExternal(`${REPO_URL}/issues`)}>
          {t("settings.about.report")}
        </button>
      </div>
    </>
  );
}
