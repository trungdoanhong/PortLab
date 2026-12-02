// OWNER: ui-panels. Dockable layout for one session: TerminalPanel in the center,
// user-added panels around it. Layout persisted in useWorkspace().workspace.layout.
import { Component, useCallback, useEffect, useRef, useState, type ErrorInfo, type FunctionComponent, type ReactNode } from "react";
import {
  DockviewReact,
  type DockviewApi,
  type DockviewReadyEvent,
  type DockviewTheme,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { IconAlertTriangle, IconPlus, IconTerminal2, IconX } from "@tabler/icons-react";
import { TerminalPanel } from "../components/terminal/TerminalPanel";
import { useT } from "../i18n";
import { useApp } from "../store/app";
import { useWorkspace } from "../workspace/store";
import { WorkspaceBadge } from "../workspace/WorkspaceBadge";
import { registerHost } from "./host";
import { bindToSession, normalizeStored, readSessionLayout, storedSignature, TERMINAL_ID, writeSessionLayout } from "./layout";
import { PanelLibrary } from "./PanelLibrary";
import { getPanelDef, isKnownPanel, usePanelRegistry } from "./registry";
import "./ui/ui.css";
import "./PanelHost.css";

export interface PanelHostProps {
  sessionId: number;
}

const THEME: DockviewTheme = {
  name: "portlab",
  className: "dockview-theme-portlab",
  colorScheme: undefined,
  gap: 0,
  dndOverlayMounting: "absolute",
  dndPanelOverlay: "group",
  dndTabIndicator: "line",
  tabGroupIndicator: "none",
};

const SAVE_DEBOUNCE_MS = 400;

// ── dockview components ──

class PanelErrorBoundary extends Component<{ children: ReactNode; onClose?: () => void; label: string }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("[panels] panel crashed", error, info.componentStack);
  }
  render() {
    if (this.state.error) return <PanelCrash message={this.state.error.message} onClose={this.props.onClose} />;
    return this.props.children;
  }
}

