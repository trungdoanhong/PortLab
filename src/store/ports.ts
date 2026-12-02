// Naming devices ("Bench PLC") so they are recognised next time.
import { api, isCoreError, type PortInfo } from "../api";
import { t } from "../i18n";
import { useApp } from "./app";
import { toast } from "./toast";

/** Save (or with an empty name, remove) the name of the device on `port`. */
export async function renamePort(
  port: string,
  name: string,
  note: string,
): Promise<PortInfo | null> {
  try {
    const info = await api.setPortAlias(
      port,
      name.trim() || null,
      note.trim() || null,
    );
    const { ports, setPorts } = useApp.getState();
    if (ports.some((p) => p.name === info.name))
      setPorts(ports.map((p) => (p.name === info.name ? info : p)));
    toast(
      info.alias
        ? t("start.renamed", { name: info.alias })
        : t("start.nameRemoved"),
      "success",
    );
    return info;
  } catch (e) {
    toast(isCoreError(e) ? e.message : String(e), "error");
    return null;
  }
}

/** Re-read ports (e.g. after an AI renamed one over MCP). */
export async function refreshPorts() {
  try {
    useApp.getState().setPorts(await api.listPorts());
  } catch {
    /* keep the current list */
  }
}
