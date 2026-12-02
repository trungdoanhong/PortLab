// Send bar: input with history, format/line-ending/checksum, repeat, file send, macro chips.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { IconEar, IconPaperclip, IconPlayerPlay, IconPlayerStopFilled, IconRepeat, IconSend, IconSum } from "@tabler/icons-react";
import { api, type Checksum, type DataFormat, type LineEnding, type Macro, type Payload, type SessionId, type Target } from "../../api";
import { useApp } from "../../store/app";
import { defaultSendPrefs, useSendPrefs, type SendPrefs } from "../../store/sendPrefs";
import { onTerminalCommand } from "../../store/terminalBus";
import { toast } from "../../store/toast";
import { useWorkspace } from "../../workspace/store";
import { useT } from "../../i18n";
import { parseByFormat, type ParseError } from "../../lib/bytes";
import { describeError } from "../../lib/errors";
import { pickOpenPath } from "../../lib/dialog";
import { monitorSides, proxyTarget } from "../../lib/monitor";
import {
  LOCAL_TARGET,
  shareKind,
  shareLocalName,
  shareNetPeers,
  shareTarget,
  shareTargetValue,
  type ShareKind,
} from "../../lib/share";
import { Button, IconButton, Select } from "../common/controls";
import { Menu, Popover } from "../common/Popover";
import "./send.css";

const FORMAT_LABEL: Record<DataFormat, string> = { ascii: "ASCII", hex: "HEX", escaped: "ESC" };
const LE_LABEL: Record<LineEnding, string> = { none: "—", cr: "CR", lf: "LF", crlf: "CRLF" };
const CHECKSUMS: Checksum[] = ["none", "crc16Modbus", "crc16Ccitt", "crc32", "xor8", "sum8", "lrc"];

function parseErrorText(err: ParseError, t: (k: string, v?: Record<string, string | number>) => string): string {
  switch (err.code) {
    case "invalidChar":
      return t("send.err.invalidChar", { char: err.char, pos: err.pos + 1 });
    case "oddDigits":
      return t("send.err.oddDigits");
    case "badEscape":
      return t("send.err.badEscape", { char: err.char });
    case "badHexEscape":
      return t("send.err.badHexEscape");
    case "badUnicodeEscape":
      return t("send.err.badUnicodeEscape");
    case "trailingBackslash":
      return t("send.err.trailingBackslash");
  }
}

export function SendBar({ sessionId }: { sessionId: SessionId }) {
  const transport = useApp((s) => s.sessions[sessionId]?.info.config.transport.type);
  // A hardware tap only listens: there is nothing to send through.
  if (transport === "serialTap") return <TapReadOnly />;
  return <SendBarInner sessionId={sessionId} />;
}

function TapReadOnly() {
  const t = useT();
  return (
    <div className="send send-readonly" role="note">
      <IconEar size={15} aria-hidden />
      <span>
        <b>{t("mon.send.readOnly")}</b> {t("mon.send.readOnlyHint")}
      </span>
    </div>
  );
}

