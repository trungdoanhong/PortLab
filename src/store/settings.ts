// Default settings + applying settings to the document (theme, language, font size).
import type { AppSettings } from "../api/types";
import { setLanguage } from "../i18n";
import { frames } from "./frames";

export const DEFAULT_SETTINGS: AppSettings = {
  theme: "system",
  language: "en",
  maxLogFrames: 100_000,
  defaultFraming: { mode: "delimiter", delimiter: [0x0a], include: true, timeoutMs: 50 },
  defaultView: { mode: "ascii", timestamps: "absolute", ansiColors: true, showTx: true },
  checkUpdates: true,
  fontSize: 13,
  lastWorkspace: null,
  mcpEnabled: false,
  mcpPort: 47820,
};

export function applySettings(s: AppSettings) {
  setLanguage(s.language);
  frames.setCapacity(s.maxLogFrames);
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  if (s.theme === "light" || s.theme === "dark") root.setAttribute("data-theme", s.theme);
  else root.removeAttribute("data-theme");
  root.lang = s.language;
  const size = Math.min(24, Math.max(9, Math.round(s.fontSize || 13)));
  root.style.setProperty("--font-size-log", `${size}px`);
}
