// One TextScreen per session for the "Text" view, kept in sync with the frame buffer.
// Reference-counted: built when a Text view mounts, released when the last one unmounts.
import type { SessionId } from "../api/types";
import { TextScreen } from "../lib/screen";
import { frames } from "./frames";

interface Entry {
  screen: TextScreen;
  key: string;
  refs: number;
  listeners: Set<() => void>;
  unsub: () => void;
}

export interface ScreenOptions {
  ansi: boolean;
  showTx: boolean;
  maxLines: number;
}

const entries = new Map<SessionId, Entry>();

function build(session: SessionId, o: ScreenOptions): TextScreen {
  const sc = new TextScreen(o.maxLines, o.ansi);
  for (const f of frames.get(session))
    if (o.showTx || f.dir === "rx") sc.feed(f.bytes, f.dir);
  return sc;
}

function keyOf(o: ScreenOptions) {
  return `${o.ansi}|${o.showTx}|${o.maxLines}`;
}

/** Get (and retain) the screen for a session. Call the returned release() on unmount. */
export function retainScreen(
  session: SessionId,
  o: ScreenOptions,
  onChange: () => void,
): { screen: () => TextScreen; release: () => void } {
  let e = entries.get(session);
  const key = keyOf(o);
  if (!e) {
    const entry: Entry = {
      screen: build(session, o),
      key,
      refs: 0,
      listeners: new Set(),
      unsub: () => {},
    };
    const notify = () => entry.listeners.forEach((l) => l());
    const offFrames = frames.subscribe(session, (added) => {
      const showTx = entry.key.split("|")[1] === "true";
      for (const f of added)
        if (showTx || f.dir === "rx") entry.screen.feed(f.bytes, f.dir);
      notify();
    });
    const offClear = frames.onClear(session, () => {
      entry.screen.clear();
      notify();
    });
    entry.unsub = () => {
      offFrames();
      offClear();
    };
    entries.set(session, (e = entry));
  } else if (e.key !== key) {
    e.screen = build(session, o);
    e.key = key;
    e.listeners.forEach((l) => l());
  }
  const entry = e;
  entry.refs++;
  entry.listeners.add(onChange);
  let released = false;
  return {
    screen: () => entry.screen,
    release: () => {
      if (released) return;
      released = true;
      entry.listeners.delete(onChange);
      if (--entry.refs <= 0) {
        entry.unsub();
        entries.delete(session);
      }
    },
  };
}
