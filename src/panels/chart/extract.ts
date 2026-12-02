// Number extraction for the chart panel (pure, unit-tested).

export type ExtractMode = "auto" | "regex" | "kv";

export interface ExtractConfig {
  mode: ExtractMode;
  /** Used when mode = "regex". Capture groups (named or numbered) become series. */
  regex?: string;
}

export interface Sample {
  name: string;
  value: number;
}

export const MAX_SERIES = 8;

const NUM_SRC = String.raw`[-+]?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][-+]?\d+)?`;
/** A number not glued to a preceding identifier char ("CH1", "x2") nor a hex prefix. */
const AUTO_RE = new RegExp(String.raw`(?<![\w.])${NUM_SRC}(?![xX\d])`, "g");
const KV_RE = new RegExp(String.raw`([A-Za-z_][\w.\-\[\]]*)\s*[=:]\s*(${NUM_SRC})(?![xX\d])`, "g");
/** ANSI escape sequences (colored logs, e.g. ESP-IDF) are noise for extraction. */
const ANSI_RE = /\x1B\[[0-9;?]*[ -/]*[@-~]/g;

export function stripAnsi(line: string): string {
  return line.includes("\x1B") ? line.replace(ANSI_RE, "") : line;
}
const FIRST_NUM_RE = new RegExp(NUM_SRC);

export type Extractor = (line: string) => Sample[];

function kvExtract(line: string): Sample[] {
  const out: Sample[] = [];
  for (const m of line.matchAll(KV_RE)) {
    const v = Number(m[2]);
    if (Number.isFinite(v) && !out.some((s) => s.name === m[1])) out.push({ name: m[1], value: v });
  }
  return out;
}

export function compileExtractor(cfg: ExtractConfig): { ok: true; fn: Extractor } | { ok: false; error: string } {
  if (cfg.mode === "auto") {
    // Lines with key=value pairs ("temp=24.8 hum=40") name their series by key; once
    // such a line was seen, bare-number lines (boot banners, timestamps) are ignored.
    let sawNamed = false;
    return {
      ok: true,
      fn: (raw) => {
        const line = stripAnsi(raw);
        const named = kvExtract(line);
        if (named.length > 0) {
          sawNamed = true;
          return named.slice(0, MAX_SERIES);
        }
        if (sawNamed) return [];
        const out: Sample[] = [];
        for (const m of line.matchAll(AUTO_RE)) {
          const v = Number(m[0]);
          if (Number.isFinite(v)) out.push({ name: `#${out.length + 1}`, value: v });
          if (out.length >= MAX_SERIES) break;
        }
        return out;
      },
    };
  }
  if (cfg.mode === "kv") return { ok: true, fn: (line) => kvExtract(stripAnsi(line)) };
  const src = (cfg.regex ?? "").trim();
  if (!src) return { ok: false, error: "empty" };
  let re: RegExp;
  try {
    re = new RegExp(src);
  } catch (e) {
    return { ok: false, error: e instanceof Error ? e.message : String(e) };
  }
  const groupNames: (string | undefined)[] = [];
  // Map capture index → group name (named groups appear in source order).
  const probe = /\((?!\?[:=!]|\?<[=!])(\?<([A-Za-z_$][\w$]*)>)?/g;
  let pm: RegExpExecArray | null;
  let idx = 0;
  const unescaped = src.replace(/\\./g, "__").replace(/\[[^\]]*\]/g, (s) => "_".repeat(s.length));
  while ((pm = probe.exec(unescaped))) {
    idx++;
    groupNames[idx] = pm[2];
  }
  return {
    ok: true,
    fn: (raw) => {
      const m = re.exec(stripAnsi(raw));
      if (!m) return [];
      const out: Sample[] = [];
      if (m.length <= 1) {
        const n = FIRST_NUM_RE.exec(m[0]);
        const v = n ? Number(n[0]) : NaN;
        if (Number.isFinite(v)) out.push({ name: "#1", value: v });
        return out;
      }
      for (let i = 1; i < m.length && out.length < MAX_SERIES; i++) {
        if (m[i] == null) continue;
        const v = Number(m[i].trim());
        if (!Number.isFinite(v)) continue;
        out.push({ name: groupNames[i] ?? `$${i}`, value: v });
      }
      return out;
    },
  };
}

/** Re-assembles text lines from RX chunks.
 *  - framed sessions (`framed = true`): each chunk is a complete record (may hold several lines);
 *  - raw streams: text is buffered until a newline; a dangling tail is flushed after `flushMs`. */
export class LineAssembler {
  private pending = "";
  private pendingSince = 0;
  constructor(
    private framed: boolean,
    private flushMs = 250,
  ) {}

  setFramed(framed: boolean) {
    if (framed === this.framed) return;
    this.framed = framed;
    this.pending = "";
  }

  push(text: string, now: number): string[] {
    if (this.framed) return splitLines(text);
    const all = this.pending + text;
    const parts = all.split(/\r\n|\n|\r/);
    const tail = parts.pop() ?? "";
    if (tail && (parts.length > 0 || !this.pending)) this.pendingSince = now;
    this.pending = tail;
    if (this.pending.length > 4096) {
      parts.push(this.pending);
      this.pending = "";
    }
    return parts.filter((l) => l.trim().length > 0);
  }

  /** Emit a stale partial line (device without newline terminators). */
  flush(now: number): string[] {
    if (!this.pending || now - this.pendingSince < this.flushMs) return [];
    const out = this.pending.trim() ? [this.pending] : [];
    this.pending = "";
    return out;
  }
}

export function splitLines(text: string): string[] {
  return text.split(/\r\n|\n|\r/).filter((l) => l.trim().length > 0);
}
