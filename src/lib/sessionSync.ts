// Pure logic for adopting sessions opened outside this window (e.g. by an AI assistant
// over MCP): which events reference a session, which backend sessions become tabs, and
// how a log backfill merges with frames that already streamed in.
import type { CoreEvent, SessionId, SessionInfo } from "../api/types";
import type { FrameEntry } from "../store/frames";

/** Session an event belongs to, if any. */
export function eventSessionId(e: CoreEvent): SessionId | null {
  switch (e.kind) {
    case "frame":
    case "state":
    case "peerConnected":
    case "peerDisconnected":
    case "signals":
    case "stats":
    case "ruleFired":
    case "notice":
      return e.session;
    case "error":
      return e.session ?? null;
    default:
      return null;
  }
}

/** Ids referenced by a batch that are neither known (tabs) nor ignored, in first-seen order. */
export function unknownSessionIds(
  batch: readonly CoreEvent[],
  isKnown: (id: SessionId) => boolean,
  ignored: ReadonlySet<SessionId>,
): SessionId[] {
  const out: SessionId[] = [];
  const seen = new Set<SessionId>();
  for (const e of batch) {
    const id = eventSessionId(e);
    if (id == null || seen.has(id)) continue;
    seen.add(id);
    if (!isKnown(id) && !ignored.has(id)) out.push(id);
  }
  return out;
}

/**
 * Backend sessions to add as tabs: not already a tab, not dismissed by the user (closed tab,
 * replaced by a reconnect), and not already closed. Keeps backend order (ascending id).
 */
export function sessionsToAdopt(
  infos: readonly SessionInfo[],
  isKnown: (id: SessionId) => boolean,
  ignored: ReadonlySet<SessionId>,
): SessionInfo[] {
  return infos
    .filter((i) => !isKnown(i.id) && !ignored.has(i.id) && i.state !== "closed")
    .slice()
    .sort((a, b) => a.id - b.id);
}

/**
 * Union of frames already buffered from the event stream and a log backfill, ordered by
 * seq, without duplicates (the stream wins for equal seq).
 */
export function mergeFrameLists(streamed: readonly FrameEntry[], backfill: readonly FrameEntry[]): FrameEntry[] {
  const bySeq = new Map<number, FrameEntry>();
  for (const f of backfill) bySeq.set(f.seq, f);
  for (const f of streamed) bySeq.set(f.seq, f);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq);
}

/**
 * An adopted session takes focus only when the user has nothing else open and is looking at
 * the start screen; otherwise it appears as a background tab.
 */
export function shouldFocusAdopted(app: { screen: "start" | "session"; order: readonly SessionId[] }): boolean {
  return app.screen === "start" && app.order.length === 0;
}
