// Pattern matching for highlight rules and log search (text / regex / hex with ?? wildcards).
import type { HighlightColor, HighlightRule, MatchKind } from "../api/types";

export type Matcher = (text: string, bytes: Uint8Array) => boolean;

/** "0D 0A ?? FF" → [13, 10, null, 255]; null for invalid input. */
export function parseHexPattern(pattern: string): (number | null)[] | null {
  const cleaned = pattern.replace(/0x/gi, "").replace(/[\s,]+/g, "");
  if (cleaned.length === 0 || cleaned.length % 2) return null;
  const out: (number | null)[] = [];
  for (let i = 0; i < cleaned.length; i += 2) {
    const pair = cleaned.substr(i, 2);
    if (pair === "??") out.push(null);
    else if (/^[0-9a-fA-F]{2}$/.test(pair)) out.push(parseInt(pair, 16));
    else return null;
  }
  return out;
}

export function bytesContain(bytes: Uint8Array, pat: (number | null)[]): boolean {
  const n = pat.length;
  if (n === 0) return false;
  outer: for (let i = 0; i + n <= bytes.length; i++) {
    for (let k = 0; k < n; k++) {
      const p = pat[k];
      if (p !== null && bytes[i + k] !== p) continue outer;
    }
    return true;
  }
  return false;
}

/**
 * Build a matcher. Text matching is case-insensitive unless `caseSensitive`.
 * Returns null when the pattern is empty or invalid (bad regex / bad hex).
 */
export function makeMatcher(pattern: string, kind: MatchKind = "text", caseSensitive = false): Matcher | null {
  if (!pattern) return null;
  if (kind === "regex") {
    let re: RegExp;
    try {
      re = new RegExp(pattern, caseSensitive ? "" : "i");
    } catch {
      return null;
    }
    return (text) => re.test(text);
  }
  if (kind === "hex") {
    const pat = parseHexPattern(pattern);
    if (!pat) return null;
    return (_text, bytes) => bytesContain(bytes, pat);
  }
  if (caseSensitive) return (text) => text.includes(pattern);
  const lower = pattern.toLowerCase();
  return (text) => text.toLowerCase().includes(lower);
}

export function isValidPattern(pattern: string, kind: MatchKind): boolean {
  return makeMatcher(pattern, kind) !== null;
}

export interface CompiledRule {
  id: string;
  color: HighlightColor;
  test: Matcher;
}

/** Compile enabled rules, skipping invalid ones. Order is preserved (first match wins). */
export function compileRules(rules: readonly HighlightRule[]): CompiledRule[] {
  const out: CompiledRule[] = [];
  for (const r of rules) {
    if (r.enabled === false) continue;
    const test = makeMatcher(r.pattern, r.kind ?? "text");
    if (test) out.push({ id: r.id, color: r.color, test });
  }
  return out;
}

export function matchHighlight(rules: readonly CompiledRule[], text: string, bytes: Uint8Array): HighlightColor | null {
  for (const r of rules) if (r.test(text, bytes)) return r.color;
  return null;
}
