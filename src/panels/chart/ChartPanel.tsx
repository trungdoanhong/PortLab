import { useEffect, useMemo, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { IconChartLine, IconEraser, IconFileTypeCsv, IconPlayerPause, IconPlayerPlay } from "@tabler/icons-react";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";
import { frames, type FrameEntry } from "../../store/frames";
import { Select, Segmented, type SelectOption } from "../ui/controls";
import { saveTextFile, safeFileName } from "../ui/files";
import { bytesToText } from "../ui/format";
import type { PanelProps } from "../registry";
import { compileExtractor, LineAssembler, type ExtractMode } from "./extract";
import { SeriesStore } from "./series";
import "../ui/ui.css";
import "./chart.css";

type WindowKey = "10" | "60" | "300" | "all";
interface ChartConfig {
  mode: ExtractMode;
  regex: string;
  win: WindowKey;
}

const COLOR_TOKENS = ["--accent", "--success", "--warning", "--danger", "--purple", "--pink", "--teal", "--text-2"];
const BACKFILL_FRAMES = 3000;

// Per-session state survives the panel being closed/re-docked.
const configs = new Map<number, ChartConfig>();
const stores = new Map<number, SeriesStore>();

function useThemeVersion(): number {
  const [v, setV] = useState(0);
  useEffect(() => {
    const bump = () => setV((x) => x + 1);
    const mo = new MutationObserver(bump);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "class", "style"] });
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    mq?.addEventListener?.("change", bump);
    return () => {
      mo.disconnect();
      mq?.removeEventListener?.("change", bump);
    };
  }, []);
  return v;
}

function tokens(el: HTMLElement) {
  const cs = getComputedStyle(el);
  const get = (n: string) => cs.getPropertyValue(n).trim();
  return {
    colors: COLOR_TOKENS.map(get),
    text: get("--text-3"),
    grid: get("--border"),
    font: `${get("--font-size-xs") || "11px"} ${get("--font-ui") || "sans-serif"}`,
    bg: get("--bg"),
  };
}

