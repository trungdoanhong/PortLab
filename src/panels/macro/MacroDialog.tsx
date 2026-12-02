import { useEffect, useState } from "react";
import type { Macro } from "../../api/types";
import { useT } from "../../i18n";
import { Dialog } from "../ui/Dialog";
import { Field, Select, type SelectOption } from "../ui/controls";
import { PayloadEditor, payloadValid } from "../ui/PayloadEditor";
import { newId } from "../ui/format";
import { FKEYS } from "./macroRun";

export interface MacroDialogProps {
  open: boolean;
  /** null = create */
  macro: Macro | null;
  all: Macro[];
  onSave(m: Macro): void;
  onDelete(id: string): void;
  onClose(): void;
}

function blank(): Macro {
  return { id: newId("m"), label: "", key: null, payload: { data: "", format: "ascii", checksum: "none", lineEnding: "crlf" }, repeatMs: null };
}

export function MacroDialog({ open, macro, all, onSave, onDelete, onClose }: MacroDialogProps) {
  const t = useT();
  const [draft, setDraft] = useState<Macro>(blank);
  const [repeat, setRepeat] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    if (!open) return;
    const m = macro ? structuredClone(macro) : blank();
    setDraft(m);
    setRepeat((m.repeatMs ?? 0) > 0);
    setConfirmDelete(false);
  }, [open, macro]);

  const keyOptions: SelectOption[] = [
    { value: "", label: t("macro.key.none") },
    ...FKEYS.map((k) => {
      const owner = all.find((m) => m.key === k && m.id !== draft.id);
      return { value: k, label: owner ? `${k} — ${owner.label}` : k };
    }),
  ];
  const keyOwner = draft.key ? all.find((m) => m.key === draft.key && m.id !== draft.id) : undefined;
  const repeatMs = draft.repeatMs ?? 1000;
  const valid = draft.label.trim().length > 0 && draft.payload.data.length > 0 && payloadValid(draft.payload) && (!repeat || repeatMs >= 10);

  const submit = () => {
    if (!valid) return;
    onSave({ ...draft, label: draft.label.trim(), key: draft.key || null, repeatMs: repeat ? Math.round(repeatMs) : null });
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      width={480}
      title={macro ? t("macro.dialog.edit") : t("macro.dialog.new")}
      footer={
        <>
          {macro && (
            <div className="pp-dialog-foot-start">
              {confirmDelete ? (
                <button className="pp-btn pp-btn-danger" onClick={() => onDelete(macro.id)}>
                  {t("pc.confirmDelete")}
                </button>
              ) : (
                <button className="pp-btn pp-btn-ghost" onClick={() => setConfirmDelete(true)}>
                  {t("pc.delete")}
                </button>
              )}
            </div>
          )}
          <button className="pp-btn" onClick={onClose}>
            {t("pc.cancel")}
          </button>
          <button className="pp-btn pp-btn-primary" disabled={!valid} onClick={submit}>
            {macro ? t("pc.save") : t("macro.dialog.create")}
          </button>
        </>
      }
    >
      <form
        className="pp-macro-form"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            submit();
          }
        }}
      >
        <div className="pp-grid-2">
          <Field label={t("macro.label")}>
            <input
              className="pp-input"
              value={draft.label}
              data-autofocus=""
              placeholder={t("macro.label.placeholder")}
              maxLength={40}
              onChange={(e) => setDraft({ ...draft, label: e.target.value })}
            />
          </Field>
          <Field
            label={t("macro.key")}
            hint={keyOwner ? t("macro.key.taken", { key: draft.key ?? "", name: keyOwner.label }) : undefined}
          >
            <Select value={draft.key ?? ""} options={keyOptions} onChange={(v) => setDraft({ ...draft, key: v || null })} />
          </Field>
        </div>
        <PayloadEditor value={draft.payload} onChange={(payload) => setDraft({ ...draft, payload })} />
        <div className="pp-macro-repeat">
          <label className="pp-check">
            <input type="checkbox" checked={repeat} onChange={(e) => setRepeat(e.target.checked)} />
            <span>{t("macro.repeat")}</span>
          </label>
          <input
            className="pp-input pp-macro-repeat-ms"
            type="number"
            min={10}
            step={10}
            disabled={!repeat}
            value={repeatMs}
            onChange={(e) => setDraft({ ...draft, repeatMs: Number(e.target.value) || 0 })}
          />
          <span className="pp-muted">ms</span>
        </div>
        {repeat && <div className="pp-field-hint">{t("macro.repeat.hint")}</div>}
      </form>
    </Dialog>
  );
}
