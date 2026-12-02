// @vitest-environment node
import { describe, expect, it } from "vitest";
import type { CoreEvent, SessionInfo, SessionState } from "../api/types";
import type { FrameEntry } from "../store/frames";
import { eventSessionId, mergeFrameLists, sessionsToAdopt, shouldFocusAdopted, unknownSessionIds } from "./sessionSync";

const stats = { txBytes: 0, rxBytes: 0, txFrames: 0, rxFrames: 0, errors: 0, txRate: 0, rxRate: 0 };
const info = (id: number, state: SessionState = "connected"): SessionInfo => ({
  id,
  name: `S${id}`,
  config: { transport: { type: "serial", port: `COM${id}`, baud: 115200 } },
  state,
  stats,
  peers: [],
});
const fe = (seq: number, tag = ""): FrameEntry => ({ seq, ts: seq, dir: "rx", bytes: new TextEncoder().encode(tag || String(seq)) });

describe("eventSessionId", () => {
  it("extracts the session of session-scoped events only", () => {
    expect(eventSessionId({ kind: "frame", session: 3, seq: 1, ts: 0, dir: "rx", data: "" })).toBe(3);
    expect(eventSessionId({ kind: "state", session: 4, state: "connected" })).toBe(4);
    expect(eventSessionId({ kind: "peerConnected", session: 5, peer: "a" })).toBe(5);
    expect(eventSessionId({ kind: "stats", session: 6, stats })).toBe(6);
    expect(eventSessionId({ kind: "error", session: null, code: "other", message: "x" })).toBeNull();
    expect(eventSessionId({ kind: "error", session: 8, code: "io", message: "x" })).toBe(8);
    expect(eventSessionId({ kind: "portRemoved", name: "COM3" })).toBeNull();
    expect(eventSessionId({ kind: "repeatDone", job: 1 })).toBeNull();
  });
});

describe("unknownSessionIds", () => {
  it("lists each unknown, non-ignored id once in first-seen order", () => {
    const batch: CoreEvent[] = [
      { kind: "state", session: 9, state: "connecting" },
      { kind: "frame", session: 1, seq: 1, ts: 0, dir: "rx", data: "" },
      { kind: "frame", session: 9, seq: 1, ts: 0, dir: "rx", data: "" },
      { kind: "stats", session: 7, stats },
      { kind: "state", session: 4, state: "closed" },
      { kind: "portAdded", port: { name: "COM9", kind: "usb", friendlyName: "x" } },
    ];
    const known = new Set([1]);
    expect(unknownSessionIds(batch, (id) => known.has(id), new Set([4]))).toEqual([9, 7]);
    expect(unknownSessionIds([], () => false, new Set())).toEqual([]);
  });
});

describe("sessionsToAdopt", () => {
  it("skips tabs we have, dismissed ids and closed sessions; sorts by id", () => {
    const infos = [info(5), info(2), info(3, "closed"), info(4), info(6, "error")];
    const known = new Set([2]);
    const out = sessionsToAdopt(infos, (id) => known.has(id), new Set([4]));
    expect(out.map((i) => i.id)).toEqual([5, 6]);
  });
});

describe("mergeFrameLists", () => {
  it("prepends backfilled history to frames that already streamed in", () => {
    const streamed = [fe(4, "live4"), fe(5, "live5")];
    const backfill = [fe(1), fe(2), fe(3), fe(4, "old4")];
    const merged = mergeFrameLists(streamed, backfill);
    expect(merged.map((f) => f.seq)).toEqual([1, 2, 3, 4, 5]);
    expect(new TextDecoder().decode(merged[3].bytes)).toBe("live4");
  });

  it("handles empty sides and a backfill newer than the stream", () => {
    expect(mergeFrameLists([], [fe(2), fe(1)]).map((f) => f.seq)).toEqual([1, 2]);
    expect(mergeFrameLists([fe(1)], []).map((f) => f.seq)).toEqual([1]);
    expect(mergeFrameLists([fe(3)], [fe(1), fe(2), fe(3), fe(4)]).map((f) => f.seq)).toEqual([1, 2, 3, 4]);
  });
});

describe("shouldFocusAdopted", () => {
  it("focuses only from an empty start screen", () => {
    expect(shouldFocusAdopted({ screen: "start", order: [] })).toBe(true);
    expect(shouldFocusAdopted({ screen: "start", order: [1] })).toBe(false);
    expect(shouldFocusAdopted({ screen: "session", order: [1] })).toBe(false);
  });
});
