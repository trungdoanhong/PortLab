// Sending macros (one-shot or repeating) + global F1–F12 handling.
import { create } from "zustand";
import { api, type Macro, type SessionId } from "../../api";
import { onCoreEvent } from "../../store/events";
import { useApp } from "../../store/app";
import { useWorkspace } from "../../workspace/store";
import { t } from "../../i18n";
import { errorText } from "../ui/errors";
import { notify } from "../ui/notice";

export const FKEYS = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"] as const;

interface RunsState {
  /** `${session}:${macroId}` → repeat job id */
  jobs: Record<string, number>;
}
export const useMacroRuns = create<RunsState>()(() => ({ jobs: {} }));

export const runKey = (session: SessionId, macroId: string) => `${session}:${macroId}`;

onCoreEvent("repeatDone", (e) => {
  const jobs = useMacroRuns.getState().jobs;
  const hit = Object.entries(jobs).filter(([, job]) => job === e.job);
  if (hit.length === 0) return;
  const next = { ...jobs };
  hit.forEach(([k]) => delete next[k]);
  useMacroRuns.setState({ jobs: next });
});

onCoreEvent("state", (e) => {
  if (e.state !== "closed" && e.state !== "error") return;
  const jobs = useMacroRuns.getState().jobs;
  const prefix = `${e.session}:`;
  if (!Object.keys(jobs).some((k) => k.startsWith(prefix))) return;
  useMacroRuns.setState({ jobs: Object.fromEntries(Object.entries(jobs).filter(([k]) => !k.startsWith(prefix))) });
});

export function isRepeating(m: Macro): boolean {
  return (m.repeatMs ?? 0) > 0;
}

/** Click on a macro: send once, or toggle its repeat job. Throws CoreError. */
export async function triggerMacro(session: SessionId, m: Macro): Promise<"sent" | "started" | "stopped"> {
  if (!isRepeating(m)) {
    await api.send({ session, payload: m.payload });
    return "sent";
  }
  const k = runKey(session, m.id);
  const running = useMacroRuns.getState().jobs[k];
  if (running != null) {
    useMacroRuns.setState((s) => {
      const jobs = { ...s.jobs };
      delete jobs[k];
      return { jobs };
    });
    await api.stopRepeat(running);
    return "stopped";
  }
  const job = await api.startRepeat({ send: { session, payload: m.payload }, intervalMs: Math.max(1, Math.round(m.repeatMs!)) });
  useMacroRuns.setState((s) => ({ jobs: { ...s.jobs, [k]: job } }));
  return "started";
}

export function macroForKey(macros: Macro[], key: string): Macro | undefined {
  return macros.find((m) => m.key === key);
}

/** Global F1–F12 → macro on the active session. Returns uninstall. */
export function installMacroKeys(): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
    if (!/^F([1-9]|1[0-2])$/.test(e.key)) return;
    const app = useApp.getState();
    if (app.screen !== "session" || app.activeSessionId == null) return;
    if (document.querySelector(".pp-dialog-backdrop, .pp-palette-backdrop")) return;
    const m = macroForKey(useWorkspace.getState().workspace.macros, e.key);
    if (!m) return;
    e.preventDefault();
    const session = app.activeSessionId;
    triggerMacro(session, m).catch((err) => notify("error", t("macro.err.send", { name: m.label, error: errorText(err) })));
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}

export function payloadPreview(m: Macro): string {
  const d = m.payload.data;
  return d.length > 40 ? `${d.slice(0, 40)}…` : d;
}

/** Parse an imported macros file: an array, `{ macros }`, or a whole workspace. */
export function parseMacrosFile(text: string): Macro[] {
  const raw = JSON.parse(text) as unknown;
  const list = Array.isArray(raw)
    ? raw
    : typeof raw === "object" && raw !== null && Array.isArray((raw as { macros?: unknown }).macros)
      ? (raw as { macros: unknown[] }).macros
      : null;
  if (!list) throw new Error("no macros");
  return list.filter(
    (m): m is Macro =>
      typeof m === "object" &&
      m !== null &&
      typeof (m as Macro).label === "string" &&
      typeof (m as Macro).payload === "object" &&
      (m as Macro).payload !== null &&
      typeof (m as Macro).payload.data === "string",
  );
}