function SendBarInner({ sessionId }: { sessionId: SessionId }) {
  const t = useT();
  const transport = useApp((s) => s.sessions[sessionId]?.info.config.transport.type ?? "serial");
  const connected = useApp((s) => s.sessions[sessionId]?.info.state === "connected");
  const peers = useApp((s) => s.sessions[sessionId]?.info.peers);
  const proxyConfig = useApp((s) => {
    const tr = s.sessions[sessionId]?.info.config.transport;
    return tr?.type === "serialProxy" ? tr : null;
  });
  const shareInfo = useApp((s) => {
    const tr = s.sessions[sessionId]?.info.config.transport;
    const kind = shareKind(tr);
    if (!kind || !tr || (tr.type !== "serialShare" && tr.type !== "virtualShare")) return null;
    return `${kind}\u0000${tr.net.mode}\u0000${shareLocalName(tr)}`;
  });
  const stored = useSendPrefs((s) => s.bySession[sessionId]);
  const macros = useWorkspace((s) => s.workspace.macros);
  const prefs: SendPrefs = stored ?? defaultSendPrefs(transport);

  const inputRef = useRef<HTMLTextAreaElement>(null);
  const fmtRef = useRef<HTMLButtonElement>(null);
  const leRef = useRef<HTMLButtonElement>(null);
  const sumRef = useRef<HTMLButtonElement>(null);
  const repRef = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<null | "format" | "le" | "sum" | "repeat">(null);
  const [repeatText, setRepeatText] = useState(String(prefs.repeatMs));
  const histIdx = useRef<number | null>(null);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    useSendPrefs.getState().ensure(sessionId, transport);
  }, [sessionId, transport]);

  useEffect(
    () =>
      onTerminalCommand(sessionId, (cmd) => {
        if (cmd === "focusInput") inputRef.current?.focus();
      }),
    [sessionId],
  );

  const patch = (p: Partial<SendPrefs>) => {
    useSendPrefs.getState().ensure(sessionId, transport);
    useSendPrefs.getState().patch(sessionId, p);
  };

  // auto-grow textarea (1..5 lines)
  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 110)}px`;
  }, [prefs.draft]);

  const parsed = parseByFormat(prefs.draft, prefs.format);
  const error = parsed.ok ? null : parseErrorText(parsed.error, t);
  const multiPeer = transport === "tcpServer" || transport === "udp";
  const peerList = peers ?? [];
  const sides = proxyConfig ? (monitorSides(proxyConfig) as [string, string]) : null;
  const share = shareInfo
    ? (() => {
        const [kind, mode, local] = shareInfo.split("\u0000");
        return { kind: kind as ShareKind, server: mode === "tcpServer", local };
      })()
    : null;
  const target: Target | undefined = share
    ? shareTarget(prefs.target, share.kind, share.local, peerList)
    : sides
      ? proxyTarget(prefs.target, sides)
      : multiPeer && prefs.target !== "all" && peerList.includes(prefs.target)
        ? { kind: "peer", addr: prefs.target }
        : undefined;
  const shareNet = share ? shareNetPeers(peerList, share.local) : [];

  const payload = (): Payload => ({
    data: prefs.draft,
    format: prefs.format,
    checksum: prefs.checksum,
    lineEnding: prefs.lineEnding,
  });

  const send = async () => {
    if (!connected || error || sending) return;
    if (prefs.draft === "" && prefs.lineEnding === "none" && prefs.checksum === "none") return;
    setSending(true);
    try {
      await api.send({ session: sessionId, payload: payload(), target });
      useSendPrefs.getState().pushHistory(sessionId, { data: prefs.draft, format: prefs.format });
      histIdx.current = null;
      patch({ draft: "" });
    } catch (e) {
      toast(describeError(e, t), "error");
    } finally {
      setSending(false);
    }
  };

  const startRepeat = async () => {
    const ms = Math.max(10, Math.min(3_600_000, parseInt(repeatText, 10) || 1000));
    setRepeatText(String(ms));
    if (error || !connected) return;
    try {
      const job = await api.startRepeat({ send: { session: sessionId, payload: payload(), target }, intervalMs: ms });
      patch({ repeatJob: job, repeatMs: ms });
      setMenu(null);
    } catch (e) {
      toast(describeError(e, t), "error");
    }
  };

  const stopRepeat = async () => {
    const job = prefs.repeatJob;
    patch({ repeatJob: null });
    if (job != null) await api.stopRepeat(job).catch(() => {});
  };

  const sendFile = async () => {
    try {
      const path = await pickOpenPath();
      if (!path) return;
      await api.sendFile({ session: sessionId, path, target });
      toast(t("send.fileStarted", { name: path.split(/[\\/]/).pop() ?? path }));
    } catch (e) {
      toast(describeError(e, t), "error");
    }
  };

  const runMacro = async (m: Macro) => {
    if (!connected) return;
    const running = prefs.macroJobs[m.id];
    try {
      if (running != null) {
        const macroJobs = { ...prefs.macroJobs };
        delete macroJobs[m.id];
        patch({ macroJobs });
        await api.stopRepeat(running);
      } else if (m.repeatMs) {
        const job = await api.startRepeat({ send: { session: sessionId, payload: m.payload, target }, intervalMs: m.repeatMs });
        patch({ macroJobs: { ...useSendPrefs.getState().bySession[sessionId]?.macroJobs, [m.id]: job } });
      } else {
        await api.send({ session: sessionId, payload: m.payload, target });
      }
    } catch (e) {
      toast(describeError(e, t), "error");
    }
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
      return;
    }
    const el = e.currentTarget;
    const hist = prefs.history;
    if (e.key === "ArrowUp" && hist.length && !el.value.slice(0, el.selectionStart).includes("\n")) {
      e.preventDefault();
      const i = histIdx.current == null ? hist.length - 1 : Math.max(0, histIdx.current - 1);
      histIdx.current = i;
      patch({ draft: hist[i].data, format: hist[i].format });
    } else if (e.key === "ArrowDown" && histIdx.current != null && !el.value.slice(el.selectionEnd).includes("\n")) {
      e.preventDefault();
      const i = histIdx.current + 1;
      if (i >= hist.length) {
        histIdx.current = null;
        patch({ draft: "" });
      } else {
        histIdx.current = i;
        patch({ draft: hist[i].data, format: hist[i].format });
      }
    } else if (e.key === "Escape" && prefs.draft) {
      e.preventDefault();
      histIdx.current = null;
      patch({ draft: "" });
    }
  };

  const repeating = prefs.repeatJob != null;
  const placeholder = !connected
    ? t("send.placeholderOffline")
    : prefs.format === "hex"
      ? t("send.placeholderHex")
      : prefs.format === "escaped"
        ? t("send.placeholderEscaped")
        : t("send.placeholder");

  return (
    <div className="send">
      {macros.length > 0 && (
        <div className="send-macros" role="toolbar" aria-label={t("send.macros")}>
          {macros.map((m) => (
            <button
              key={m.id}
              type="button"
              className={`send-chip${prefs.macroJobs[m.id] != null ? " is-running" : ""}`}
              disabled={!connected}
              title={m.payload.data}
              onClick={() => void runMacro(m)}
            >
              {m.repeatMs ? <IconRepeat size={12} aria-hidden /> : null}
              <span className="send-chip-label">{m.label}</span>
              {m.key && <span className="send-chip-key">{m.key}</span>}
            </button>
          ))}
        </div>
      )}
      <div className={`send-row${error ? " is-invalid" : ""}`}>
        <button
          ref={fmtRef}
          type="button"
          className="send-pill"
          aria-label={`${t("send.format")}: ${FORMAT_LABEL[prefs.format]}`}
          title={t("send.format")}
          aria-haspopup="menu"
          onClick={() => setMenu(menu === "format" ? null : "format")}
        >
          {FORMAT_LABEL[prefs.format]}
        </button>
        <textarea
          ref={inputRef}
          className={`send-input pl-mono${error ? " is-invalid" : ""}`}
          rows={1}
          value={prefs.draft}
          placeholder={placeholder}
          aria-label={t("send.input")}
          aria-invalid={!!error}
          aria-describedby={error ? `send-err-${sessionId}` : undefined}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          onChange={(e) => {
            histIdx.current = null;
            patch({ draft: e.target.value });
          }}
          onKeyDown={onKeyDown}
        />
        <button
          ref={leRef}
          type="button"
          className="send-pill"
          title={t("send.lineEnding")}
          aria-label={`${t("send.lineEnding")}: ${LE_LABEL[prefs.lineEnding]}`}
          aria-haspopup="menu"
          onClick={() => setMenu(menu === "le" ? null : "le")}
        >
          {prefs.lineEnding === "none" ? t("send.le.none") : LE_LABEL[prefs.lineEnding]}
        </button>
        <IconButton
          ref={sumRef}
          label={`${t("send.checksum")}${prefs.checksum !== "none" ? `: ${t(`checksum.${prefs.checksum}`)}` : ""}`}
          size="sm"
          active={prefs.checksum !== "none"}
          aria-haspopup="menu"
          onClick={() => setMenu(menu === "sum" ? null : "sum")}
        >
          <IconSum size={15} />
        </IconButton>
        <IconButton
          ref={repRef}
          label={repeating ? t("send.repeatStop", { ms: prefs.repeatMs }) : t("send.repeat")}
          size="sm"
          active={repeating}
          className={repeating ? "send-repeating" : undefined}
          onClick={() => (repeating ? void stopRepeat() : setMenu(menu === "repeat" ? null : "repeat"))}
        >
          {repeating ? <IconPlayerStopFilled size={13} /> : <IconRepeat size={15} />}
        </IconButton>
        {sides && target?.kind === "peer" && (
          <Select
            className={`send-target send-side side-${target.addr === sides[0] ? 0 : 1}`}
            aria-label={t("send.target")}
            title={t("mon.send.targetTitle")}
            value={target.addr}
            onChange={(e) => patch({ target: e.target.value })}
          >
            <option value={sides[1]}>{t("mon.send.to", { side: sides[1] })}</option>
            <option value={sides[0]}>{t("mon.send.to", { side: sides[0] })}</option>
          </Select>
        )}
        {share && target && (
          <Select
            className={`send-target send-share${shareTargetValue(target, share.local) === LOCAL_TARGET ? " is-local" : ""}`}
            aria-label={t("send.target")}
            title={t("share.send.targetTitle")}
            value={shareTargetValue(target, share.local)}
            onChange={(e) => patch({ target: e.target.value })}
          >
            <option value={LOCAL_TARGET}>{t("mon.send.to", { side: share.local })}</option>
            {share.server ? (
              <>
                <option value="all">{t("share.send.allClients")}</option>
                {shareNet.map((p) => (
                  <option key={p} value={p}>
                    {t("mon.send.to", { side: p })}
                  </option>
                ))}
              </>
            ) : (
              <option value="all">{t("mon.send.to", { side: shareNet[0] ?? t("share.sess.network") })}</option>
            )}
          </Select>
        )}
        {multiPeer && (
          <Select
            className="send-target"
            aria-label={t("send.target")}
            value={target?.kind === "peer" ? target.addr : "all"}
            onChange={(e) => patch({ target: e.target.value })}
          >
            <option value="all">{transport === "tcpServer" ? t("send.target.allClients") : t("send.target.default")}</option>
            {peerList.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </Select>
        )}
        <IconButton label={t("send.file")} size="sm" onClick={() => void sendFile()} disabled={!connected}>
          <IconPaperclip size={15} />
        </IconButton>
        <Button
          variant="primary"
          size="sm"
          icon={<IconSend size={14} />}
          onClick={() => void send()}
          disabled={!connected || !!error || sending}
          className="send-btn"
        >
          {t("send.send")}
        </Button>
      </div>
      {error && (
        <div id={`send-err-${sessionId}`} className="send-error" role="alert">
          {error}
        </div>
      )}

      <Menu
        open={menu === "format"}
        anchor={fmtRef.current}
        onClose={() => setMenu(null)}
        label={t("send.format")}
        items={(["ascii", "hex", "escaped"] as DataFormat[]).map((f) => ({
          id: f,
          label: t(`send.format.${f}`),
          hint: FORMAT_LABEL[f],
          checked: prefs.format === f,
          onSelect: () => patch({ format: f }),
        }))}
      />
      <Menu
        open={menu === "le"}
        anchor={leRef.current}
        onClose={() => setMenu(null)}
        align="end"
        label={t("send.lineEnding")}
        items={(["none", "cr", "lf", "crlf"] as LineEnding[]).map((le) => ({
          id: le,
          label: t(`send.le.${le}`),
          hint: <span className="pl-mono">{le === "none" ? "" : le === "cr" ? "\\r" : le === "lf" ? "\\n" : "\\r\\n"}</span>,
          checked: prefs.lineEnding === le,
          onSelect: () => patch({ lineEnding: le }),
        }))}
      />
      <Menu
        open={menu === "sum"}
        anchor={sumRef.current}
        onClose={() => setMenu(null)}
        align="end"
        label={t("send.checksum")}
        items={[
          { heading: t("send.checksumHeading") },
          ...CHECKSUMS.map((c) => ({
            id: c,
            label: t(`checksum.${c}`),
            checked: prefs.checksum === c,
            onSelect: () => patch({ checksum: c }),
          })),
        ]}
      />
      <Popover open={menu === "repeat"} anchor={repRef.current} onClose={() => setMenu(null)} align="end" label={t("send.repeat")}>
        <form
          className="send-repeat-pop"
          onSubmit={(e) => {
            e.preventDefault();
            void startRepeat();
          }}
        >
          <label className="pl-form-label" htmlFor={`rep-${sessionId}`}>
            {t("send.repeatEvery")}
          </label>
          <div className="pl-form-inline">
            <input
              id={`rep-${sessionId}`}
              className="pl-input pl-num"
              inputMode="numeric"
              value={repeatText}
              onChange={(e) => setRepeatText(e.target.value.replace(/[^\d]/g, ""))}
            />
            <span className="pl-unit">ms</span>
            <Button type="submit" variant="primary" size="sm" icon={<IconPlayerPlay size={13} />} disabled={!connected || !!error}>
              {t("send.repeatStart")}
            </Button>
          </div>
          <p className="send-repeat-hint">{t("send.repeatHint")}</p>
        </form>
      </Popover>
    </div>
  );
}
