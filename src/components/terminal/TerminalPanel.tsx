// OWNER: ui-core. Main log view + send bar for one session; hosted by PanelHost as the
// non-closable center panel.
import { useApp } from "../../store/app";
import { LogView } from "./LogView";
import { TextView } from "./TextView";
import { SendBar } from "../send/SendBar";
import "./terminal.css";

export interface TerminalPanelProps {
  sessionId: number;
}

export function TerminalPanel({ sessionId }: TerminalPanelProps) {
  const exists = useApp((s) => !!s.sessions[sessionId]);
  const textMode = useApp(
    (s) => (s.sessions[sessionId]?.view.mode ?? "text") === "text",
  );
  if (!exists) return null;
  return (
    <div className="term">
      {textMode ? (
        <TextView sessionId={sessionId} />
      ) : (
        <LogView sessionId={sessionId} />
      )}
      <SendBar sessionId={sessionId} />
    </div>
  );
}
