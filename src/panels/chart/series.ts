// Column store for chart samples: shared time axis + up to MAX_SERIES value columns.
import { MAX_SERIES, type Sample } from "./extract";

export class SeriesStore {
  names: string[] = [];
  t: number[] = [];
  cols: (number | null)[][] = [];
  /** Bumps whenever the set of series changes (chart must be rebuilt). */
  shape = 0;
  /** Bumps on every append / clear. */
  version = 0;

  constructor(public maxPoints = 200_000) {}

  /** Append one row; `ts` in seconds. Returns true if anything was stored. */
  push(ts: number, samples: Sample[]): boolean {
    if (samples.length === 0) return false;
    const row: (number | null)[] = new Array(this.names.length).fill(null);
    let any = false;
    for (const s of samples) {
      let i = this.names.indexOf(s.name);
      if (i < 0) {
        if (this.names.length >= MAX_SERIES) continue;
        i = this.names.length;
        this.names.push(s.name);
        this.cols.push(new Array(this.t.length).fill(null));
        row.push(null);
        this.shape++;
      }
      row[i] = s.value;
      any = true;
    }
    if (!any) return false;
    this.t.push(ts);
    for (let i = 0; i < this.cols.length; i++) this.cols[i].push(row[i] ?? null);
    if (this.t.length > this.maxPoints) {
      const drop = Math.ceil(this.maxPoints * 0.1);
      this.t.splice(0, drop);
      for (const c of this.cols) c.splice(0, drop);
    }
    this.version++;
    return true;
  }

  get length() {
    return this.t.length;
  }

  /** Index of the first point with t >= from (binary search). */
  indexFrom(from: number): number {
    let lo = 0;
    let hi = this.t.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.t[mid] < from) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /** Data for the last `seconds` (relative to the newest point), or everything. */
  window(seconds: number | null): [number[], ...(number | null)[][]] {
    const start = seconds == null || this.t.length === 0 ? 0 : this.indexFrom(this.t[this.t.length - 1] - seconds);
    return [this.t.slice(start), ...this.cols.map((c) => c.slice(start))];
  }

  last(i: number): number | null {
    const c = this.cols[i];
    if (!c) return null;
    for (let k = c.length - 1; k >= 0 && k >= c.length - 500; k--) if (c[k] != null) return c[k];
    return null;
  }

  clear() {
    this.names = [];
    this.t = [];
    this.cols = [];
    this.shape++;
    this.version++;
  }

  toCSV(): string {
    const esc = (s: string) => (/[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);
    const lines = [["time", "unix_s", ...this.names].map(esc).join(",")];
    for (let r = 0; r < this.t.length; r++) {
      const ts = this.t[r];
      const cells = [new Date(ts * 1000).toISOString(), ts.toFixed(6)];
      for (const c of this.cols) cells.push(c[r] == null ? "" : String(c[r]));
      lines.push(cells.join(","));
    }
    return lines.join("\n") + "\n";
  }
}
