import { useEffect, useMemo, useState } from "react";
import {
  IconAlertTriangle,
  IconArrowRight,
  IconCheck,
  IconChevronDown,
  IconFlask,
  IconLoader2,
  IconMessageReply,
  IconPlus,
  IconTrash,
} from "@tabler/icons-react";
import type { AutoResponseRule, MatchKind } from "../../api/types";
import { useT } from "../../i18n";
import { useWorkspace } from "../../workspace/store";
import { Empty, Field, Select, Switch, type SelectOption } from "../ui/controls";
import { PayloadEditor } from "../ui/PayloadEditor";
import { newId } from "../ui/format";
import type { PanelProps } from "../registry";
import { parseEscaped, patternError, testRule } from "./match";
import { pushRules, useRuleSync } from "./rulesSync";
import "../ui/ui.css";
import "./autorespond.css";

export function AutoRespondPanel({ sessionId }: PanelProps) {
  const t = useT();
  const rules = useWorkspace((s) => s.workspace.autoResponses);
  const setRules = useWorkspace((s) => s.setAutoResponses);
  const status = useRuleSync((s) => s.status);
  const syncError = useRuleSync((s) => s.error);
  const fired = useRuleSync((s) => s.fired);
  const lastFired = useRuleSync((s) => s.lastFired);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [showTest, setShowTest] = useState(false);
  const [sample, setSample] = useState("AT\\r\\n");
  const [, setNow] = useState(0);

  // Re-render shortly after a firing so the flash fades out.
  useEffect(() => {
    const id = window.setTimeout(() => setNow(Date.now()), 900);
    return () => window.clearTimeout(id);
  }, [lastFired]);

  const update = (next: AutoResponseRule[]) => {
    setRules(next);
    pushRules(next);
  };
  const patchRule = (id: string, p: Partial<AutoResponseRule>) => update(rules.map((r) => (r.id === id ? { ...r, ...p } : r)));

  const add = () => {
    const r: AutoResponseRule = {
      id: newId("r"),
      enabled: true,
      name: t("auto.newName", { n: rules.length + 1 }),
      session: sessionId,
      pattern: "",
      kind: "text",
      response: { data: "", format: "escaped", lineEnding: "none" },
      delayMs: 0,
      useCaptures: false,
    };
    update([...rules, r]);
    setExpanded(r.id);
  };

  const remove = (id: string) => {
    update(rules.filter((r) => r.id !== id));
    if (expanded === id) setExpanded(null);
  };

  const sampleBytes = useMemo(() => parseEscaped(sample), [sample]);
  const testHits = useMemo(() => {
    if (!showTest) return [];
    return rules
      .filter((r) => r.enabled !== false && (r.session == null || r.session === sessionId))
      .map((r) => ({ rule: r, res: testRule(r, sampleBytes) }))
      .filter((x) => x.res.matched);
  }, [showTest, rules, sampleBytes, sessionId]);

  const kindOptions: SelectOption<MatchKind>[] = [
    { value: "text", label: t("auto.kind.text") },
    { value: "regex", label: t("auto.kind.regex") },
    { value: "hex", label: t("auto.kind.hex") },
  ];
  const scopeOptions: SelectOption[] = [
    { value: "this", label: t("auto.scope.this") },
    { value: "all", label: t("auto.scope.all") },
  ];

  return (
    <div className="pp-panel pp-auto">
      <div className="pp-toolbar">
        <button className="pp-btn pp-btn-sm" onClick={add}>
          <IconPlus size={13} /> {t("auto.add")}
        </button>
        <span className="pp-toolbar-spacer" />
        <SyncStatus status={status} error={syncError} />
        <button
          className={`pp-icon-btn ${showTest ? "is-on" : ""}`}
          onClick={() => setShowTest((v) => !v)}
          title={t("auto.test")}
          aria-pressed={showTest}
          disabled={rules.length === 0}
        >
          <IconFlask size={15} />
        </button>
      </div>

      {showTest && rules.length > 0 && (
        <div className="pp-auto-test">
          <div className="pp-auto-test-row">
            <input
              className="pp-input pp-mono"
              value={sample}
              onChange={(e) => setSample(e.target.value)}
              placeholder={t("auto.test.placeholder")}
              spellCheck={false}
              aria-label={t("auto.test")}
            />
          </div>
          <div className="pp-auto-test-out">
            {testHits.length === 0 ? (
              <span className="pp-muted">{t("auto.test.none")}</span>
            ) : (
              testHits.map(({ rule, res }, i) => (
                <div key={rule.id} className="pp-auto-test-hit">
                  <span className="pp-badge pp-badge-ok">{i === 0 ? t("auto.test.first") : t("auto.test.also")}</span>
                  <span className="pp-auto-test-name">{rule.name}</span>
                  <IconArrowRight size={12} className="pp-muted" />
                  <code>{res.response || "—"}</code>
                </div>
              ))
            )}
          </div>
        </div>
      )}

      <div className="pp-body">
        {rules.length === 0 ? (
          <Empty icon={<IconMessageReply size={24} />} title={t("auto.empty")} hint={t("auto.emptyHint")}>
            <button className="pp-btn pp-btn-primary" onClick={add}>
              <IconPlus size={13} /> {t("auto.add")}
            </button>
          </Empty>
        ) : (
          <div className="pp-auto-list">
            {rules.map((r) => {
              const open = expanded === r.id;
              const err = r.pattern ? patternError(r) : null;
              const flashing = (lastFired[r.id] ?? 0) > Date.now() - 800;
              const scopeLabel =
                r.session == null ? t("auto.scope.all") : r.session === sessionId ? t("auto.scope.this") : t("auto.scope.other", { id: r.session });
              return (
                <div key={r.id} className={`pp-auto-rule ${open ? "is-open" : ""} ${flashing ? "is-flash" : ""} ${r.enabled === false ? "is-off" : ""}`}>
                  <div className="pp-auto-head">
                    <Switch checked={r.enabled !== false} onChange={(v) => patchRule(r.id, { enabled: v })} title={t("auto.enabled")} />
                    <button className="pp-auto-summary" onClick={() => setExpanded(open ? null : r.id)} aria-expanded={open}>
                      <span className="pp-auto-name">{r.name || t("auto.unnamed")}</span>
                      <span className="pp-auto-desc">
                        <code className={err ? "is-bad" : ""}>{r.pattern || t("auto.noPattern")}</code>
                        <IconArrowRight size={11} />
                        <code>{r.response.data || "—"}</code>
                      </span>
                    </button>
                    {(fired[r.id] ?? 0) > 0 && (
                      <span className="pp-badge pp-badge-accent" title={t("auto.firedTitle")}>
                        {fired[r.id]}×
                      </span>
                    )}
                    <IconChevronDown size={14} className="pp-auto-chev" onClick={() => setExpanded(open ? null : r.id)} />
                  </div>
                  {open && (
                    <div className="pp-auto-edit">
                      <div className="pp-grid-2">
                        <Field label={t("auto.name")}>
                          <input className="pp-input" value={r.name} onChange={(e) => patchRule(r.id, { name: e.target.value })} />
                        </Field>
                        <Field label={t("auto.scope")}>
                          <Select
                            value={r.session == null ? "all" : "this"}
                            options={r.session != null && r.session !== sessionId ? [...scopeOptions, { value: "other", label: scopeLabel }] : scopeOptions}
                            onChange={(v) => patchRule(r.id, { session: v === "all" ? null : v === "this" ? sessionId : r.session })}
                          />
                        </Field>
                        <Field label={t("auto.kind")}>
                          <Select value={r.kind ?? "text"} options={kindOptions} onChange={(kind) => patchRule(r.id, { kind })} />
                        </Field>
                        <Field label={t("auto.delay")}>
                          <input
                            className="pp-input"
                            type="number"
                            min={0}
                            step={10}
                            value={r.delayMs ?? 0}
                            onChange={(e) => patchRule(r.id, { delayMs: Math.max(0, Number(e.target.value) || 0) })}
                          />
                        </Field>
                        <Field
                          wide
                          label={t("auto.pattern")}
                          hint={
                            err && err !== "empty" ? (
                              <span style={{ color: "var(--danger)" }}>{err === "hex" ? t("payload.invalidHex") : err}</span>
                            ) : (
                              t(`auto.pattern.hint.${r.kind ?? "text"}`)
                            )
                          }
                        >
                          <input
                            className={`pp-input pp-mono ${err && err !== "empty" ? "is-invalid" : ""}`}
                            value={r.pattern}
                            spellCheck={false}
                            placeholder={r.kind === "hex" ? "01 03" : r.kind === "regex" ? "^AT\\+(\\w+)" : "AT"}
                            onChange={(e) => patchRule(r.id, { pattern: e.target.value })}
                          />
                        </Field>
                      </div>
                      {r.kind === "regex" && (
                        <label className="pp-check pp-auto-captures">
                          <input type="checkbox" checked={!!r.useCaptures} onChange={(e) => patchRule(r.id, { useCaptures: e.target.checked })} />
                          <span>{t("auto.captures")}</span>
                        </label>
                      )}
                      <div className="pp-section-title">{t("auto.response")}</div>
                      <PayloadEditor value={r.response} rows={2} onChange={(response) => patchRule(r.id, { response })} dataLabel={t("auto.responseData")} />
                      <div className="pp-auto-actions">
                        <button className="pp-btn pp-btn-sm pp-btn-danger" onClick={() => remove(r.id)}>
                          <IconTrash size={13} /> {t("pc.delete")}
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>
      {status === "error" && syncError && (
        <div className="pp-error-line">
          <IconAlertTriangle size={13} />
          <span>{t("auto.syncError", { error: syncError })}</span>
        </div>
      )}
    </div>
  );
}

function SyncStatus({ status, error }: { status: string; error: string | null }) {
  const t = useT();
  if (status === "saving")
    return (
      <span className="pp-auto-sync">
        <IconLoader2 size={12} className="pp-spin" /> {t("auto.syncing")}
      </span>
    );
  if (status === "ok")
    return (
      <span className="pp-auto-sync">
        <IconCheck size={12} /> {t("auto.synced")}
      </span>
    );
  if (status === "error")
    return (
      <span className="pp-auto-sync is-err" title={error ?? ""}>
        <IconAlertTriangle size={12} /> {t("auto.notSynced")}
      </span>
    );
  return null;
}
