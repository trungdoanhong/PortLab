// Commands addressed to a session's terminal view (from shortcuts, palette, header buttons).
import type { SessionId } from "../api/types";

export type TerminalCommand = "find" | "focusInput" | "scrollEnd";

const subs = new Map<SessionId, Set<(cmd: TerminalCommand) => void>>();

export function sendTerminalCommand(id: SessionId, cmd: TerminalCommand) {
  subs.get(id)?.forEach((cb) => cb(cmd));
}

export function onTerminalCommand(id: SessionId, cb: (cmd: TerminalCommand) => void): () => void {
  let set = subs.get(id);
  if (!set) subs.set(id, (set = new Set()));
  set.add(cb);
  return () => set!.delete(cb);
}
