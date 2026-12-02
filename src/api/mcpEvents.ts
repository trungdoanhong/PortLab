// AI activity stream (one entry per MCP tool call). In Tauri this is the shell's
// `mcp://activity` event; in the browser the mock backend emits the same payloads.
import { isTauri } from "./index";
import { mockOnMcpActivity } from "./mock";
import type { McpActivity } from "./types";

/** Subscribe to AI activity. Returns an unsubscribe function (safe to call any time). */
export function onMcpActivity(cb: (a: McpActivity) => void): () => void {
  if (!isTauri) return mockOnMcpActivity(cb);
  let off: (() => void) | null = null;
  let cancelled = false;
  import("@tauri-apps/api/event")
    .then(({ listen }) => listen<McpActivity>("mcp://activity", (e) => cb(e.payload)))
    .then((un) => {
      if (cancelled) un();
      else off = un;
    })
    .catch((e) => console.error("mcp://activity listen failed", e));
  return () => {
    cancelled = true;
    off?.();
    off = null;
  };
}
