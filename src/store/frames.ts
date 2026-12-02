// Non-reactive per-session frame buffer (kept outside React/zustand for speed).
// Writers: the event loop (ui-core). Readers: log view, chart, decoder panels.

import type { Direction, SessionId } from "../api/types";

export interface FrameEntry {
  seq: number;
  /** µs since epoch */
  ts: number;
  dir: Direction;
  bytes: Uint8Array;
  peer?: string;
}

type Listener = (added: FrameEntry[]) => void;

const buffers = new Map<SessionId, FrameEntry[]>();
const listeners = new Map<SessionId, Set<Listener>>();
const clearListeners = new Map<SessionId, Set<() => void>>();
let capacity = 100_000;

export const frames = {
  setCapacity(n: number) {
    capacity = Math.max(1000, n);
  },
  get(session: SessionId): readonly FrameEntry[] {
    return buffers.get(session) ?? [];
  },
  append(session: SessionId, added: FrameEntry[]) {
    if (added.length === 0) return;
    let buf = buffers.get(session);
    if (!buf) {
      buf = [];
      buffers.set(session, buf);
    }
    for (const f of added) buf.push(f);
    if (buf.length > capacity) buf.splice(0, buf.length - capacity);
    listeners.get(session)?.forEach((l) => l(added));
  },
  /** Called with only the newly appended frames. Returns unsubscribe. */
  subscribe(session: SessionId, cb: Listener): () => void {
    let set = listeners.get(session);
    if (!set) {
      set = new Set();
      listeners.set(session, set);
    }
    set.add(cb);
    return () => set!.delete(cb);
  },
  onClear(session: SessionId, cb: () => void): () => void {
    let set = clearListeners.get(session);
    if (!set) {
      set = new Set();
      clearListeners.set(session, set);
    }
    set.add(cb);
    return () => set!.delete(cb);
  },
  clear(session: SessionId) {
    buffers.set(session, []);
    clearListeners.get(session)?.forEach((l) => l());
  },
  drop(session: SessionId) {
    buffers.delete(session);
    listeners.delete(session);
    clearListeners.delete(session);
  },
};
