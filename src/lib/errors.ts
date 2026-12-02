// Plain-language error messages keyed by ErrorCode (texts live in src/i18n/core.ts).
import { isCoreError, type ErrorCode } from "../api/types";

const KNOWN: ReadonlySet<string> = new Set<ErrorCode>([
  "portBusy",
  "permissionDenied",
  "notFound",
  "disconnected",
  "connectionRefused",
  "timeout",
  "addressInUse",
  "hostUnreachable",
  "invalidConfig",
  "invalidInput",
  "io",
  "script",
  "other",
]);

export type Translate = (key: string, vars?: Record<string, string | number>) => string;

export function errorKey(code: string): string {
  return `err.${KNOWN.has(code) ? code : "other"}`;
}

export function errorCode(e: unknown): ErrorCode {
  if (isCoreError(e) && KNOWN.has(e.code)) return e.code;
  return "other";
}

export function errorMessage(e: unknown): string {
  if (isCoreError(e)) return e.message;
  if (e instanceof Error) return e.message;
  return String(e ?? "");
}

export function currentPlatform(): "linux" | "mac" | "windows" | "other" {
  if (typeof navigator === "undefined") return "other";
  const s = `${navigator.platform ?? ""} ${navigator.userAgent ?? ""}`.toLowerCase();
  if (s.includes("mac")) return "mac";
  if (s.includes("win")) return "windows";
  if (s.includes("linux") || s.includes("x11")) return "linux";
  return "other";
}

/**
 * Friendly, translated description of any error (CoreError, Error, string).
 * Codes whose text is generic include the raw message as detail.
 */
export function describeError(
  e: unknown,
  t: Translate,
  platform: ReturnType<typeof currentPlatform> = currentPlatform(),
): string {
  const code = errorCode(e);
  const raw = errorMessage(e);
  let s = t(errorKey(code), { message: raw });
  if (code === "permissionDenied" && platform === "linux") s += " " + t("err.permissionDenied.linux");
  if ((code === "other" || code === "io" || code === "script" || code === "invalidConfig") && raw && !s.includes(raw))
    s += ` (${raw})`;
  return s;
}
