// Terminal-style rendering of a byte stream ("Text" view): the bytes are interpreted
// the way a serial terminal would show them, instead of one log row per frame.
//
//   \n           new line (CR is not required, like most serial terminals)
//   \r           cursor to column 0; following characters overwrite (progress bars)
//   \r\n         plain line break (the \r is absorbed)
//   \b, DEL      cursor one column left
//   \t           next multiple of 8 columns
//   ESC[...m     SGR colors/attributes, kept across frames
//   ESC[K / [2K  erase to end of line / whole line
//   other C0, other escape sequences   dropped
//
// UTF-8 sequences and escape sequences may be split across frames; partial bytes are
// carried over. RX and TX keep separate decoder/escape state; TX text is tagged so the
// view can color what the user sent.

import { applySgr, type AnsiStyle } from "./ansi";

export interface Seg {
  text: string;
  style: AnsiStyle | null;
  tx: boolean;
}

export interface ScreenLine {
  /** Monotonic id (stable React key / virtualizer key). */
  id: number;
  segs: Seg[];
  /** Plain text of the line (search, highlight, copy). */
  text: string;
}

interface Cell {
  ch: string;
  style: AnsiStyle | null;
  tx: boolean;
}

interface StreamState {
  decoder: TextDecoder;
  /** Unfinished escape sequence carried to the next chunk. */
  esc: string;
  style: AnsiStyle;
}

const ESC = "\x1b";
const MAX_LINE_CELLS = 16_384;

function newStream(): StreamState {
  return {
    decoder: new TextDecoder("utf-8", { fatal: false }),
    esc: "",
    style: {},
  };
}

function sameStyle(a: AnsiStyle | null, b: AnsiStyle | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.fg === b.fg &&
    a.bg === b.bg &&
    !!a.bold === !!b.bold &&
    !!a.dim === !!b.dim &&
    !!a.italic === !!b.italic &&
    !!a.underline === !!b.underline &&
    !!a.inverse === !!b.inverse
  );
}

function styleOrNull(s: AnsiStyle): AnsiStyle | null {
  return Object.keys(s).length ? { ...s } : null;
}

function cellsToLine(id: number, cells: Cell[]): ScreenLine {
  const segs: Seg[] = [];
  let text = "";
  for (const c of cells) {
    text += c.ch;
    const last = segs[segs.length - 1];
    if (last && last.tx === c.tx && sameStyle(last.style, c.style))
      last.text += c.ch;
    else segs.push({ text: c.ch, style: c.style, tx: c.tx });
  }
  return { id, segs, text };
}

export class TextScreen {
  private done: ScreenLine[] = [];
  private cur: Cell[] = [];
  private col = 0;
  private nextId = 1;
  private curId = 0;
  private streams: Record<"rx" | "tx", StreamState> = {
    rx: newStream(),
    tx: newStream(),
  };
  /** Lines dropped from the top since creation (lets the view keep its scroll position). */
  trimmed = 0;
  /** Bumped on every change; cheap "did anything change" check for the view. */
  version = 0;

  constructor(
    private maxLines = 100_000,
    private ansi = true,
  ) {
    this.curId = this.nextId++;
  }

  /** Completed lines plus the line being written (always at least one line). */
  lines(): ScreenLine[] {
    return [...this.done, cellsToLine(this.curId, this.cur)];
  }

  lineCount(): number {
    return this.done.length + 1;
  }

  /** Line i (0 = oldest kept); the last index is the line being written. */
  line(i: number): ScreenLine | undefined {
    if (i < this.done.length) return this.done[i];
    if (i === this.done.length) return cellsToLine(this.curId, this.cur);
    return undefined;
  }

  /** True when nothing has been written. */
  isEmpty(): boolean {
    return this.done.length === 0 && this.cur.length === 0;
  }

  clear() {
    this.done = [];
    this.cur = [];
    this.col = 0;
    this.curId = this.nextId++;
    this.streams = { rx: newStream(), tx: newStream() };
    this.version++;
  }

