// Editor for how incoming bytes are grouped into log lines (Framing). Used on the
// start screen (advanced options) and in the session settings popover.
import { useEffect, useId, useState } from "react";
import type { Framing } from "../../api/types";
import { useT } from "../../i18n";
import { bytesToText, parseEscaped } from "../../lib/bytes";
import { Select } from "./controls";

type DelimPreset = "lf" | "crlf" | "cr" | "custom";

function delimPreset(d: number[]): DelimPreset {
  const k = d.join(",");
  if (k === "10") return "lf";
  if (k === "13,10") return "crlf";
  if (k === "13") return "cr";
  return "custom";
}

const PRESET_BYTES: Record<Exclude<DelimPreset, "custom">, number[]> = { lf: [10], crlf: [13, 10], cr: [13] };

function clampInt(v: string, min: number, max: number, fallback: number): number {
  const n = parseInt(v, 10);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

export function FramingEditor({ value, onChange }: { value: Framing; onChange(f: Framing): void }) {
  const t = useT();
  const id = useId();
  const [custom, setCustom] = useState(() => (value.mode === "delimiter" ? bytesToText(Uint8Array.from(value.delimiter)) : "\\x03"));
  const [customErr, setCustomErr] = useState(false);
  const [forceCustom, setForceCustom] = useState(false);

  useEffect(() => {
    if (value.mode === "delimiter" && delimPreset(value.delimiter) === "custom")
      setCustom(bytesToText(Uint8Array.from(value.delimiter)));
  }, [value]);

  const setMode = (mode: Framing["mode"]) => {
    if (mode === value.mode) return;
    if (mode === "none") onChange({ mode: "none" });
    else if (mode === "timeout") onChange({ mode: "timeout", ms: 50 });
    else if (mode === "length") onChange({ mode: "length", len: 8, timeoutMs: 100 });
    else onChange({ mode: "delimiter", delimiter: [10], include: true, timeoutMs: 50 });
  };

  const preset = value.mode === "delimiter" ? (forceCustom ? "custom" : delimPreset(value.delimiter)) : "lf";

  return (
    <>
      <label className="pl-form-label" htmlFor={`${id}-mode`}>
        {t("framing.mode")}
      </label>
      <Select id={`${id}-mode`} value={value.mode} onChange={(e) => setMode(e.target.value as Framing["mode"])}>
        <option value="delimiter">{t("framing.delimiter")}</option>
        <option value="timeout">{t("framing.timeout")}</option>
        <option value="length">{t("framing.length")}</option>
        <option value="none">{t("framing.none")}</option>
      </Select>

      {value.mode === "delimiter" && (
        <>
          <label className="pl-form-label" htmlFor={`${id}-delim`}>
            {t("framing.delimiterChar")}
          </label>
          <div className="pl-form-inline">
            <Select
              id={`${id}-delim`}
              value={preset}
              onChange={(e) => {
                const p = e.target.value as DelimPreset;
                if (p === "custom") {
                  setForceCustom(true);
                  const r = parseEscaped(custom);
                  if (r.ok && r.bytes.length) onChange({ ...value, delimiter: Array.from(r.bytes) });
                } else {
                  setForceCustom(false);
                  onChange({ ...value, delimiter: PRESET_BYTES[p] });
                }
              }}
            >
              <option value="lf">\n (LF)</option>
              <option value="crlf">\r\n (CRLF)</option>
              <option value="cr">\r (CR)</option>
              <option value="custom">{t("framing.custom")}</option>
            </Select>
            {preset === "custom" && (
              <input
                className={`pl-input pl-mono${customErr ? " is-invalid" : ""}`}
                aria-label={t("framing.customDelimiter")}
                aria-invalid={customErr}
                value={custom}
                placeholder="\x03"
                size={8}
                onChange={(e) => {
                  setCustom(e.target.value);
                  const r = parseEscaped(e.target.value);
                  const ok = r.ok && r.bytes.length > 0;
                  setCustomErr(!ok);
                  if (r.ok && r.bytes.length) onChange({ ...value, delimiter: Array.from(r.bytes) });
                }}
              />
            )}
          </div>
          <label className="pl-form-label" htmlFor={`${id}-dto`}>
            {t("framing.flushAfter")}
          </label>
          <div className="pl-form-inline">
            <input
              id={`${id}-dto`}
              className="pl-input pl-num"
              inputMode="numeric"
              value={value.timeoutMs ?? ""}
              placeholder="—"
              onChange={(e) =>
                onChange({ ...value, timeoutMs: e.target.value === "" ? null : clampInt(e.target.value, 1, 60000, 50) })
              }
            />
            <span className="pl-unit">ms</span>
          </div>
        </>
      )}

      {value.mode === "timeout" && (
        <>
          <label className="pl-form-label" htmlFor={`${id}-to`}>
            {t("framing.silence")}
          </label>
          <div className="pl-form-inline">
            <input
              id={`${id}-to`}
              className="pl-input pl-num"
              inputMode="numeric"
              value={value.ms}
              onChange={(e) => onChange({ mode: "timeout", ms: clampInt(e.target.value, 1, 60000, 50) })}
            />
            <span className="pl-unit">ms</span>
          </div>
        </>
      )}

      {value.mode === "length" && (
        <>
          <label className="pl-form-label" htmlFor={`${id}-len`}>
            {t("framing.bytesPerLine")}
          </label>
          <input
            id={`${id}-len`}
            className="pl-input pl-num"
            inputMode="numeric"
            value={value.len}
            onChange={(e) => onChange({ ...value, len: clampInt(e.target.value, 1, 65536, 8) })}
          />
        </>
      )}
    </>
  );
}