function PanelCrash({ message, onClose }: { message: string; onClose?: () => void }) {
  const t = useT();
  return (
    <div className="pp-panel">
      <div className="pp-empty">
        <div className="pp-empty-icon" style={{ color: "var(--danger)" }}>
          <IconAlertTriangle size={22} />
        </div>
        <div className="pp-empty-title">{t("panels.crash.title")}</div>
        <div className="pp-empty-hint">{message}</div>
        {onClose && (
          <div className="pp-empty-actions">
            <button className="pp-btn" onClick={onClose}>
              {t("panels.crash.close")}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

function TerminalDock({ params }: IDockviewPanelProps<{ sessionId: number }>) {
  return (
    <div className="pp-dock-terminal">
      <TerminalPanel sessionId={params.sessionId} />
    </div>
  );
}

function makeRegistryPanel(id: string): FunctionComponent<IDockviewPanelProps<{ sessionId: number }>> {
  function RegistryPanel({ params, api }: IDockviewPanelProps<{ sessionId: number }>) {
    const def = usePanelRegistry((s) => s.defs.find((d) => d.id === id));
    const t = useT();
    if (!def) return <PanelCrash message={t("panels.missing", { id })} onClose={() => api.close()} />;
    const C = def.component;
    return (
      <PanelErrorBoundary label={id} onClose={() => api.close()}>
        <C sessionId={params.sessionId} />
      </PanelErrorBoundary>
    );
  }
  RegistryPanel.displayName = `Panel(${id})`;
  return RegistryPanel;
}

/** Shared, mutable component map: panels registered later get a renderer on demand. */
const COMPONENTS: Record<string, FunctionComponent<IDockviewPanelProps>> = { [TERMINAL_ID]: TerminalDock };
function ensureComponent(id: string) {
  if (!COMPONENTS[id]) COMPONENTS[id] = makeRegistryPanel(id);
}
usePanelRegistry.getState().defs.forEach((d) => ensureComponent(d.id));

function PanelTab({ api }: IDockviewPanelHeaderProps) {
  const t = useT();
  const id = api.id;
  const def = usePanelRegistry((s) => s.defs.find((d) => d.id === id));
  const isTerminal = id === TERMINAL_ID;
  const Icon = isTerminal ? IconTerminal2 : def?.icon;
  const title = isTerminal ? t("panels.terminal") : def ? t(def.titleKey) : id;
  return (
    <div
      className="pp-tab"
      title={title}
      onMouseDown={(e) => {
        if (e.button === 1 && !isTerminal) {
          e.preventDefault();
          api.close();
        }
      }}
    >
      {Icon && <Icon size={14} stroke={1.8} className="pp-tab-icon" />}
      <span className="pp-tab-title">{title}</span>
      {!isTerminal && (
        <button
          className="pp-tab-close"
          aria-label={t("panels.closePanel")}
          title={t("panels.closePanel")}
          onPointerDown={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            api.close();
          }}
        >
          <IconX size={12} />
        </button>
      )}
    </div>
  );
}

// ── host ──

export function PanelHost({ sessionId }: PanelHostProps) {
  const t = useT();
  const [api, setApi] = useState<DockviewApi | null>(null);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const [openIds, setOpenIds] = useState<string[]>([]);
  const addBtnRef = useRef<HTMLButtonElement>(null);
  const restoringRef = useRef(false);
  const saveTimer = useRef<number | null>(null);
  const revision = useWorkspace((s) => s.revision);
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const onReady = useCallback((e: DockviewReadyEvent) => setApi(e.api), []);

  const syncChrome = useCallback((a: DockviewApi) => {
    for (const g of a.groups) {
      const hide = g.panels.length === 1 && g.panels[0].id === TERMINAL_ID;
      if (g.header.hidden !== hide) g.header.hidden = hide;
    }
    const ids = a.panels.map((p) => p.id).filter((id) => id !== TERMINAL_ID);
    setOpenIds((prev) => (prev.length === ids.length && prev.every((x, i) => x === ids[i]) ? prev : ids));
  }, []);

  const addTerminal = useCallback((a: DockviewApi) => {
    if (a.getPanel(TERMINAL_ID)) return;
    a.addPanel({
      id: TERMINAL_ID,
      component: TERMINAL_ID,
      params: { sessionId: sessionIdRef.current },
      minimumWidth: 280,
      minimumHeight: 160,
    });
  }, []);

  const addPanelTo = useCallback((a: DockviewApi, id: string, inactive = false) => {
    const existing = a.getPanel(id);
    if (existing) {
      existing.api.setActive();
      return;
    }
    const def = getPanelDef(id);
    if (!def) return;
    ensureComponent(id);
    const side = a.groups.find((g) => !g.panels.some((p) => p.id === TERMINAL_ID));
    a.addPanel({
      id,
      component: id,
      params: { sessionId: sessionIdRef.current },
      inactive,
      minimumWidth: def.minimumWidth ?? 220,
      minimumHeight: 120,
      ...(side
        ? { position: { referenceGroup: side } }
        : {
            position: { referencePanel: TERMINAL_ID, direction: "right" as const },
            // Never take more than ~40% of the host: the terminal stays the main thing.
            initialWidth: Math.max(def.minimumWidth ?? 220, Math.min(def.initialWidth ?? 320, Math.round(a.width * 0.4))),
          }),
    });
  }, []);

  const restore = useCallback(
    (a: DockviewApi) => {
      restoringRef.current = true;
      try {
        const sid = sessionIdRef.current;
        const ws = useWorkspace.getState().workspace;
        const index = useApp.getState().order.indexOf(sid);
        const resolved = readSessionLayout(ws.layout, index, isKnownPanel);
        a.clear();
        let ok = false;
        if (resolved?.kind === "dock") {
          try {
            Object.keys(resolved.json.panels).forEach(ensureComponent);
            a.fromJSON(bindToSession(resolved.json, sid));
            ok = !!a.getPanel(TERMINAL_ID);
          } catch (err) {
            console.warn("[panels] stored layout could not be restored", err);
            a.clear();
          }
        }
        if (!ok) {
          addTerminal(a);
          if (resolved?.kind === "list") resolved.panels.forEach((id) => addPanelTo(a, id, true));
          a.getPanel(TERMINAL_ID)?.api.setActive();
        }
        syncChrome(a);
      } finally {
        restoringRef.current = false;
      }
    },
    [addPanelTo, addTerminal, syncChrome],
  );

  const persist = useCallback((a: DockviewApi) => {
    const sid = sessionIdRef.current;
    const index = useApp.getState().order.indexOf(sid);
    if (index < 0) return;
    const store = useWorkspace.getState();
    const prev = store.workspace.layout;
    const onlyTerminal = a.panels.length <= 1;
    const json = onlyTerminal ? null : a.toJSON();
    const next = writeSessionLayout(prev, index, json);
    const structural = storedSignature(next) !== storedSignature(prev);
    // Skip no-op writes entirely.
    if (!structural && JSON.stringify(next) === JSON.stringify(normalizeStored(prev))) return;
    store.setLayout(next, structural);
  }, []);

  const flush = useCallback(() => {
    if (saveTimer.current != null) {
      window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
      if (api) persist(api);
    }
  }, [api, persist]);

  // Restore on mount and whenever a new workspace is applied.
  useEffect(() => {
    if (!api) return;
    restore(api);
  }, [api, revision, restore]);

  // Persist (debounced) on every layout change; keep the terminal alive.
  useEffect(() => {
    if (!api) return;
    const schedule = () => {
      syncChrome(api);
      if (restoringRef.current) return;
      if (saveTimer.current != null) window.clearTimeout(saveTimer.current);
      saveTimer.current = window.setTimeout(() => {
        saveTimer.current = null;
        persist(api);
      }, SAVE_DEBOUNCE_MS);
    };
    const subs = [
      api.onDidLayoutChange(schedule),
      api.onDidAddPanel(() => syncChrome(api)),
      api.onDidRemovePanel((p) => {
        syncChrome(api);
        if (p.id === TERMINAL_ID && !restoringRef.current) {
          // Moves fire remove+add; only re-create if it is really gone.
          window.setTimeout(() => {
            if (!api.getPanel(TERMINAL_ID)) {
              addTerminal(api);
              syncChrome(api);
            }
          }, 0);
        }
      }),
    ];
    return () => subs.forEach((s) => s.dispose());
  }, [api, persist, syncChrome, addTerminal]);

  // Save pending layout on unmount.
  useEffect(() => () => flush(), [flush]);

  // Expose controls to palette commands / other modules.
  useEffect(() => {
    if (!api) return;
    return registerHost(sessionId, {
      add: (id) => addPanelTo(api, id),
      openLibrary: () => setLibraryOpen(true),
      reset: () => {
        api.panels.filter((p) => p.id !== TERMINAL_ID).forEach((p) => p.api.close());
      },
      isOpen: (id) => !!api.getPanel(id),
    });
  }, [api, sessionId, addPanelTo]);

  // Re-bind params if the host is reused for another session id.
  useEffect(() => {
    if (!api) return;
    for (const p of api.panels) {
      if ((p.params as { sessionId?: number } | undefined)?.sessionId !== sessionId) p.api.updateParameters({ sessionId });
    }
  }, [api, sessionId]);

  const closeLibrary = useCallback(() => setLibraryOpen(false), []);

  return (
    <div className="pp-host">
      <div className="pp-host-dock">
        <DockviewReact
          theme={THEME}
          components={COMPONENTS}
          defaultTabComponent={PanelTab}
          onReady={onReady}
          disableFloatingGroups
          singleTabMode="default"
          scrollbars="native"
          noPanelsOverlay="emptyGroup"
        />
      </div>
      <div className="pp-host-foot">
        <button
          ref={addBtnRef}
          className={`pp-host-add ${libraryOpen ? "is-on" : ""}`}
          onClick={() => setLibraryOpen((v) => !v)}
          aria-haspopup="menu"
          aria-expanded={libraryOpen}
          title={t("panels.addPanelHint")}
        >
          <IconPlus size={13} stroke={2} />
          <span>{t("panels.addPanel")}</span>
        </button>
        <span className="pp-host-foot-spacer" />
        <WorkspaceBadge />
        {libraryOpen && (
          <PanelLibrary
            sessionId={sessionId}
            openIds={openIds}
            anchorRef={addBtnRef}
            onClose={closeLibrary}
            onPick={(id) => {
              setLibraryOpen(false);
              if (api) addPanelTo(api, id);
            }}
          />
        )}
      </div>
    </div>
  );
}

