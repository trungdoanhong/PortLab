import { IconAlertTriangle, IconCircleCheck, IconInfoCircle, IconX } from "@tabler/icons-react";
import { useToasts } from "../../store/toast";
import { useT } from "../../i18n";
import "./common.css";

export function Toaster() {
  const t = useT();
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  return (
    <div className="pl-toaster" aria-live="polite">
      {toasts.map((x) => {
        const Icon = x.kind === "success" ? IconCircleCheck : x.kind === "error" ? IconAlertTriangle : IconInfoCircle;
        return (
          <div key={x.id} className={`pl-toast pl-toast-${x.kind}`} role={x.kind === "error" ? "alert" : "status"}>
            <Icon size={16} aria-hidden className="pl-toast-icon" />
            <span className="pl-toast-text">{x.text}</span>
            <button type="button" className="pl-toast-close" aria-label={t("common.close")} onClick={() => dismiss(x.id)}>
              <IconX size={14} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
