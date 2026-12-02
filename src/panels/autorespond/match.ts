// Client-side preview of auto-response matching ("thử với dữ liệu mẫu").
// Mirrors the backend rules: text = substring, regex = JS-compatible regex,
// hex = byte sequence; regex captures fill $1 / ${name} when useCaptures.
import type { AutoResponseRule } from "../../api/types";

/** Parse "AT\r\n" / "\x02DATA\x03" style input into bytes. */
export function parseEscaped(s: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "\\" && i + 1 < s.length) {
      const n = s[i + 1];
      const simple: Record<string, number> = { r: 13, n: 10, t: 9, "0": 0, "\\": 92, e: 27 };
      if (n in simple) {
        out.push(simple[n]);
        i++;
        continue;
      }
      if (n === "x" && /^[0-9a-fA-F]{2}$/.test(s.slice(i + 2, i + 4))) {
        out.push(parseInt(s.slice(i + 2, i + 4), 16));
        i += 3;
        continue;
      }
    }
    const code = c.charCodeAt(0);
    if (code < 0x80) out.push(code);
    else for (const b of new TextEncoder().encode(c)) out.push(b);
  }
  return new Uint8Array(out);
}

export function parseHex(s: string): Uint8Array | null {
  const clean = s.replace(/0x/gi, "").replace(/[\s,;:]/g, "");
  if (clean.length === 0 || clean.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(clean)) return null;
  const out = new Uint8Array(clean.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  return out;
}

function indexOfBytes(hay: Uint8Array, needle: Uint8Array): number {
  outer: for (let i = 0; i + needle.length <= hay.length; i++) {
    for (let j = 0; j < needle.length; j++) if (hay[i + j] !== needle[j]) continue outer;
    return i;
  }
  return -1;
}

function latin1(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(bytes[i]);
  return s;
}

export function patternError(rule: Pick<AutoResponseRule, "pattern" | "kind">): string | null {
  if (!rule.pattern) return "empty";
  if (rule.kind === "regex") {
    try {
      new RegExp(rule.pattern);
    } catch (e) {
      return e instanceof Error ? e.message : String(e);
    }
  }
  if (rule.kind === "hex" && !parseHex(rule.pattern)) return "hex";
  return null;
}

export function fillCaptures(template: string, m: RegExpExecArray): string {
  return template.replace(/\$\{([A-Za-z_][\w]*)\}|\$(\d{1,2})/g, (whole, name: string | undefined, num: string | undefined) => {
    if (name != null) return m.groups?.[name] ?? "";
    const i = Number(num);
    return i < m.length ? (m[i] ?? "") : whole;
  });
}

export interface TestResult {
  matched: boolean;
  /** Response data after capture substitution. */
  response?: string;
}

export function testRule(rule: AutoResponseRule, sample: Uint8Array): TestResult {
  if (patternError(rule)) return { matched: false };
  const kind = rule.kind ?? "text";
  if (kind === "hex") {
    const needle = parseHex(rule.pattern)!;
    return indexOfBytes(sample, needle) >= 0 ? { matched: true, response: rule.response.data } : { matched: false };
  }
  const text = new TextDecoder("utf-8", { fatal: false }).decode(sample);
  if (kind === "text") {
    const hit = text.includes(rule.pattern) || latin1(sample).includes(rule.pattern);
    return hit ? { matched: true, response: rule.response.data } : { matched: false };
  }
  const re = new RegExp(rule.pattern);
  const m = re.exec(text);
  if (!m) return { matched: false };
  return { matched: true, response: rule.useCaptures ? fillCaptures(rule.response.data, m) : rule.response.data };
}

/** Rules that apply to a session, in order. */
export function rulesForSession(rules: AutoResponseRule[], session: number): AutoResponseRule[] {
  return rules.filter((r) => r.enabled !== false && (r.session == null || r.session === session));
}