export function ChartPanel({ sessionId }: PanelProps) {
  const t = useT();
  const framing = useApp((s) => s.sessions[sessionId]?.info.config.framing);
  const sessionName = useApp((s) => s.sessions[sessionId]?.info.name ?? "session");
  const [cfg, setCfgState] = useState<ChartConfig>(() => configs.get(sessionId) ?? { mode: "auto", regex: "", win: "60" });
  const [regexDraft, setRegexDraft] = useState(cfg.regex);
  const [paused, setPaused] = useState(false);
  const [names, setNames] = useState<string[]>([]);
  const [hidden, setHidden] = useState<Set<number>>(new Set());
  const [lastValues, setLastValues] = useState<(number | null)[]>([]);
  const [count, setCount] = useState(0);
  const [epoch, setEpoch] = useState(0);
  const themeVersion = useThemeVersion();

  const store = useMemo(() => {
    let s = stores.get(sessionId);
    if (!s) {
      s = new SeriesStore();
      stores.set(sessionId, s);
    }
    return s;
  }, [sessionId]);

  const setCfg = (patch: Partial<ChartConfig>) =>
    setCfgState((prev) => {
      const next = { ...prev, ...patch };
      configs.set(sessionId, next);
      return next;
    });

  const extractor = useMemo(() => compileExtractor({ mode: cfg.mode, regex: cfg.regex }), [cfg.mode, cfg.regex]);
  const framed = framing != null && framing.mode !== "none";

  // ── ingest ──
  const extractorRef = useRef(extractor);
  extractorRef.current = extractor;
  useEffect(() => {
    const asm = new LineAssembler(framed);
    const ingest = (list: readonly FrameEntry[]) => {
      const ex = extractorRef.current;
      if (!ex.ok) return;
      for (const f of list) {
        if (f.dir !== "rx") continue;
        const lines = asm.push(bytesToText(f.bytes), f.ts / 1000);
        for (const line of lines) {
          const samples = ex.fn(line);
          // Auto mode switched to named (key=value) series: drop earlier bare-number noise.
          if (samples.length > 0 && !samples[0].name.startsWith("#") && store.names.some((n) => n.startsWith("#"))) store.clear();
          store.push(f.ts / 1e6, samples);
        }
      }
    };
    // Backfill recent history once, when the store is empty.
    if (store.length === 0) {
      const all = frames.get(sessionId);
      ingest(all.slice(Math.max(0, all.length - BACKFILL_FRAMES)));
    }
    const unsub = frames.subscribe(sessionId, ingest);
    const flushTimer = window.setInterval(() => {
      const ex = extractorRef.current;
      if (!ex.ok) return;
      const now = Date.now();
      for (const line of asm.flush(now)) store.push(now / 1000, ex.fn(line));
    }, 250);
    return () => {
      unsub();
      window.clearInterval(flushTimer);
    };
  }, [sessionId, store, framed, epoch]);

  // ── plot ──
  const hostRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  const shapeRef = useRef(-1);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  const winRef = useRef(cfg.win);
  winRef.current = cfg.win;
  const hiddenRef = useRef(hidden);
  hiddenRef.current = hidden;

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    let raf = 0;
    let lastDraw = 0;
    let drawnVersion = -1;
    let lastLegend = 0;

    const build = () => {
      plotRef.current?.destroy();
      plotRef.current = null;
      const tk = tokens(host);
      const rect = host.getBoundingClientRect();
      const axis: uPlot.Axis = {
        stroke: tk.text,
        font: tk.font,
        grid: { stroke: tk.grid, width: 1 },
        ticks: { stroke: tk.grid, width: 1, size: 4 },
      };
      const opts: uPlot.Options = {
        width: Math.max(50, Math.floor(rect.width)),
        height: Math.max(50, Math.floor(rect.height)),
        legend: { show: false },
        cursor: { drag: { x: false, y: false }, points: { size: 6 } },
        scales: { x: { time: true } },
        axes: [axis, { ...axis, size: 48 }],
        series: [
          {},
          ...store.names.map((n, i) => ({
            label: n,
            stroke: tk.colors[i % tk.colors.length],
            width: 1.5,
            spanGaps: true,
            points: { show: false },
            show: !hiddenRef.current.has(i),
          })),
        ],
      };
      const win = winRef.current === "all" ? null : Number(winRef.current);
      plotRef.current = new uPlot(opts, store.window(win) as uPlot.AlignedData, host);
      shapeRef.current = store.shape;
      drawnVersion = -1;
      setNames([...store.names]);
    };

    const loop = (now: number) => {
      raf = requestAnimationFrame(loop);
      if (store.shape !== shapeRef.current) build();
      const u = plotRef.current;
      if (!u) return;
      const big = store.length > 20_000;
      if (pausedRef.current || store.version === drawnVersion || now - lastDraw < (big ? 400 : 50)) return;
      const win = winRef.current === "all" ? null : Number(winRef.current);
      u.setData(store.window(win) as uPlot.AlignedData);
      drawnVersion = store.version;
      lastDraw = now;
      if (now - lastLegend > 250) {
        lastLegend = now;
        setLastValues(store.names.map((_, i) => store.last(i)));
        setCount(store.length);
      }
    };

    build();
    raf = requestAnimationFrame(loop);
    const ro = new ResizeObserver(() => {
      const r = host.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) plotRef.current?.setSize({ width: Math.floor(r.width), height: Math.floor(r.height) });
    });
    ro.observe(host);
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      plotRef.current?.destroy();
      plotRef.current = null;
    };
  }, [store, themeVersion]);

  // Redraw immediately when the window changes (even if paused).
  useEffect(() => {
    const u = plotRef.current;
    if (!u) return;
    u.setData(store.window(cfg.win === "all" ? null : Number(cfg.win)) as uPlot.AlignedData);
  }, [cfg.win, store]);

  const toggleSeries = (i: number) => {
    setHidden((prev) => {
      const next = new Set(prev);
      if (next.has(i)) next.delete(i);
      else next.add(i);
      plotRef.current?.setSeries(i + 1, { show: !next.has(i) });
      return next;
    });
  };

  const clear = () => {
    store.clear();
    setHidden(new Set());
    setLastValues([]);
    setCount(0);
  };

  const exportCsv = () => {
    saveTextFile(`${safeFileName(sessionName)}-chart.csv`, store.toCSV(), "text/csv");
  };

  /** New extraction rule: start over and re-read recent history with it. */
  const restart = () => {
    clear();
    setEpoch((e) => e + 1);
  };

  const applyRegex = () => {
    if (regexDraft !== cfg.regex) {
      setCfg({ regex: regexDraft });
      restart();
    }
  };

  const modeOptions: SelectOption<ExtractMode>[] = [
    { value: "auto", label: t("chart.mode.auto") },
    { value: "kv", label: t("chart.mode.kv") },
    { value: "regex", label: t("chart.mode.regex") },
  ];
  const winOptions: SelectOption<WindowKey>[] = [
    { value: "10", label: "10s" },
    { value: "60", label: "1m" },
    { value: "300", label: "5m" },
    { value: "all", label: t("chart.window.all") },
  ];
  const tk = hostRef.current ? tokens(hostRef.current).colors : [];
  const regexError = cfg.mode === "regex" && !extractor.ok && cfg.regex ? (extractor as { error: string }).error : null;

  return (
    <div className="pp-panel pp-chart">
      <div className="pp-toolbar">
        <Select
          value={cfg.mode}
          options={modeOptions}
          title={t("chart.mode")}
          onChange={(mode) => {
            setCfg({ mode });
            restart();
          }}
        />
        {cfg.mode === "regex" && (
          <input
            className={`pp-input pp-mono pp-chart-regex ${regexError ? "is-invalid" : ""}`}
            value={regexDraft}
            placeholder={t("chart.regex.placeholder")}
            spellCheck={false}
            title={regexError ?? t("chart.regex.hint")}
            onChange={(e) => setRegexDraft(e.target.value)}
            onBlur={applyRegex}
            onKeyDown={(e) => {
              if (e.key === "Enter") applyRegex();
            }}
          />
        )}
        <Segmented size="sm" value={cfg.win} options={winOptions} onChange={(win) => setCfg({ win })} />
        <span className="pp-toolbar-spacer" />
        <button
          className={`pp-icon-btn ${paused ? "is-on" : ""}`}
          onClick={() => setPaused((p) => !p)}
          title={paused ? t("chart.resume") : t("chart.pause")}
          aria-pressed={paused}
        >
          {paused ? <IconPlayerPlay size={15} /> : <IconPlayerPause size={15} />}
        </button>
        <button className="pp-icon-btn" onClick={clear} title={t("chart.clear")} disabled={count === 0}>
          <IconEraser size={15} />
        </button>
        <button className="pp-icon-btn" onClick={exportCsv} title={t("chart.csv")} disabled={count === 0}>
          <IconFileTypeCsv size={15} />
        </button>
      </div>
      {names.length > 0 && (
        <div className="pp-chart-legend">
          {names.map((n, i) => (
            <button
              key={n}
              className={`pp-chart-chip ${hidden.has(i) ? "is-off" : ""}`}
              onClick={() => toggleSeries(i)}
              title={hidden.has(i) ? t("chart.show") : t("chart.hide")}
            >
              <span className="pp-chart-dot" style={{ background: tk[i % Math.max(1, tk.length)] }} />
              <span className="pp-chart-name">{n}</span>
              <span className="pp-chart-val">{lastValues[i] != null ? formatValue(lastValues[i]!) : "—"}</span>
            </button>
          ))}
          {paused && <span className="pp-badge pp-badge-warn">{t("chart.paused")}</span>}
        </div>
      )}
      <div className="pp-chart-area">
        <div ref={hostRef} className="pp-chart-plot" />
        {names.length === 0 && (
          <div className="pp-chart-empty">
            <IconChartLine size={24} />
            <div className="pp-empty-title">{regexError ? t("chart.regex.invalid") : t("chart.waiting")}</div>
            <div className="pp-empty-hint">{regexError ?? t(`chart.hint.${cfg.mode}`)}</div>
          </div>
        )}
      </div>
    </div>
  );
}

function formatValue(v: number): string {
  if (Number.isInteger(v)) return String(v);
  const a = Math.abs(v);
  return a >= 1000 ? v.toFixed(1) : a >= 1 ? v.toFixed(3).replace(/\.?0+$/, "") : v.toPrecision(3);
}
