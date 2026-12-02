import { useEffect, useMemo, useRef, useState } from "react";
import { IconBinaryTree, IconCircleCheck, IconCircleX } from "@tabler/icons-react";
import { api, bytesToB64, type Decoded, type DecoderInfo } from "../../api";
import { useT } from "../../i18n";
import { frames, type FrameEntry } from "../../store/frames";
import { useWorkspace } from "../../workspace/store";
import { useApp } from "../../store/app";
import { frameRoute, matchesSideFilter, monitorSides, type SideFilter } from "../../lib/monitor";
import { Empty, Select, Switch } from "../ui/controls";
import { errorText } from "../ui/errors";
import { bytesToPreview, timeOfDay } from "../ui/format";
import type { PanelProps } from "../registry";
import "../ui/ui.css";
import "./decoder.css";

const KEEP = 100;
const AUTO_MIN_MS = 120;

let decoderCache: DecoderInfo[] | null = null;

export function DecoderPanel({ sessionId }: PanelProps) {
  const t = useT();
  const wsDecoders = useWorkspace((s) => s.workspace.decoders);
  const setDecoders = useWorkspace((s) => s.setDecoders);
  const [list, setList] = useState<DecoderInfo[] | null>(decoderCache);
  const [listError, setListError] = useState<string | null>(null);
  const [decoderId, setDecoderId] = useState<string>("");
  const [auto, setAuto] = useState(true);
  const [rx, setRx] = useState<FrameEntry[]>(() => lastRx(frames.get(sessionId)));
  const [selSeq, setSelSeq] = useState<number | null>(null);
  const [result, setResult] = useState<Decoded | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const reqId = useRef(0);
  // Monitor sessions: every frame is RX from one of the two sides; label it and allow
  // decoding one side only.
  const sideKey = useApp((s) => (monitorSides(s.sessions[sessionId]?.info.config.transport) as string[]).join("\u0000"));
  const sides = useMemo(() => (sideKey ? sideKey.split("\u0000") : null), [sideKey]);
  const [side, setSide] = useState<SideFilter>("all");
  const shownRx = useMemo(
    () => (sides && side !== "all" ? rx.filter((f) => matchesSideFilter(f.dir, f.peer, side, sides)) : rx),
    [rx, side, sides],
  );

  useEffect(() => {
    let alive = true;
    api
      .listDecoders()
      .then((d) => {
        decoderCache = d;
        if (alive) setList(d);
      })
      .catch((e) => alive && (setList([]), setListError(errorText(e))));
    return () => {
      alive = false;
    };
  }, []);

  // Default decoder: the workspace's first, else the first available.
  useEffect(() => {
    if (!list || list.length === 0) return;
    if (decoderId && list.some((d) => d.id === decoderId)) return;
    const pick = wsDecoders.find((id) => list.some((d) => d.id === id)) ?? list[0].id;
    setDecoderId(pick);
  }, [list, wsDecoders, decoderId]);

  const chooseDecoder = (id: string) => {
    setDecoderId(id);
    if (wsDecoders[0] !== id) setDecoders([id, ...wsDecoders.filter((d) => d !== id)]);
  };

  // Keep the last KEEP RX frames.
  useEffect(() => {
    setRx(lastRx(frames.get(sessionId)));
    const unsub = frames.subscribe(sessionId, (added) => {
      if (!added.some((f) => f.dir === "rx")) return;
      setRx((prev) => {
        const next = prev.concat(added.filter((f) => f.dir === "rx"));
        return next.length > KEEP ? next.slice(next.length - KEEP) : next;
      });
    });
    const unclear = frames.onClear(sessionId, () => {
      setRx([]);
      setSelSeq(null);
      setResult(null);
    });
    return () => {
      unsub();
      unclear();
    };
  }, [sessionId]);

  // Auto mode follows the newest frame (throttled).
  const lastAuto = useRef(0);
  const autoTimer = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (!auto || shownRx.length === 0) return;
    const newest = shownRx[shownRx.length - 1].seq;
    const wait = Math.max(0, AUTO_MIN_MS - (Date.now() - lastAuto.current));
    window.clearTimeout(autoTimer.current);
    autoTimer.current = window.setTimeout(() => {
      lastAuto.current = Date.now();
      setSelSeq(newest);
    }, wait);
    return () => window.clearTimeout(autoTimer.current);
  }, [auto, shownRx]);

  const selected = useMemo(() => rx.find((f) => f.seq === selSeq) ?? null, [rx, selSeq]);

  useEffect(() => {
    if (!selected || !decoderId) return;
    const id = ++reqId.current;
    api
      .decode(decoderId, bytesToB64(selected.bytes))
      .then((d) => {
        if (id !== reqId.current) return;
        setResult(d);
        setError(null);
      })
      .catch((e) => {
        if (id !== reqId.current) return;
        setResult(null);
        setError(errorText(e));
      });
  }, [selected, decoderId]);

  if (list && list.length === 0) {
    return (
      <div className="pp-panel">
        <Empty icon={<IconBinaryTree size={24} />} title={t("decoder.none")} hint={listError ?? t("decoder.noneHint")} />
      </div>
    );
  }

  const current = list?.find((d) => d.id === decoderId);

  return (
    <div className="pp-panel pp-decoder">
      <div className="pp-toolbar">
        <Select
          value={decoderId}
          options={(list ?? []).map((d) => ({ value: d.id, label: d.name }))}
          onChange={chooseDecoder}
          title={current?.description}
          disabled={!list}
        />
        {sides && (
          <Select<SideFilter>
            value={side}
            options={[
              { value: "all", label: t("mon.decoder.bothSides") },
              { value: "side0", label: t("mon.filter.from", { side: sides[0] }) },
              { value: "side1", label: t("mon.filter.from", { side: sides[1] }) },
            ]}
            onChange={setSide}
            title={t("mon.decoder.sideTitle")}
          />
        )}
        <Switch checked={auto} onChange={setAuto} label={t("decoder.auto")} title={t("decoder.autoHint")} />
        <span className="pp-toolbar-spacer" />
        <span className="pp-muted pp-decoder-count">{t("decoder.frames", { n: shownRx.length })}</span>
      </div>
      <div className="pp-decoder-frames pp-scroll-thin" role="listbox" aria-label={t("decoder.framesLabel")}>
        {shownRx.length === 0 ? (
          <div className="pp-decoder-wait">{t("decoder.waiting")}</div>
        ) : (
          [...shownRx].reverse().map((f) => (
            <button
              key={f.seq}
              role="option"
              aria-selected={f.seq === selSeq}
              className={`pp-decoder-frame ${f.seq === selSeq ? "is-sel" : ""}`}
              onClick={() => {
                setAuto(false);
                setSelSeq(f.seq);
              }}
            >
              <span className="pp-decoder-seq">#{f.seq}</span>
              <span className="pp-decoder-ts">{timeOfDay(f.ts)}</span>
              <span className="pp-decoder-len">{f.bytes.length}B</span>
              {sides && <SideTag peer={f.peer} sides={sides} />}
              <span className="pp-decoder-prev">{bytesToPreview(f.bytes, 64)}</span>
            </button>
          ))
        )}
      </div>
      <div className="pp-body pp-decoder-result">
        {!selected ? (
          <div className="pp-decoder-wait">{t("decoder.pick")}</div>
        ) : error ? (
          <div className="pp-decoder-error">{error}</div>
        ) : result ? (
          <>
            <div className="pp-decoder-summary">
              {result.valid ? (
                <span className="pp-badge pp-badge-ok">
                  <IconCircleCheck size={12} /> {t("decoder.valid")}
                </span>
              ) : (
                <span className="pp-badge pp-badge-err">
                  <IconCircleX size={12} /> {t("decoder.invalid")}
                </span>
              )}
              {sides && <SideTag peer={selected.peer} sides={sides} long />}
              <span className="pp-decoder-summary-text">{result.summary}</span>
            </div>
            <HexBytes bytes={selected.bytes} result={result} hover={hover} />
            {result.fields.length > 0 && (
              <table className="pp-table pp-decoder-table">
                <thead>
                  <tr>
                    <th>{t("decoder.field")}</th>
                    <th>{t("decoder.value")}</th>
                    <th className="pp-decoder-range-h">{t("decoder.bytes")}</th>
                  </tr>
                </thead>
                <tbody>
                  {result.fields.map((f, i) => (
                    <tr
                      key={i}
                      className={f.ok === false ? "is-bad" : ""}
                      onMouseEnter={() => setHover(i)}
                      onMouseLeave={() => setHover((h) => (h === i ? null : h))}
                    >
                      <td className="pp-decoder-fname">
                        {f.ok === false && <IconCircleX size={12} />}
                        {f.name}
                      </td>
                      <td className="pp-decoder-fval">{f.value}</td>
                      <td className="pp-decoder-range">{f.end > f.start ? (f.end - f.start === 1 ? `${f.start}` : `${f.start}–${f.end - 1}`) : "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        ) : (
          <div className="pp-decoder-wait">{t("pc.loading")}</div>
        )}
      </div>
    </div>
  );
}

function SideTag({ peer, sides, long }: { peer?: string; sides: readonly string[]; long?: boolean }) {
  const r = frameRoute("rx", peer, sides);
  if (!r) return null;
  return (
    <span className={`pp-decoder-side${r.color ? ` peer-${r.color}` : ""}`}>
      {long ? `${r.from} → ${r.to}` : r.from}
    </span>
  );
}

function lastRx(all: readonly FrameEntry[]): FrameEntry[] {
  const out: FrameEntry[] = [];
  for (let i = all.length - 1; i >= 0 && out.length < KEEP; i--) if (all[i].dir === "rx") out.push(all[i]);
  return out.reverse();
}

function HexBytes({ bytes, result, hover }: { bytes: Uint8Array; result: Decoded; hover: number | null }) {
  const n = Math.min(bytes.length, 256);
  const field = hover != null ? result.fields[hover] : null;
  const bad = new Set<number>();
  for (const f of result.fields) if (f.ok === false) for (let i = f.start; i < f.end; i++) bad.add(i);
  const cells = [];
  for (let i = 0; i < n; i++) {
    const inField = field && i >= field.start && i < field.end;
    cells.push(
      <span key={i} className={`pp-hex-b ${inField ? "is-hl" : ""} ${bad.has(i) ? "is-bad" : ""}`}>
        {bytes[i].toString(16).padStart(2, "0").toUpperCase()}
      </span>,
    );
  }
  return (
    <div className="pp-hex">
      {cells}
      {bytes.length > n && <span className="pp-muted">…</span>}
    </div>
  );
}
