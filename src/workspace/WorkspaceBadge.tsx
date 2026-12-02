// Small "workspace name • unsaved" chip. Only shown once the user works with a
// workspace file (opened or saved one); clicking saves.
import { IconDeviceFloppy, IconFile } from "@tabler/icons-react";
import { useT } from "../i18n";
import { useWorkspace } from "./store";
import { saveWorkspace } from "./files";
import "./workspace.css";

export function WorkspaceBadge({ always }: { always?: boolean }) {
  const t = useT();
  const name = useWorkspace((s) => s.workspace.name);
  const path = useWorkspace((s) => s.path);
  const dirty = useWorkspace((s) => s.dirty);
  if (!path && !always) return null;
  const title = dirty ? t("workspace.badge.dirty", { name }) : t("workspace.badge.saved", { name });
  return (
    <button className={`pp-ws-badge ${dirty ? "is-dirty" : ""}`} title={title} onClick={() => void saveWorkspace()}>
      {dirty ? <IconDeviceFloppy size={13} /> : <IconFile size={13} />}
      <span className="pp-ws-badge-name">{name}</span>
      {dirty && <span className="pp-ws-badge-dot" aria-label={t("workspace.unsaved")} />}
    </button>
  );
}
