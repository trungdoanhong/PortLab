// Minimal ANSI escape parser for the log view. Works on raw bytes (SGR sequences are
// pure ASCII). SGR (ESC[...m) is turned into styles; other CSI/OSC sequences are dropped.
// State does not carry across frames: each log row is parsed on its own.

export interface AnsiStyle {
  /** 0..15 palette index, or a CSS color for 256-color/truecolor (data-driven). */
  fg?: number | string;
  bg?: number | string;
  bold?: boolean;
  dim?: boolean;
  italic?: boolean;
  underline?: boolean;
  inverse?: boolean;
}

export interface AnsiRun {
  bytes: Uint8Array;
  style: AnsiStyle | null;
}

const ESC = 0x1b;

function color256(n: number): number | string {
  if (n < 16) return n;
  if (n >= 232) {
    const v = 8 + (n - 232) * 10;
    return `rgb(${v}, ${v}, ${v})`;
  }
  const i = n - 16;
  const steps = [0, 95, 135, 175, 215, 255];
  return `rgb(${steps[Math.floor(i / 36)]}, ${steps[Math.floor(i / 6) % 6]}, ${steps[i % 6]})`;
}

function isEmpty(s: AnsiStyle): boolean {
  return (
    s.fg === undefined &&
    s.bg === undefined &&
    !s.bold &&
    !s.dim &&
    !s.italic &&
    !s.underline &&
    !s.inverse
  );
}

/** Apply SGR parameters to a style (returns a new object). */
export function applySgr(prev: AnsiStyle, params: number[]): AnsiStyle {
  const s: AnsiStyle = { ...prev };
  if (params.length === 0) params = [0];
  for (let i = 0; i < params.length; i++) {
    const p = params[i];
    if (p === 0) {
      for (const k of Object.keys(s) as (keyof AnsiStyle)[]) delete s[k];
    } else if (p === 1) s.bold = true;
    else if (p === 2) s.dim = true;
    else if (p === 3) s.italic = true;
    else if (p === 4) s.underline = true;
    else if (p === 7) s.inverse = true;
    else if (p === 22) {
      s.bold = false;
      s.dim = false;
    } else if (p === 23) s.italic = false;
    else if (p === 24) s.underline = false;
    else if (p === 27) s.inverse = false;
    else if (p >= 30 && p <= 37) s.fg = p - 30;
    else if (p === 39) delete s.fg;
    else if (p >= 40 && p <= 47) s.bg = p - 40;
    else if (p === 49) delete s.bg;
    else if (p >= 90 && p <= 97) s.fg = p - 90 + 8;
    else if (p >= 100 && p <= 107) s.bg = p - 100 + 8;
    else if (p === 38 || p === 48) {
      const key = p === 38 ? "fg" : "bg";
      if (params[i + 1] === 5 && params[i + 2] !== undefined) {
        s[key] = color256(params[i + 2] & 0xff);
        i += 2;
      } else if (params[i + 1] === 2 && params[i + 4] !== undefined) {
        const [r, g, b] = [params[i + 2], params[i + 3], params[i + 4]].map((v) => Math.max(0, Math.min(255, v)));
        s[key] = `rgb(${r}, ${g}, ${b})`;
        i += 4;
      }
    }
  }
  for (const k of ["bold", "dim", "italic", "underline", "inverse"] as const) if (s[k] === false) delete s[k];
  return s;
}

/** True if the bytes contain an ESC byte (fast path for plain data). */
export function hasEsc(bytes: Uint8Array): boolean {
  return bytes.indexOf(ESC) !== -1;
}

/** Split bytes into styled runs, removing escape sequences. */
export function parseAnsi(bytes: Uint8Array): AnsiRun[] {
  const runs: AnsiRun[] = [];
  let style: AnsiStyle = {};
  let runStart = 0;
  const push = (end: number) => {
    if (end > runStart) runs.push({ bytes: bytes.subarray(runStart, end), style: isEmpty(style) ? null : style });
  };
  let i = 0;
  const n = bytes.length;
  while (i < n) {
    if (bytes[i] !== ESC || i + 1 >= n) {
      i++;
      continue;
    }
    const next = bytes[i + 1];
    if (next === 0x5b /* [ */) {
      // CSI: params 0x30-0x3F, intermediates 0x20-0x2F, final 0x40-0x7E
      let j = i + 2;
      while (j < n && bytes[j] >= 0x30 && bytes[j] <= 0x3f) j++;
      const paramEnd = j;
      while (j < n && bytes[j] >= 0x20 && bytes[j] <= 0x2f) j++;
      if (j >= n || bytes[j] < 0x40 || bytes[j] > 0x7e) {
        i++; // incomplete: leave ESC as data
        continue;
      }
      push(i);
      if (bytes[j] === 0x6d /* m */) {
        let raw = "";
        for (let k = i + 2; k < paramEnd; k++) raw += String.fromCharCode(bytes[k]);
        const params = raw === "" ? [] : raw.split(/[;:]/).map((x) => (x === "" ? 0 : parseInt(x, 10) || 0));
        style = applySgr(style, params);
      }
      i = j + 1;
      runStart = i;
    } else if (next === 0x5d /* ] OSC */) {
      let j = i + 2;
      while (j < n && bytes[j] !== 0x07 && !(bytes[j] === ESC && bytes[j + 1] === 0x5c)) j++;
      push(i);
      i = j >= n ? n : bytes[j] === 0x07 ? j + 1 : j + 2;
      runStart = i;
    } else if (next >= 0x40 && next <= 0x5f) {
      // two-byte escape (ESC c, ESC M ...)
      push(i);
      i += 2;
      runStart = i;
    } else {
      i++;
    }
  }
  push(n);
  return runs;
}

/** CSS class names for palette colors/attributes (see terminal.css). */
export function ansiClass(s: AnsiStyle): string {
  const c: string[] = [];
  const fg = s.inverse ? s.bg : s.fg;
  const bg = s.inverse ? s.fg : s.bg;
  // .ansi-inverse paints default colors swapped; fg/bg classes (declared later) override.
  if (s.inverse) c.push("ansi-inverse");
  if (typeof fg === "number") c.push(`ansi-fg-${fg}`);
  if (typeof bg === "number") c.push(`ansi-bg-${bg}`);
  if (s.bold) c.push("ansi-bold");
  if (s.dim) c.push("ansi-dim");
  if (s.italic) c.push("ansi-italic");
  if (s.underline) c.push("ansi-underline");
  return c.join(" ");
}

/** Inline style for data-driven 256/truecolor values. */
export function ansiInline(s: AnsiStyle): { color?: string; backgroundColor?: string } | undefined {
  const fg = s.inverse ? s.bg : s.fg;
  const bg = s.inverse ? s.fg : s.bg;
  const out: { color?: string; backgroundColor?: string } = {};
  if (typeof fg === "string") out.color = fg;
  if (typeof bg === "string") out.backgroundColor = bg;
  return out.color || out.backgroundColor ? out : undefined;
}
