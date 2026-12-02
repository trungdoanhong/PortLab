import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  IconCircleCheck,
  IconCircleX,
  IconDeviceFloppy,
  IconEraser,
  IconFolderOpen,
  IconPlayerPlayFilled,
  IconPlayerStopFilled,
} from "@tabler/icons-react";
import { api, type PluginInfo } from "../../api";
import { useT } from "../../i18n";
import { Select, type SelectOption } from "../ui/controls";
import { errorText } from "../ui/errors";
import { openTextFile, safeFileName, saveTextFile } from "../ui/files";
import { formatMs } from "../ui/format";
import type { PanelProps } from "../registry";
import { indent, lineCount, newline } from "./editor";
import { DEFAULT_CODE, EXAMPLES } from "./examples";
import { attachRun, beginRun, clearOutput, emptyRun, failRun, useScriptRuns } from "./scriptRuns";
import "../ui/ui.css";
import "./script.css";

const DRAFT_KEY = "portlab.script.draft.v1";

function loadDraft(): { code: string; name: string } {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    if (raw) {
      const d = JSON.parse(raw) as { code?: unknown; name?: unknown };
      if (typeof d.code === "string") return { code: d.code, name: typeof d.name === "string" ? d.name : "script.js" };
    }
  } catch {
    /* storage unavailable */
  }
  return { code: DEFAULT_CODE, name: "script.js" };
}

function saveDraft(code: string, name: string) {
  try {
    localStorage.setItem(DRAFT_KEY, JSON.stringify({ code, name }));
  } catch {
    /* ignore */
  }
}

