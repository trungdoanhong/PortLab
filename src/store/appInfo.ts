// Backend app info (version, OS), fetched once and shared.
import { useEffect, useState } from "react";
import { api, type AppInfo } from "../api";
import { currentPlatform } from "../lib/errors";
import { osFamily, type OsFamily } from "../lib/monitor";

let cached: AppInfo | null = null;
let pending: Promise<AppInfo | null> | null = null;

export function loadAppInfo(): Promise<AppInfo | null> {
  if (cached) return Promise.resolve(cached);
  pending ??= api
    .appInfo()
    .then((i) => (cached = i))
    .catch(() => null);
  return pending;
}

function fallbackOs(): OsFamily {
  const p = currentPlatform();
  return p === "mac" ? "mac" : p === "windows" ? "windows" : p === "linux" ? "linux" : "other";
}

/** OS the backend runs on ("mac" until known, guessed from the webview). */
export function useAppOs(): OsFamily {
  const [os, setOs] = useState<OsFamily>(() => (cached ? osFamily(cached.os) : fallbackOs()));
  useEffect(() => {
    let alive = true;
    void loadAppInfo().then((i) => {
      if (alive && i) setOs(osFamily(i.os));
    });
    return () => {
      alive = false;
    };
  }, []);
  return os;
}
