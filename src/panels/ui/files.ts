import { api, isCoreError, isTauri } from "../../api";
import { toast } from "../../store/toast";

// Text file open/save that works both in Tauri and in a plain browser.
//
// The Tauri shell ships the dialog plugin but no fs plugin, so arbitrary text files
// are read through a hidden <input type=file> (works in every webview) and written
// with a native Save dialog + the write_text_file command (download in a browser). Workspace files use the dedicated
// load/save commands instead (see src/workspace/files.ts).

export interface OpenedFile {
  name: string;
  text: string;
}

export function openTextFile(accept: string): Promise<OpenedFile | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.style.display = "none";
    let settled = false;
    const done = (v: OpenedFile | null) => {
      if (settled) return;
      settled = true;
      input.remove();
      resolve(v);
    };
    input.addEventListener("change", () => {
      const file = input.files?.[0];
      if (!file) return done(null);
      const reader = new FileReader();
      reader.onload = () => done({ name: file.name, text: String(reader.result ?? "") });
      reader.onerror = () => done(null);
      reader.readAsText(file);
    });
    input.addEventListener("cancel", () => done(null));
    document.body.appendChild(input);
    input.click();
  });
}

/** In Tauri: native Save dialog + write_text_file. In a browser: a download. */
export async function saveTextFile(name: string, text: string, mime = "text/plain"): Promise<void> {
  if (isTauri) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const ext = name.includes(".") ? name.split(".").pop()! : "txt";
    try {
      const path = await save({ defaultPath: name, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
      if (path) await api.writeTextFile(path, text);
    } catch (e) {
      toast(isCoreError(e) ? e.message : String(e), "error");
    }
    return;
  }
  const blob = new Blob([text], { type: `${mime};charset=utf-8` });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.style.display = "none";
  document.body.appendChild(a);
  a.click();
  window.setTimeout(() => {
    a.remove();
    URL.revokeObjectURL(url);
  }, 1000);
}

export function safeFileName(name: string, fallback = "portlab"): string {
  const cleaned = name.replace(/[\\/:*?"<>|]+/g, "-").replace(/\s+/g, " ").trim();
  return cleaned || fallback;
}
