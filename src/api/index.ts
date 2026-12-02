// Import the API from here, never from commands.ts directly. Outside Tauri (plain
// browser via `npm run dev`) the mock backend is used so the UI can be developed,
// screenshotted and tested without hardware.
import { api as tauriApi, type Api } from "./commands";
import { mockApi } from "./mock";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
export const api: Api = isTauri ? tauriApi : mockApi;
export * from "./types";
