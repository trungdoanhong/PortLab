// Small browser/Tauri helpers for the AI control UI.
import { isTauri } from "../../api";

export const MCP_DOCS_URL = "https://github.com/trungdoanhong/PortLab/blob/main/docs/mcp.md";

/** Open a URL in the system browser (opener plugin in Tauri, a new tab in the browser). */
export async function openExternal(url: string) {
  if (isTauri) {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
      return;
    } catch {
      /* fall back */
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

/** Copy text to the clipboard; resolves false when no clipboard is available. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      ta.remove();
      return ok;
    } catch {
      return false;
    }
  }
}
