// Transient notifications for panel / workspace actions without an inline place to
// report (F-key macros, palette commands). Delegates to ui-core's toaster so the
// app shows a single, consistent toast stack.
import { toast } from "../../store/toast";

export type NoticeKind = "info" | "success" | "error";

export function notify(kind: NoticeKind, text: string) {
  toast(text, kind);
}