export function ScriptPanel({ sessionId }: PanelProps) {
  const t = useT();
  const [{ code, name }, setDoc] = useState(loadDraft);
  const run = useScriptRuns((s) => s.bySession[sessionId]) ?? emptyRun();
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [pick, setPick] = useState("");
  const taRef = useRef<HTMLTextAreaElement>(null);
  const gutterRef = useRef<HTMLDivElement>(null);
  const outRef = useRef<HTMLDivElement>(null);
  const pendingSel = useRef<[number, number] | null>(null);
  const [, tick] = useState(0);

  useEffect(() => {
    const id = window.setTimeout(() => saveDraft(code, name), 400);
    return () => window.clearTimeout(id);
  }, [code, name]);

  useEffect(() => {
    api
      .listPlugins()
      .then((p) => setPlugins(p.filter((x) => !x.error && x.scripts.length > 0)))
      .catch(() => setPlugins([]));
  }, []);

  // Live duration while running.
  useEffect(() => {
    if (!run.running) return;
    const id = window.setInterval(() => tick((n) => n + 1), 250);
    return () => window.clearInterval(id);
  }, [run.running]);

  // Restore caret after programmatic edits.
  useLayoutEffect(() => {
    if (pendingSel.current && taRef.current) {
      const [s, e] = pendingSel.current;
      taRef.current.setSelectionRange(s, e);
      pendingSel.current = null;
    }
  });

  // Follow output.
  useEffect(() => {
    const el = outRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [run.lines.length]);

  const setCode = (c: string) => setDoc((d) => ({ ...d, code: c }));

  const start = async () => {
    if (run.running || !code.trim()) return;
    beginRun(sessionId, t("script.started", { name }));
    try {
      const runId = await api.runScript({ code, session: sessionId, name });
      attachRun(sessionId, runId);
    } catch (e) {
      failRun(sessionId, errorText(e));
    }
  };

  const stop = async () => {
    if (run.runId == null) return;
    try {
      await api.stopScript(run.runId);
    } catch (e) {
      failRun(sessionId, errorText(e));
    }
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const ta = e.currentTarget;
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      void (run.running ? stop() : start());
      return;
    }
    if (e.key === "Tab" && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      const r = indent(ta.value, ta.selectionStart, ta.selectionEnd, e.shiftKey);
      pendingSel.current = [r.start, r.end];
      setCode(r.value);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      const r = newline(ta.value, ta.selectionStart, ta.selectionEnd);
      pendingSel.current = [r.start, r.end];
      setCode(r.value);
    }
  };

  const loadSnippet = async (value: string) => {
    setPick("");
    if (!value) return;
    if (value.startsWith("ex:")) {
      const ex = EXAMPLES.find((x) => x.id === value.slice(3));
      if (ex) setDoc({ code: ex.code, name: `${ex.id}.js` });
      return;
    }
    const [, pluginId, script] = value.split(":");
    try {
      const text = await api.readPluginScript(pluginId, script);
      setDoc({ code: text, name: script.split(/[\\/]/).pop() ?? script });
    } catch (e) {
      failRun(sessionId, errorText(e));
    }
  };

  const open = async () => {
    const f = await openTextFile(".js,.mjs,.txt,text/javascript");
    if (f) setDoc({ code: f.text, name: f.name });
  };

  const save = () => {
    const file = /\.m?js$/i.test(name) ? name : `${safeFileName(name, "script")}.js`;
    saveTextFile(file, code, "text/javascript");
  };

  const lines = useMemo(() => lineCount(code), [code]);
  const gutter = useMemo(() => Array.from({ length: lines }, (_, i) => i + 1).join("\n"), [lines]);

  const snippetOptions: SelectOption[] = [{ value: "", label: t("script.examples") }, ...EXAMPLES.map((ex) => ({ value: `ex:${ex.id}`, label: t(ex.labelKey) }))];
  const pluginGroups = plugins.map((p) => ({
    label: t("script.pluginGroup", { name: p.name }),
    options: p.scripts.map((s) => ({ value: `pl:${p.id}:${s}`, label: s })),
  }));

  const res = run.result;
  const duration = res ? res.durationMs : run.running ? Date.now() - run.startedAt : 0;

  return (
    <div className="pp-panel pp-script">
      <div className="pp-toolbar">
        {run.running ? (
          <button className="pp-btn pp-btn-sm pp-btn-danger" onClick={() => void stop()} title={t("script.stopHint")}>
            <IconPlayerStopFilled size={12} /> {t("script.stop")}
          </button>
        ) : (
          <button className="pp-btn pp-btn-sm pp-btn-primary" onClick={() => void start()} disabled={!code.trim()} title={t("script.runHint")}>
            <IconPlayerPlayFilled size={12} /> {t("script.run")}
          </button>
        )}
        <Select value={pick} options={snippetOptions} groups={pluginGroups} onChange={(v) => void loadSnippet(v)} title={t("script.examples")} />
        <span className="pp-script-name" title={name}>
          {name}
        </span>
        <button className="pp-icon-btn" onClick={() => void open()} title={t("script.open")}>
          <IconFolderOpen size={15} />
        </button>
        <button className="pp-icon-btn" onClick={save} title={t("script.save")}>
          <IconDeviceFloppy size={15} />
        </button>
      </div>
      <div className="pp-script-editor">
        <div ref={gutterRef} className="pp-script-gutter" aria-hidden>
          {gutter}
        </div>
        <textarea
          ref={taRef}
          className="pp-script-code"
          value={code}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          wrap="off"
          aria-label={t("script.editor")}
          onChange={(e) => setCode(e.target.value)}
          onKeyDown={onKeyDown}
          onScroll={(e) => {
            if (gutterRef.current) gutterRef.current.scrollTop = e.currentTarget.scrollTop;
          }}
        />
      </div>
      <div className="pp-script-outhead">
        {run.running ? (
          <span className="pp-badge pp-badge-accent">
            <span className="pp-script-dot" /> {t("script.running")}
          </span>
        ) : res ? (
          res.ok ? (
            <span className="pp-badge pp-badge-ok">
              <IconCircleCheck size={12} /> {t("script.pass")}
            </span>
          ) : (
            <span className="pp-badge pp-badge-err">
              <IconCircleX size={12} /> {res.failed > 0 ? t("script.failN", { n: res.failed }) : t("script.fail")}
            </span>
          )
        ) : (
          <span className="pp-muted">{t("script.output")}</span>
        )}
        {(res || run.running) && (
          <span className="pp-script-stats">
            {res && t("script.counts", { passed: res.passed, failed: res.failed })}
            {res && " · "}
            {formatMs(duration)}
          </span>
        )}
        <span className="pp-toolbar-spacer" />
        <button className="pp-icon-btn" onClick={() => clearOutput(sessionId)} title={t("script.clear")} disabled={run.lines.length === 0}>
          <IconEraser size={14} />
        </button>
      </div>
      <div ref={outRef} className="pp-script-out pp-scroll-thin" role="log" aria-live="polite">
        {run.lines.length === 0 ? (
          <div className="pp-script-hint">{t("script.hint")}</div>
        ) : (
          run.lines.map((l) => (
            <div key={l.id} className={`pp-script-line is-${l.level}`}>
              {l.text}
            </div>
          ))
        )}
      </div>
    </div>
  );
}
