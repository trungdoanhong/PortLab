// Bridge between the outside world (palette commands, plugins, ui-core) and the
// mounted <PanelHost> of each session. Actions for a session whose host is not
// mounted yet are queued and applied when it mounts.

import type { SessionId } from "../api/types";
import { useApp } from "../store/app";

export interface HostController {
  /** Add (or focus, if already open) a panel by registry id. */
  add(panelId: string): void;
  openLibrary(): void;
  /** Remove every panel except the terminal. */
  reset(): void;
  isOpen(panelId: string): boolean;
}

type Action = (c: HostController) => void;

const controllers = new Map<SessionId, HostController>();
const pending = new Map<SessionId, Action[]>();

export function registerHost(session: SessionId, c: HostController): () => void {
  controllers.set(session, c);
  const queued = pending.get(session);
  if (queued) {
    pending.delete(session);
    queued.forEach((a) => a(c));
  }
  return () => {
    if (controllers.get(session) === c) controllers.delete(session);
  };
}

function withHost(session: SessionId | null | undefined, action: Action) {
  const id = session ?? useApp.getState().activeSessionId;
  if (id == null) return false;
  const c = controllers.get(id);
  if (c) action(c);
  else pending.set(id, [...(pending.get(id) ?? []), action]);
  return true;
}

/** Open a panel in a session (default: the active session). */
export function openPanel(panelId: string, session?: SessionId | null): boolean {
  return withHost(session, (c) => c.add(panelId));
}

export function openPanelLibrary(session?: SessionId | null): boolean {
  return withHost(session, (c) => c.openLibrary());
}

export function resetPanels(session?: SessionId | null): boolean {
  return withHost(session, (c) => c.reset());
}

export function isPanelOpen(panelId: string, session?: SessionId | null): boolean {
  const id = session ?? useApp.getState().activeSessionId;
  return id != null && !!controllers.get(id)?.isOpen(panelId);
}

/** True when a session screen is showing (palette commands that need a session). */
export function hasActiveSession(): boolean {
  const s = useApp.getState();
  return s.screen === "session" && s.activeSessionId != null && !!s.sessions[s.activeSessionId];
}
