// Tiny i18n runtime shared by all UI modules. Dictionaries are split by owner:
//   core.ts   (ui-core)   — screens, terminal, errors, common words
//   panels.ts (ui-panels) — panels, palette, workspace, settings
//   mcp.ts               — AI control (MCP): settings section, activity chip, tab badge
//   monitor.ts           — Monitor (serial proxy / hardware tap)
//   share.ts             — Port sharing (COM ⇄ network) and startup sessions
// Keys are dotted: "start.title", "panel.macro.add". Vars: t("x", { n: 3 }) with "{n}" in text.

import { useApp } from "../store/app";
import type { Language } from "../api/types";
import { core } from "./core";
import { panels } from "./panels";
import { mcp } from "./mcp";
import { monitor } from "./monitor";
import { share } from "./share";

export type Dict = Record<string, string>;
const dicts: Record<Language, Dict> = {
  vi: { ...core.vi, ...panels.vi, ...mcp.vi, ...monitor.vi, ...share.vi },
  en: { ...core.en, ...panels.en, ...mcp.en, ...monitor.en, ...share.en },
};

let current: Language = "en";
export function setLanguage(lang: Language) {
  current = lang;
}
export function getLanguage(): Language {
  return current;
}

export function t(key: string, vars?: Record<string, string | number>): string {
  let s = dicts[current][key] ?? dicts.en[key] ?? dicts.vi[key] ?? key;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** Hook: re-renders when the language setting changes. */
export function useT() {
  const lang = useApp((s) => s.settings?.language ?? "en");
  if (lang !== current) current = lang;
  return t;
}
