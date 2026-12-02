import { useEffect, useRef, useState } from "react";
import { IconFileExport, IconFileImport, IconKeyboard, IconPencil, IconPlus, IconRepeat, IconX } from "@tabler/icons-react";
import type { Macro } from "../../api/types";
import { useT } from "../../i18n";
import { useWorkspace } from "../../workspace/store";
import { Empty } from "../ui/controls";
import { errorText } from "../ui/errors";
import { openTextFile, safeFileName, saveTextFile } from "../ui/files";
import { newId } from "../ui/format";
import { notify } from "../ui/notice";
import type { PanelProps } from "../registry";
import { MacroDialog } from "./MacroDialog";
import { parseMacrosFile, payloadPreview, runKey, triggerMacro, useMacroRuns } from "./macroRun";
import "../ui/ui.css";
import "./macro.css";

export function MacroPanel({ sessionId }: PanelProps) {
  const t = useT();
  const macros = useWorkspace((s) => s.workspace.macros);
  const wsName = useWorkspace((s) => s.workspace.name);
  const setMacros = useWorkspace((s) => s.setMacros);
  const jobs = useMacroRuns((s) => s.jobs);
  const [editing, setEditing] = useState<Macro | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [editMode, setEditMode] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [flash, setFlash] = useState<string | null>(null);
  const errTimer = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(errTimer.current), []);

  const showError = (msg: string) => {
    setError(msg);
    window.clearTimeout(errTimer.current);
    errTimer.current = window.setTimeout(() => setError(null), 6000);
  };

  const run = async (m: Macro) => {
    if (editMode) return openEdit(m);
    try {
      const r = await triggerMacro(sessionId, m);
      if (r === "sent") {
        setFlash(m.id);
        window.setTimeout(() => setFlash((f) => (f === m.id ? null : f)), 220);
      }
      setError(null);
    } catch (e) {
      showError(t("macro.err.send", { name: m.label, error: errorText(e) }));
    }
  };

  const openNew = () => {
    setEditing(null);
    setDialogOpen(true);
  };
  const openEdit = (m: Macro) => {
    setEditing(m);
    setDialogOpen(true);
  };

  const save = (m: Macro) => {
    // A function key belongs to one macro only: move it.
    const others = macros.map((x) => (m.key && x.key === m.key && x.id !== m.id ? { ...x, key: null } : x));
    const exists = others.some((x) => x.id === m.id);
    setMacros(exists ? others.map((x) => (x.id === m.id ? m : x)) : [...others, m]);
    setDialogOpen(false);
  };

  const remove = (id: string) => {
    setMacros(macros.filter((x) => x.id !== id));
    setDialogOpen(false);
  };

  const doImport = async () => {
    const file = await openTextFile(".json,application/json");
    if (!file) return;
    try {
      const incoming = parseMacrosFile(file.text);
      const taken = new Set(macros.map((m) => m.id));
      const usedKeys = new Set(macros.map((m) => m.key).filter(Boolean));
      const added = incoming.map((m) => ({
        ...m,
        id: m.id && !taken.has(m.id) ? m.id : newId("m"),
        key: m.key && !usedKeys.has(m.key) ? m.key : null,
      }));
      setMacros([...macros, ...added]);
      notify("success", t("macro.imported", { n: added.length }));
    } catch (e) {
      notify("error", t("macro.err.import", { error: errorText(e) }));
    }
  };

  const doExport = () => {
    const text = JSON.stringify({ portlab: "macros", version: 1, macros }, null, 2);
    saveTextFile(`${safeFileName(wsName)}-macros.json`, text, "application/json");
  };

  return (
    <div className="pp-panel pp-macro">
      <div className="pp-toolbar">
        <button className="pp-btn pp-btn-sm" onClick={openNew}>
          <IconPlus size={13} /> {t("macro.add")}
        </button>
        <span className="pp-toolbar-spacer" />
        <button
          className={`pp-icon-btn ${editMode ? "is-on" : ""}`}
          onClick={() => setEditMode((v) => !v)}
          title={t("macro.editMode")}
          aria-pressed={editMode}
          disabled={macros.length === 0}
        >
          <IconPencil size={15} />
        </button>
        <button className="pp-icon-btn" onClick={() => void doImport()} title={t("macro.import")}>
          <IconFileImport size={15} />
        </button>
        <button className="pp-icon-btn" onClick={doExport} title={t("macro.export")} disabled={macros.length === 0}>
          <IconFileExport size={15} />
        </button>
      </div>
      <div className="pp-body">
        {macros.length === 0 ? (
          <Empty icon={<IconKeyboard size={24} />} title={t("macro.empty")} hint={t("macro.emptyHint")}>
            <button className="pp-btn pp-btn-primary" onClick={openNew}>
              <IconPlus size={13} /> {t("macro.add")}
            </button>
            <button className="pp-btn" onClick={() => void doImport()}>
              {t("macro.import")}
            </button>
          </Empty>
        ) : (
          <>
            {editMode && <div className="pp-macro-editbar">{t("macro.editModeHint")}</div>}
            <div className="pp-macro-grid">
              {macros.map((m) => {
                const running = jobs[runKey(sessionId, m.id)] != null;
                return (
                  <div key={m.id} className="pp-macro-cell">
                    <button
                      className={`pp-macro-btn ${running ? "is-running" : ""} ${flash === m.id ? "is-flash" : ""} ${editMode ? "is-edit" : ""}`}
                      onClick={() => void run(m)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openEdit(m);
                      }}
                      title={
                        running
                          ? t("macro.running", { ms: m.repeatMs ?? 0 })
                          : `${m.label}\n${m.payload.data}${m.repeatMs ? `\n${t("macro.repeatEvery", { ms: m.repeatMs })}` : ""}`
                      }
                    >
                      <span className="pp-macro-top">
                        <span className="pp-macro-label">{m.label}</span>
                        {m.key && <span className="pp-kbd">{m.key}</span>}
                      </span>
                      <span className="pp-macro-sub">
                        {running ? (
                          <>
                            <span className="pp-macro-pulse" />
                            {t("macro.runningShort", { ms: m.repeatMs ?? 0 })}
                          </>
                        ) : (
                          <>
                            {m.repeatMs ? <IconRepeat size={11} /> : null}
                            <span className="pp-macro-data">{payloadPreview(m) || "—"}</span>
                          </>
                        )}
                      </span>
                    </button>
                    {!editMode && (
                      <button className="pp-macro-edit" title={t("macro.edit")} onClick={() => openEdit(m)} tabIndex={-1}>
                        <IconPencil size={11} />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
      </div>
      {error && (
        <div className="pp-error-line">
          <span>{error}</span>
          <button className="pp-icon-btn" style={{ width: 18, height: 18, color: "inherit" }} onClick={() => setError(null)} aria-label={t("pc.close")}>
            <IconX size={12} />
          </button>
        </div>
      )}
      <MacroDialog
        open={dialogOpen}
        macro={editing}
        all={macros}
        onSave={save}
        onDelete={remove}
        onClose={() => setDialogOpen(false)}
      />
    </div>
  );
}
