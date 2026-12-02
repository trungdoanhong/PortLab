// Rendering helpers for log rows (text caches, ASCII/ANSI spans, peer colors).
import type { ReactNode } from "react";
import type { FrameEntry } from "../../store/frames";
import { asciiTokens, bytesToText, toHex } from "../../lib/bytes";
import { ansiClass, ansiInline, hasEsc, parseAnsi } from "../../lib/ansi";

const textCache = new WeakMap<FrameEntry, string>();
const plainCache = new WeakMap<FrameEntry, string>();
const uidCache = new WeakMap<FrameEntry, number>();
let nextUid = 1;

/** Stable key for a frame object (seq can repeat after a reconnect). */
export function frameUid(f: FrameEntry): number {
  let id = uidCache.get(f);
  if (id === undefined) uidCache.set(f, (id = nextUid++));
  return id;
}

/** Escaped single-line text of a frame (search, copy, highlight). */
export function frameText(f: FrameEntry): string {
  let s = textCache.get(f);
  if (s === undefined) textCache.set(f, (s = bytesToText(f.bytes)));
  return s;
}

/** Text with ANSI sequences removed (used when ANSI rendering is on). */
export function framePlainText(f: FrameEntry): string {
  if (!hasEsc(f.bytes)) return frameText(f);
  let s = plainCache.get(f);
  if (s === undefined) {
    s = "";
    for (const r of parseAnsi(f.bytes)) s += bytesToText(r.bytes);
    plainCache.set(f, s);
  }
  return s;
}

export function frameHex(f: FrameEntry): string {
  return toHex(f.bytes);
}

function tokensToNodes(bytes: Uint8Array, keyBase: string): ReactNode[] {
  return asciiTokens(bytes).map((t, i) =>
    t.esc ? (
      <span key={keyBase + i} className="esc">
        {t.text}
      </span>
    ) : (
      t.text
    ),
  );
}

export function renderAscii(f: FrameEntry, ansi: boolean): ReactNode {
  if (ansi && hasEsc(f.bytes)) {
    return parseAnsi(f.bytes).map((run, i) =>
      run.style ? (
        <span key={i} className={ansiClass(run.style)} style={ansiInline(run.style)}>
          {tokensToNodes(run.bytes, `${i}-`)}
        </span>
      ) : (
        <span key={i}>{tokensToNodes(run.bytes, `${i}-`)}</span>
      ),
    );
  }
  return tokensToNodes(f.bytes, "");
}

const PEER_COLORS = ["accent", "purple", "teal", "pink", "warning"] as const;
export function peerColor(peer: string): (typeof PEER_COLORS)[number] {
  let h = 0;
  for (let i = 0; i < peer.length; i++) h = (h * 31 + peer.charCodeAt(i)) | 0;
  return PEER_COLORS[Math.abs(h) % PEER_COLORS.length];
}
