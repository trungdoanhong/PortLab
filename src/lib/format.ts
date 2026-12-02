// Time / size formatting for the log view and status bars.

const pad2 = (n: number) => (n < 10 ? "0" : "") + n;
const pad3 = (n: number) => (n < 10 ? "00" : n < 100 ? "0" : "") + n;

/** µs since epoch → local "HH:MM:SS.mmm". */
export function formatClock(tsUs: number): string {
  const ms = Math.floor(tsUs / 1000);
  const d = new Date(ms);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}.${pad3(d.getMilliseconds())}`;
}

/** µs delta → "+0.4ms", "+12ms", "+1.234s", "+2m03s", "+1h05m". */
export function formatDelta(us: number): string {
  if (!(us > 0)) return "+0ms";
  if (us < 1000) return `+${(us / 1000).toFixed(1)}ms`;
  if (us < 1_000_000) return `+${Math.round(us / 1000)}ms`;
  const s = us / 1_000_000;
  if (s < 60) return `+${s.toFixed(3)}s`;
  const totalS = Math.floor(s);
  if (totalS < 3600) return `+${Math.floor(totalS / 60)}m${pad2(totalS % 60)}s`;
  return `+${Math.floor(totalS / 3600)}h${pad2(Math.floor((totalS % 3600) / 60))}m`;
}

/** 1536 → "1.5 KB". */
export function formatBytes(n: number): string {
  if (!(n > 0)) return "0 B";
  if (n < 1024) return `${Math.round(n)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[u]}`;
}

export function formatRate(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/s`;
}

/** "8N1" style summary. */
export function serialShort(dataBits = 8, parity: "none" | "odd" | "even" = "none", stopBits = 1): string {
  return `${dataBits}${parity === "none" ? "N" : parity === "odd" ? "O" : "E"}${stopBits}`;
}

/** Compact timestamp for file names: "20261202-104512". */
export function fileStamp(d = new Date()): string {
  return `${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}-${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}`;
}
