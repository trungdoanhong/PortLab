// What to call a port in the UI: the user's name for the device if there is one.
import type { PortInfo } from "../api/types";

export function portDisplayName(
  p: Pick<PortInfo, "alias" | "friendlyName">,
): string {
  const a = p.alias?.trim();
  return a ? a : p.friendlyName;
}

export const MAX_ALIAS_LEN = 64;
export const MAX_NOTE_LEN = 500;

/** Inline validation for the rename form; null = OK. */
export function aliasError(name: string): "tooLong" | "control" | null {
  if ([...name.trim()].length > MAX_ALIAS_LEN) return "tooLong";
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f]/.test(name)) return "control";
  return null;
}
