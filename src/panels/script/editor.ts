// Pure text-editing helpers for the script <textarea>.

export interface EditResult {
  value: string;
  start: number;
  end: number;
}

const INDENT = "  ";

/** Tab: insert two spaces (or indent every selected line). Shift+Tab: outdent. */
export function indent(value: string, start: number, end: number, outdent: boolean): EditResult {
  const multi = value.slice(start, end).includes("\n");
  if (!outdent && !multi) {
    return { value: value.slice(0, start) + INDENT + value.slice(end), start: start + 2, end: start + 2 };
  }
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const block = value.slice(lineStart, end);
  const lines = block.split("\n");
  let firstDelta = 0;
  let total = 0;
  const out = lines.map((l, i) => {
    if (outdent) {
      const n = l.startsWith(INDENT) ? 2 : l.startsWith(" ") || l.startsWith("\t") ? 1 : 0;
      if (i === 0) firstDelta = -n;
      total -= n;
      return l.slice(n);
    }
    if (i === 0) firstDelta = 2;
    total += 2;
    return INDENT + l;
  });
  const next = value.slice(0, lineStart) + out.join("\n") + value.slice(end);
  const newStart = Math.max(lineStart, start + firstDelta);
  return { value: next, start: multi ? newStart : newStart, end: Math.max(newStart, end + total) };
}

/** Enter: keep the current line's indentation. */
export function newline(value: string, start: number, end: number): EditResult {
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const ws = /^[ \t]*/.exec(value.slice(lineStart, start))![0];
  const extra = /[{[(]\s*$/.test(value.slice(lineStart, start)) ? INDENT : "";
  const ins = "\n" + ws + extra;
  return { value: value.slice(0, start) + ins + value.slice(end), start: start + ins.length, end: start + ins.length };
}

export function lineCount(value: string): number {
  let n = 1;
  for (let i = 0; i < value.length; i++) if (value.charCodeAt(i) === 10) n++;
  return n;
}
