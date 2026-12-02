// Script run state per session, fed by scriptLog / scriptDone events. Kept outside
// React so output survives closing / re-docking the panel and so events that arrive
// before `runScript` resolves (fast scripts) are not lost.
import { create } from "zustand";
import type { LogLevel, RunId, ScriptResult, SessionId } from "../../api/types";
import { onCoreEvent } from "../../store/events";

export interface LogLine {
  id: number;
  level: LogLevel | "system";
  text: string;
  ts: number;
}

export interface RunState {
  runId: RunId | null;
  running: boolean;
  startedAt: number;
  lines: LogLine[];
  result: ScriptResult | null;
}

const MAX_LINES = 2000;
let lineSeq = 0;

interface RunsStore {
  bySession: Record<SessionId, RunState>;
}
export const useScriptRuns = create<RunsStore>()(() => ({ bySession: {} }));

/** Events for runs whose id we don't know yet (runScript still pending). */
const orphanLogs = new Map<RunId, LogLine[]>();
const orphanDone = new Map<RunId, ScriptResult>();
const runOwner = new Map<RunId, SessionId>();

function patch(session: SessionId, f: (r: RunState) => Partial<RunState>) {
  useScriptRuns.setState((s) => {
    const cur = s.bySession[session] ?? emptyRun();
    return { bySession: { ...s.bySession, [session]: { ...cur, ...f(cur) } } };
  });
}

export function emptyRun(): RunState {
  return { runId: null, running: false, startedAt: 0, lines: [], result: null };
}

function append(lines: LogLine[], add: LogLine[]): LogLine[] {
  const next = lines.concat(add);
  return next.length > MAX_LINES ? next.slice(next.length - MAX_LINES) : next;
}

function line(level: LogLine["level"], text: string): LogLine {
  return { id: ++lineSeq, level, text, ts: Date.now() };
}

onCoreEvent("scriptLog", (e) => {
  const l = line(e.level, e.message);
  const session = runOwner.get(e.runId);
  if (session == null) {
    const list = orphanLogs.get(e.runId) ?? [];
    list.push(l);
    orphanLogs.set(e.runId, list.slice(-MAX_LINES));
    if (orphanLogs.size > 32) orphanLogs.delete(orphanLogs.keys().next().value!);
    return;
  }
  patch(session, (r) => (r.runId === e.runId ? { lines: append(r.lines, [l]) } : {}));
});

onCoreEvent("scriptDone", (e) => {
  const session = runOwner.get(e.result.runId);
  if (session == null) {
    orphanDone.set(e.result.runId, e.result);
    if (orphanDone.size > 32) orphanDone.delete(orphanDone.keys().next().value!);
    return;
  }
  finish(session, e.result);
});

function finish(session: SessionId, result: ScriptResult) {
  runOwner.delete(result.runId);
  patch(session, (r) => {
    if (r.runId !== result.runId) return {};
    // The backend already logged the error as the last "error" line: don't repeat it.
    const last = [...r.lines].reverse().find((l) => l.level === "error");
    const dupe = !!result.error && last?.text === result.error;
    return {
      running: false,
      result,
      lines: result.error && !dupe ? append(r.lines, [line("error", result.error)]) : r.lines,
    };
  });
}

export function beginRun(session: SessionId, title: string) {
  patch(session, () => ({ runId: null, running: true, startedAt: Date.now(), result: null, lines: [line("system", title)] }));
}

/** Bind a run id to a session and replay any events that arrived early. */
export function attachRun(session: SessionId, runId: RunId) {
  runOwner.set(runId, session);
  const early = orphanLogs.get(runId) ?? [];
  orphanLogs.delete(runId);
  patch(session, (r) => ({ runId, lines: append(r.lines, early) }));
  const done = orphanDone.get(runId);
  if (done) {
    orphanDone.delete(runId);
    finish(session, done);
  }
}

export function failRun(session: SessionId, message: string) {
  patch(session, (r) => ({ running: false, lines: append(r.lines, [line("error", message)]) }));
}

export function clearOutput(session: SessionId) {
  patch(session, (r) => ({ lines: [], result: r.running ? r.result : null }));
}

export function addSystemLine(session: SessionId, text: string) {
  patch(session, (r) => ({ lines: append(r.lines, [line("system", text)]) }));
}
