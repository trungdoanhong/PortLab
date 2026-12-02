// File dialogs via @tauri-apps/plugin-dialog. In a plain browser (mock backend) a fake
// path is returned so the flows can still be exercised.
import { isTauri } from "../api";

export interface DialogFilter {
  name: string;
  extensions: string[];
}

export async function pickSavePath(defaultName: string, filters?: DialogFilter[]): Promise<string | null> {
  if (!isTauri) return `/mock/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath: defaultName, filters })) ?? null;
}

export async function pickOpenPath(filters?: DialogFilter[]): Promise<string | null> {
  if (!isTauri) return "/mock/firmware.bin";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters });
  return typeof r === "string" ? r : null;
}
