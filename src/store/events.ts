// Fan-out of core events to any UI module (panels listen for scriptLog, ruleFired...).
// The event loop (ui-core, src/store/eventLoop.ts) calls `dispatchCoreEvents` for every batch.

import type { CoreEvent } from "../api/types";

type Kind = CoreEvent["kind"];
type EventOf<K extends Kind> = Extract<CoreEvent, { kind: K }>;

const byKind = new Map<Kind, Set<(e: CoreEvent) => void>>();

export function onCoreEvent<K extends Kind>(kind: K, cb: (e: EventOf<K>) => void): () => void {
  let set = byKind.get(kind);
  if (!set) {
    set = new Set();
    byKind.set(kind, set);
  }
  const fn = cb as (e: CoreEvent) => void;
  set.add(fn);
  return () => set!.delete(fn);
}

export function dispatchCoreEvents(batch: CoreEvent[]) {
  for (const e of batch) byKind.get(e.kind)?.forEach((cb) => cb(e));
}
