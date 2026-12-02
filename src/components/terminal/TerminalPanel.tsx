// OWNER: ui-core. Main log view + send bar for one session; hosted by PanelHost as the
// non-closable center panel.
import { useApp } from "../../store/app";
import { LogView } from "./LogView";
import { SendBar } from "../send/SendBar";
import "./terminal.css";

export interface TerminalPanelProps {
  sessionId: number;
}

export function TerminalPanel({ sessionId }: TerminalPanelProps) {
  const exists = useApp((s) => !!s.sessions[sessionId]);
  if (!exists) return null;
  return (
    <div className="term">
      <LogView sessionId={sessionId} />
      <SendBar sessionId={sessionId} />
    </div>
  );
}
