// Settings → "AI control (MCP)": enable switch, status, port, access token and
// copy-ready connection snippets for Claude Desktop / Cursor, Claude Code and HTTP clients.
import { useEffect, useState, type ReactNode } from "react";
import {
  IconCheck,
  IconCopy,
  IconExternalLink,
  IconEye,
  IconEyeOff,
  IconFileExport,
  IconPlug,
  IconRefresh,
  IconScript,
  IconSend,
  IconShieldLock,
} from "@tabler/icons-react";
import { useApp } from "../../store/app";
import { holdFastPoll, useMcp } from "../../store/mcp";
import { toast } from "../../store/toast";
import { useT } from "../../i18n";
import { maskSecret, maskToken, mcpStatusKind } from "../../lib/mcp";
import { Segmented, Switch } from "../../panels/ui/controls";
import { errorText } from "../../panels/ui/errors";
import { copyText, MCP_DOCS_URL, openExternal } from "./util";
import "./mcp.css";

type SnippetTab = "claudeDesktop" | "claudeCode" | "http";

function Row({ label, hint, children }: { label: ReactNode; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="pp-settings-row">
      <div className="pp-settings-row-text">
        <div className="pp-settings-row-label">{label}</div>
        {hint && <div className="pp-settings-row-hint">{hint}</div>}
      </div>
      <div className="pp-settings-row-ctl">{children}</div>
    </div>
  );
}

async function copy(text: string, t: ReturnType<typeof useT>) {
  if (await copyText(text)) toast(t("mcp.toast.copied"), "success");
}

