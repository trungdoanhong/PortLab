// Update check / install (Tauri updater plugin), plus the non-blocking
// "Có bản cập nhật" notice driven by the shell's `updater://available` event.
import { flushAutosave } from "../../workspace/autosave";
import { useEffect, useState } from "react";
import { create } from "zustand";
import { IconDownload, IconX } from "@tabler/icons-react";
import { isTauri } from "../../api";
import { useT } from "../../i18n";
import { errorText } from "../../panels/ui/errors";

export type CheckResult =
  | { kind: "unavailable" }
  | { kind: "upToDate" }
  | { kind: "available"; version: string; notes?: string | null }
  | { kind: "error"; message: string };

export async function checkForUpdate(): Promise<CheckResult> {
  if (!isTauri) return { kind: "unavailable" };
  try {
    const { check } = await import("@tauri-apps/plugin-updater");
    const update = await check();
    if (!update) return { kind: "upToDate" };
    return {
      kind: "available",
      version: update.version,
      notes: update.body ?? null,
    };
  } catch (e) {
    return { kind: "error", message: errorText(e) };
  }
}

/** Download + install the pending update, then relaunch. Throws on failure. */
export async function installUpdate(
  onProgress?: (pct: number | null) => void,
): Promise<void> {
  const { check } = await import("@tauri-apps/plugin-updater");
  const update = await check();
  if (!update) throw new Error("no update");
  let total = 0;
  let done = 0;
  await update.downloadAndInstall((ev) => {
    if (ev.event === "Started") total = ev.data.contentLength ?? 0;
    else if (ev.event === "Progress") {
      done += ev.data.chunkLength;
      onProgress?.(
        total > 0 ? Math.min(100, Math.round((done / total) * 100)) : null,
      );
    }
  });
  const { relaunch } = await import("@tauri-apps/plugin-process");
  await flushAutosave(); // don't lose the last workspace edits across the restart
  await relaunch();
}

interface AvailableState {
  info: {
    version: string;
    currentVersion?: string;
    notes?: string | null;
  } | null;
  dismissed: boolean;
}
export const useUpdateAvailable = create<AvailableState>()(() => ({
  info: null,
  dismissed: false,
}));

let listening = false;
/** Listen to the shell's background check (no-op outside Tauri). */
export function listenForUpdates() {
  if (!isTauri || listening) return;
  listening = true;
  import("@tauri-apps/api/event")
    .then(({ listen }) =>
      listen<{
        version: string;
        currentVersion?: string;
        notes?: string | null;
      }>("updater://available", (e) => {
        useUpdateAvailable.setState({ info: e.payload, dismissed: false });
      }),
    )
    .catch(() => {
      listening = false;
    });
}

export function UpdateNotice() {
  const t = useT();
  const info = useUpdateAvailable((s) => s.info);
  const dismissed = useUpdateAvailable((s) => s.dismissed);
  const [busy, setBusy] = useState(false);
  const [pct, setPct] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => listenForUpdates(), []);

  if (!info || dismissed) return null;
  const install = async () => {
    setBusy(true);
    setError(null);
    try {
      await installUpdate(setPct);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };
  return (
    <div className="pp-update" role="status">
      <IconDownload size={16} className="pp-update-icon" />
      <div className="pp-update-text">
        <div className="pp-update-title">
          {t("update.available", { version: info.version })}
        </div>
        <div className="pp-update-sub">
          {error ? (
            <span className="pp-update-err">
              {t("update.failed", { error })}
            </span>
          ) : busy ? (
            pct != null ? (
              t("update.downloadingPct", { pct })
            ) : (
              t("update.downloading")
            )
          ) : info.currentVersion ? (
            t("update.current", { version: info.currentVersion })
          ) : (
            t("update.hint")
          )}
        </div>
      </div>
      <button
        className="pp-btn pp-btn-sm pp-btn-primary"
        disabled={busy}
        onClick={() => void install()}
      >
        {t("update.install")}
      </button>
      <button
        className="pp-icon-btn"
        aria-label={t("pc.close")}
        title={t("update.later")}
        disabled={busy}
        onClick={() => useUpdateAvailable.setState({ dismissed: true })}
      >
        <IconX size={14} />
      </button>
    </div>
  );
}
