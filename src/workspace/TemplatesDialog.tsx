// Templates gallery: built-in + plugin templates from api.listTemplates().
import { useEffect, useState } from "react";
import { create } from "zustand";
import { IconLayoutGrid, IconPuzzle, IconRefresh, IconTemplate } from "@tabler/icons-react";
import { api, type TemplateInfo } from "../api";
import { getLanguage, useT } from "../i18n";
import { Dialog } from "../panels/ui/Dialog";
import { Empty } from "../panels/ui/controls";
import { errorText } from "../panels/ui/errors";
import { notify } from "../panels/ui/notice";
import { normalizeStored } from "../panels/layout";
import { getPanelDef } from "../panels/registry";
import { applyWorkspace, confirmDiscard } from "./files";
import "./workspace.css";

export const useTemplatesDialog = create<{ open: boolean; setOpen(v: boolean): void }>()((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
}));

export function openTemplatesDialog() {
  useTemplatesDialog.getState().setOpen(true);
}

function templatePanels(tpl: TemplateInfo): string[] {
  const stored = normalizeStored(tpl.workspace.layout);
  const ids = new Set<string>(stored.panels ?? []);
  for (const e of Object.values(stored.sessions)) {
    const p = (e as { panels: unknown }).panels;
    const list = Array.isArray(p) ? (p as string[]) : Object.keys((p as object) ?? {});
    list.forEach((id) => ids.add(id));
  }
  ids.delete("terminal");
  return [...ids].filter((id) => getPanelDef(id));
}

/** Built-in templates ship Vietnamese text; English comes from panels.ts by id. */
export function templateText(tpl: TemplateInfo, field: "name" | "desc", t: (k: string) => string): string {
  const raw = field === "name" ? tpl.name : tpl.description;
  if (getLanguage() !== "en") return raw;
  const key = `tpl.${tpl.id}.${field}`;
  const tr = t(key);
  return tr !== key ? tr : raw;
}

function transportLabel(tpl: TemplateInfo, t: (k: string) => string): string {
  const kinds = [...new Set(tpl.workspace.sessions.map((s) => s.config.transport.type))];
  return kinds.map((k) => t(`workspace.transport.${k}`)).join(" · ");
}

export function TemplatesDialog() {
  const t = useT();
  const open = useTemplatesDialog((s) => s.open);
  const setOpen = useTemplatesDialog((s) => s.setOpen);
  const [items, setItems] = useState<TemplateInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = () => {
    setError(null);
    setItems(null);
    api
      .listTemplates()
      .then(setItems)
      .catch((e) => {
        setItems([]);
        setError(errorText(e));
      });
  };

  useEffect(() => {
    if (open) load();
  }, [open]);

  const use = async (tpl: TemplateInfo) => {
    if (!(await confirmDiscard())) return;
    setBusy(tpl.id);
    try {
      await applyWorkspace({ ...tpl.workspace, name: templateText(tpl, "name", t) }, null, { openSessions: true });
      setOpen(false);
      notify("success", t("templates.applied", { name: templateText(tpl, "name", t) }));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog open={open} onClose={() => setOpen(false)} title={t("templates.title")} width={720} className="pp-tpl-dialog">
      <p className="pp-tpl-intro">{t("templates.intro")}</p>
      {items === null ? (
        <div className="pp-tpl-grid">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="pp-tpl-card is-skeleton" />
          ))}
        </div>
      ) : items.length === 0 ? (
        <Empty
          icon={<IconTemplate size={24} />}
          title={error ? t("templates.error") : t("templates.empty")}
          hint={error ?? t("templates.emptyHint")}
        >
          <button className="pp-btn" onClick={load}>
            <IconRefresh size={14} /> {t("pc.retry")}
          </button>
        </Empty>
      ) : (
        <div className="pp-tpl-grid">
          {items.map((tpl) => {
            const panels = templatePanels(tpl);
            return (
              <div key={tpl.id} className="pp-tpl-card">
                <div className="pp-tpl-card-head">
                  <span className="pp-tpl-icon">
                    <IconLayoutGrid size={16} />
                  </span>
                  <span className="pp-tpl-name">{templateText(tpl, "name", t)}</span>
                  {tpl.source !== "builtin" && (
                    <span className="pp-badge" title={tpl.source}>
                      <IconPuzzle size={11} /> {t("templates.plugin")}
                    </span>
                  )}
                </div>
                <div className="pp-tpl-desc">{templateText(tpl, "desc", t)}</div>
                <div className="pp-tpl-meta">
                  {tpl.workspace.sessions.length > 0 && <span>{transportLabel(tpl, t)}</span>}
                  {tpl.workspace.macros.length > 0 && <span>{t("templates.macros", { n: tpl.workspace.macros.length })}</span>}
                  {tpl.workspace.autoResponses.length > 0 && (
                    <span>{t("templates.rules", { n: tpl.workspace.autoResponses.length })}</span>
                  )}
                  {panels.map((id) => {
                    const def = getPanelDef(id)!;
                    const Icon = def.icon;
                    return (
                      <span key={id} className="pp-tpl-panel" title={t(def.titleKey)}>
                        <Icon size={12} /> {t(def.titleKey)}
                      </span>
                    );
                  })}
                </div>
                <div className="pp-tpl-actions">
                  <button className="pp-btn pp-btn-primary" disabled={busy != null} onClick={() => void use(tpl)}>
                    {busy === tpl.id ? t("templates.applying") : t("templates.use")}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </Dialog>
  );
}