export function McpSettingsSection() {
  const t = useT();
  const status = useMcp((s) => s.status);
  const explain = useMcp((s) => s.explain);
  const settingsEnabled = useApp((s) => !!s.settings?.mcpEnabled);
  const settingsPort = useApp((s) => s.settings?.mcpPort ?? 47820);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reveal, setReveal] = useState(false);
  const [confirmRegen, setConfirmRegen] = useState(false);
  const [tab, setTab] = useState<SnippetTab>("claudeDesktop");

  useEffect(() => holdFastPoll(), []);

  const enabled = status?.enabled ?? settingsEnabled;
  const kind = mcpStatusKind(status);

  const toggle = async (on: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await useMcp.getState().setEnabled(on);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const regenerate = async () => {
    setBusy(true);
    setError(null);
    try {
      await useMcp.getState().regenerateToken();
      setConfirmRegen(false);
      toast(t("mcp.toast.newToken"), "success");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const token = status?.token ?? "";
  const snippet = status?.snippets[tab] ?? "";
  const shown = reveal ? snippet : maskSecret(snippet, token);

  return (
    <>
      <h3 className="pp-settings-h">{t("mcp.title")}</h3>
      <p className="pp-settings-p">
        {t("mcp.intro")}{" "}
        <button type="button" className="mcp-inline-link" onClick={() => void openExternal(MCP_DOCS_URL)}>
          {t("mcp.learnMore")}
          <IconExternalLink size={12} aria-hidden />
        </button>
      </p>

      <Row label={t("mcp.enable")} hint={t("mcp.enable.hint")}>
        <Switch checked={enabled} disabled={busy || status == null} onChange={(v) => void toggle(v)} />
      </Row>

      {explain && enabled && (
        <div className="mcp-explain" role="note">
          <div className="mcp-explain-title">{t("mcp.explain.title")}</div>
          <ul className="mcp-explain-list">
            <li>
              <IconPlug size={14} aria-hidden />
              {t("mcp.explain.ports")}
            </li>
            <li>
              <IconSend size={14} aria-hidden />
              {t("mcp.explain.send")}
            </li>
            <li>
              <IconScript size={14} aria-hidden />
              {t("mcp.explain.scripts")}
            </li>
            <li>
              <IconFileExport size={14} aria-hidden />
              {t("mcp.explain.files")}
            </li>
          </ul>
          <div className="mcp-explain-safety">
            <IconShieldLock size={14} aria-hidden />
            <span>{t("mcp.explain.safety")}</span>
          </div>
          <div className="mcp-explain-actions">
            <button type="button" className="pp-btn pp-btn-sm" onClick={() => useMcp.getState().dismissExplain()}>
              {t("mcp.explain.ok")}
            </button>
          </div>
        </div>
      )}

      <Row label={t("mcp.status")}>
        <span className={`mcp-status is-${kind}`}>
          <span className="mcp-status-dot" aria-hidden />
          <span className="mcp-status-text">
            {kind === "running" && status?.url ? (
              <>
                {t("mcp.status.running", { url: "" })}
                <span className="pl-mono">{status.url}</span>
                <span className="mcp-status-sep"> · </span>
                {t("mcp.status.clients", { n: status.clients })}
              </>
            ) : kind === "error" ? (
              t("mcp.status.error", { error: status?.error ?? "" })
            ) : kind === "starting" ? (
              t("mcp.status.starting")
            ) : (
              t("mcp.status.stopped")
            )}
          </span>
        </span>
      </Row>

      <Row label={t("mcp.port")} hint={t("mcp.port.hint")}>
        <span className="mcp-port pl-mono">{status?.port ?? settingsPort}</span>
      </Row>

      <div className="pp-settings-block mcp-token-block">
        <div className="pp-settings-row-label">{t("mcp.token")}</div>
        <div className="pp-settings-row-hint">{t("mcp.token.hint")}</div>
        <div className="mcp-token">
          <code className="mcp-token-value pl-mono" aria-label={t("mcp.token")}>
            {token ? (reveal ? token : maskToken(token)) : "…"}
          </code>
          <button
            type="button"
            className={`pp-icon-btn${reveal ? " is-on" : ""}`}
            title={reveal ? t("mcp.token.hide") : t("mcp.token.show")}
            aria-label={reveal ? t("mcp.token.hide") : t("mcp.token.show")}
            aria-pressed={reveal}
            disabled={!token}
            onClick={() => setReveal((v) => !v)}
          >
            {reveal ? <IconEyeOff size={14} /> : <IconEye size={14} />}
          </button>
          <button
            type="button"
            className="pp-icon-btn"
            title={t("mcp.token.copy")}
            aria-label={t("mcp.token.copy")}
            disabled={!token}
            onClick={() => void copy(token, t)}
          >
            <IconCopy size={14} />
          </button>
          <button
            type="button"
            className="pp-icon-btn"
            title={t("mcp.token.regenerate")}
            aria-label={t("mcp.token.regenerate")}
            disabled={busy || !token}
            onClick={() => setConfirmRegen(true)}
          >
            <IconRefresh size={14} />
          </button>
        </div>
        {confirmRegen && (
          <div className="mcp-confirm" role="alertdialog" aria-label={t("mcp.token.regenerate")}>
            <span>{t("mcp.token.confirm")}</span>
            <div className="mcp-confirm-actions">
              <button type="button" className="pp-btn pp-btn-sm" onClick={() => setConfirmRegen(false)} autoFocus>
                {t("mcp.cancel")}
              </button>
              <button type="button" className="pp-btn pp-btn-sm pp-btn-danger" disabled={busy} onClick={() => void regenerate()}>
                {t("mcp.token.confirmYes")}
              </button>
            </div>
          </div>
        )}
      </div>

      {error && <div className="pp-settings-err">{error}</div>}

      <div className="pp-settings-block">
        <div className="pp-settings-row-label">{t("mcp.snippets")}</div>
        <div className="mcp-snippet-tabs">
          <Segmented<SnippetTab>
            size="sm"
            value={tab}
            onChange={setTab}
            options={[
              { value: "claudeDesktop", label: t("mcp.snippets.desktop") },
              { value: "claudeCode", label: t("mcp.snippets.code") },
              { value: "http", label: t("mcp.snippets.http") },
            ]}
          />
        </div>
        <div className="pp-settings-row-hint">
          {tab === "claudeDesktop"
            ? t("mcp.snippets.desktop.hint")
            : tab === "claudeCode"
              ? t("mcp.snippets.code.hint")
              : t("mcp.snippets.http.hint")}
        </div>
        <div className="mcp-snippet">
          <pre className="mcp-snippet-code pl-mono">{shown || "…"}</pre>
          <SnippetCopy text={snippet} />
        </div>
        {!enabled && <div className="mcp-snippet-off">{t("mcp.snippets.off")}</div>}
      </div>
    </>
  );
}

function SnippetCopy({ text }: { text: string }) {
  const t = useT();
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const id = setTimeout(() => setDone(false), 1500);
    return () => clearTimeout(id);
  }, [done]);
  return (
    <button
      type="button"
      className="pp-btn pp-btn-sm mcp-snippet-copy"
      disabled={!text}
      onClick={() => void copyText(text).then((ok) => ok && setDone(true))}
    >
      {done ? <IconCheck size={13} /> : <IconCopy size={13} />}
      {done ? t("mcp.copied") : t("mcp.copy")}
    </button>
  );
}
