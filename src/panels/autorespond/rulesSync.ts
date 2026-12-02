// Keeps backend auto-response rules in sync with the workspace, and counts firings.
import { create } from "zustand";
import { api, type AutoResponseRule } from "../../api";
import { onCoreEvent } from "../../store/events";
import { errorText } from "../ui/errors";
import { patternError } from "./match";

interface SyncState {
  status: "idle" | "saving" | "ok" | "error";
  error: string | null;
  /** ruleId → number of times fired this run */
  fired: Record<string, number>;
  /** ruleId → last fire time (ms) for the flash animation */
  lastFired: Record<string, number>;
}

export const useRuleSync = create<SyncState>()(() => ({ status: "idle", error: null, fired: {}, lastFired: {} }));

onCoreEvent("ruleFired", (e) => {
  useRuleSync.setState((s) => ({
    fired: { ...s.fired, [e.ruleId]: (s.fired[e.ruleId] ?? 0) + 1 },
    lastFired: { ...s.lastFired, [e.ruleId]: Date.now() },
  }));
});

let timer: number | undefined;
let seq = 0;

export function pushRules(rules: AutoResponseRule[], delay = 350) {
  window.clearTimeout(timer);
  useRuleSync.setState({ status: "saving" });
  timer = window.setTimeout(() => {
    const id = ++seq;
    api
      // Rules still being typed (empty / invalid pattern) stay in the workspace only.
      .setAutoResponses(rules.filter((r) => !patternError(r)))
      .then(() => id === seq && useRuleSync.setState({ status: "ok", error: null }))
      .catch((e) => id === seq && useRuleSync.setState({ status: "error", error: errorText(e) }));
  }, delay);
}
