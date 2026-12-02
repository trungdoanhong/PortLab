import { isCoreError } from "../../api/types";
import { t } from "../../i18n";

/** Codes whose backend message carries the useful detail (bad regex, script error…). */
const WITH_DETAIL = new Set(["invalidConfig", "invalidInput", "script", "io", "notFound"]);

/** Friendly, translated text for any rejected command, using ui-core's `err.<code>`
 *  texts (src/i18n/core.ts); falls back to the raw message. */
export function errorText(e: unknown): string {
  if (isCoreError(e)) {
    const key = `err.${e.code}`;
    const friendly = t(key, { message: e.message });
    if (friendly === key) return e.message || e.code;
    if (WITH_DETAIL.has(e.code) && e.message && !friendly.includes(e.message)) return `${friendly} ${e.message}`;
    return friendly;
  }
  if (e instanceof Error) return e.message;
  return String(e);
}
