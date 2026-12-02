// Payload editor (data + format + checksum + line ending) shared by macros and
// auto-response rules.
import type { Checksum, DataFormat, LineEnding, Payload } from "../../api/types";
import { useT } from "../../i18n";
import { Field, Select, type SelectOption } from "./controls";

const HEX_RE = /^\s*(?:[0-9a-fA-F]{2}\s*)*$/;
export function payloadValid(p: Payload): boolean {
  if (p.format !== "hex") return true;
  return HEX_RE.test(p.data.replace(/0x/gi, "").replace(/[,;:]/g, " "));
}

export function PayloadEditor({
  value,
  onChange,
  dataLabel,
  dataHint,
  rows = 3,
  autoFocus,
}: {
  value: Payload;
  onChange(p: Payload): void;
  dataLabel?: string;
  dataHint?: string;
  rows?: number;
  autoFocus?: boolean;
}) {
  const t = useT();
  const format = value.format ?? "ascii";
  const formats: SelectOption<DataFormat>[] = [
    { value: "ascii", label: t("payload.format.ascii") },
    { value: "hex", label: t("payload.format.hex") },
    { value: "escaped", label: t("payload.format.escaped") },
  ];
  const checksums: SelectOption<Checksum>[] = [
    { value: "none", label: t("payload.checksum.none") },
    { value: "crc16Modbus", label: "CRC-16 Modbus" },
    { value: "crc16Ccitt", label: "CRC-16 CCITT" },
    { value: "crc32", label: "CRC-32" },
    { value: "xor8", label: "XOR-8" },
    { value: "sum8", label: "SUM-8" },
    { value: "lrc", label: "LRC" },
  ];
  const endings: SelectOption<LineEnding>[] = [
    { value: "none", label: t("payload.ending.none") },
    { value: "cr", label: "CR (\\r)" },
    { value: "lf", label: "LF (\\n)" },
    { value: "crlf", label: "CRLF (\\r\\n)" },
  ];
  const valid = payloadValid(value);
  const placeholder =
    format === "hex" ? "01 03 00 00 00 0A" : format === "escaped" ? "AT+GMR\\r\\n" : t("payload.placeholder.ascii");
  return (
    <div className="pp-grid-2">
      <Field
        wide
        label={dataLabel ?? t("payload.data")}
        hint={!valid ? <span style={{ color: "var(--danger)" }}>{t("payload.invalidHex")}</span> : dataHint}
      >
        <textarea
          className={`pp-textarea pp-mono ${valid ? "" : "is-invalid"}`}
          rows={rows}
          value={value.data}
          placeholder={placeholder}
          spellCheck={false}
          autoFocus={autoFocus}
          data-autofocus={autoFocus ? "" : undefined}
          onChange={(e) => onChange({ ...value, data: e.target.value })}
        />
      </Field>
      <Field label={t("payload.format")}>
        <Select value={format} options={formats} onChange={(v) => onChange({ ...value, format: v })} />
      </Field>
      <Field label={t("payload.ending")}>
        <Select value={value.lineEnding ?? "none"} options={endings} onChange={(v) => onChange({ ...value, lineEnding: v })} />
      </Field>
      <Field label={t("payload.checksum")}>
        <Select value={value.checksum ?? "none"} options={checksums} onChange={(v) => onChange({ ...value, checksum: v })} />
      </Field>
    </div>
  );
}
