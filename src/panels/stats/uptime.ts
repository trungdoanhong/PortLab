// Tracks when each session became connected (SessionInfo carries no timestamp).
// Installed at import time so it sees state changes even while no panel is open.
import type { SessionId } from "../../api/types";
import { onCoreEvent } from "../../store/events";

const connectedAt = new Map<SessionId, number>();

onCoreEvent("state", (e) => {
  if (e.state === "connected") {
    if (!connectedAt.has(e.session)) connectedAt.set(e.session, Date.now());
  } else {
    connectedAt.delete(e.session);
  }
});

/** ms timestamp of the current connection; seeds with `now` if unknown and connected. */
export function connectedSince(session: SessionId, isConnected: boolean): number | null {
  if (!isConnected) return null;
  let at = connectedAt.get(session);
  if (at == null) {
    at = Date.now();
    connectedAt.set(session, at);
  }
  return at;
}