  feed(bytes: Uint8Array, dir: "rx" | "tx") {
    const st = this.streams[dir];
    const tx = dir === "tx";
    let s = st.esc + st.decoder.decode(bytes, { stream: true });
    st.esc = "";
    const n = s.length;
    let i = 0;
    while (i < n) {
      const ch = s[i];
      const code = ch.charCodeAt(0);
      if (ch === ESC) {
        const consumed = this.escape(s, i, st);
        if (consumed < 0) {
          st.esc = s.slice(i); // incomplete: wait for more bytes
          break;
        }
        i += consumed;
        continue;
      }
      if (ch === "\n") this.newline();
      else if (ch === "\r") this.col = 0;
      else if (ch === "\b" || code === 0x7f)
        this.col = Math.max(0, this.col - 1);
      else if (ch === "\t") {
        const next = (Math.floor(this.col / 8) + 1) * 8;
        while (this.col < next) this.put(" ", st, tx);
      } else if (code < 0x20 || (code >= 0x80 && code < 0xa0)) {
        // other control characters are not printed
      } else {
        // keep surrogate pairs together
        if (code >= 0xd800 && code <= 0xdbff && i + 1 < n) {
          this.put(ch + s[i + 1], st, tx);
          i += 2;
          continue;
        }
        this.put(ch, st, tx);
      }
      i++;
    }
    s = "";
    this.version++;
  }

  private put(ch: string, st: StreamState, tx: boolean) {
    const cell: Cell = {
      ch,
      style: this.ansi ? styleOrNull(st.style) : null,
      tx,
    };
    if (this.col < this.cur.length) this.cur[this.col] = cell;
    else {
      while (this.cur.length < this.col)
        this.cur.push({ ch: " ", style: null, tx });
      this.cur.push(cell);
    }
    this.col++;
    if (this.cur.length >= MAX_LINE_CELLS) this.newline(); // runaway line without \n
  }

  private newline() {
    this.done.push(cellsToLine(this.curId, this.cur));
    this.cur = [];
    this.col = 0;
    this.curId = this.nextId++;
    const over = this.done.length + 1 - this.maxLines;
    if (over > 0) {
      this.done.splice(0, over);
      this.trimmed += over;
    }
  }

  /** Handle an escape sequence at s[i]. Returns chars consumed, or -1 if incomplete. */
  private escape(s: string, i: number, st: StreamState): number {
    if (i + 1 >= s.length) return -1;
    const next = s[i + 1];
    if (next === "[") {
      let j = i + 2;
      while (j < s.length && s.charCodeAt(j) >= 0x30 && s.charCodeAt(j) <= 0x3f)
        j++;
      const paramEnd = j;
      while (j < s.length && s.charCodeAt(j) >= 0x20 && s.charCodeAt(j) <= 0x2f)
        j++;
      if (j >= s.length) return s.length - i > 64 ? 2 : -1; // give up on absurdly long junk
      const final = s[j];
      const raw = s.slice(i + 2, paramEnd);
      if (final === "m") {
        if (this.ansi) {
          const params =
            raw === ""
              ? []
              : raw
                  .split(/[;:]/)
                  .map((x) => (x === "" ? 0 : parseInt(x, 10) || 0));
          st.style = applySgr(st.style, params);
        }
      } else if (final === "K") {
        const mode = raw === "" ? 0 : parseInt(raw, 10) || 0;
        if (mode === 0) this.cur.length = Math.min(this.cur.length, this.col);
        else if (mode === 2) {
          this.cur = [];
        }
      } else if (final === "G") {
        this.col = Math.max(0, (parseInt(raw, 10) || 1) - 1);
      } else if (final === "D") {
        this.col = Math.max(0, this.col - (parseInt(raw, 10) || 1));
      } else if (final === "C") {
        this.col += parseInt(raw, 10) || 1;
      }
      return j + 1 - i;
    }
    if (next === "]") {
      // OSC: terminated by BEL or ESC \
      for (let j = i + 2; j < s.length; j++) {
        if (s[j] === "\x07") return j + 1 - i;
        if (s[j] === ESC && s[j + 1] === "\\") return j + 2 - i;
      }
      return s.length - i > 4096 ? 2 : -1;
    }
    return 2; // two-byte escape (ESC c, ESC M, ...): ignore
  }
}
