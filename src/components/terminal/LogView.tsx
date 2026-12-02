// Virtualized log of one session. Reads the non-reactive frame buffer and re-renders at
// most once per animation frame, so it stays smooth at high data rates.
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { IconArrowDown, IconClipboardText, IconCode, IconHexagon, IconListSearch, IconTrash } from "@tabler/icons-react";
import type { HighlightColor, SessionId, TimestampMode, ViewMode } from "../../api/types";
import { frames, type FrameEntry } from "../../store/frames";
import { useApp } from "../../store/app";
import { useWorkspace } from "../../workspace/store";
import { onTerminalCommand } from "../../store/terminalBus";
import { clearLog } from "../../store/sessions";
import { toast } from "../../store/toast";
import { useT } from "../../i18n";
import { compileRules, makeMatcher, matchHighlight } from "../../lib/highlight";
import { formatClock, formatDelta } from "../../lib/format";
import { toCArray, toHex, concatBytes } from "../../lib/bytes";
import { hasCommand, runCommand } from "../../lib/palette";
import { Menu, type MenuEntry } from "../common/Popover";
import { shortcut } from "../common/controls";
import { frameHex, framePlainText, frameText, frameUid, peerColor, renderAscii } from "./render";
import {
  frameRoute,
  matchesSideFilter,
  monitorKind,
  monitorSides,
  routeWidth,
  sideFilterOptions,
  type SideFilter,
} from "../../lib/monitor";
import {
  matchesShareFilter,
  shareFilterOptions,
  shareKind,
  shareLocalName,
  shareNetLabel,
  shareNetPeers,
  shareRoute,
  shareRouteWidth,
  sharePeerColor,
  SHARE_LOCAL_COLOR,
} from "../../lib/share";
import { SearchBar, type SearchState, type SideOption } from "./SearchBar";

const EMPTY: readonly FrameEntry[] = [];

interface RowProps {
  frame: FrameEntry;
  prevTs: number | null;
  mode: ViewMode;
  ts: TimestampMode;
  ansi: boolean;
  hl: HighlightColor | null;
  selected: boolean;
  match: 0 | 1 | 2;
  txLabel: string;
  rxLabel: string;
  /** Monitor / share sessions: who sent a frame to whom (stable function) + labels for the tag. */
  routeOf: RouteFn | null;
  routeCh: number;
  routeLabels: RouteLabels | null;
}

interface Route {
  /** Sender; null = injected by the user. */
  from: string | null;
  to: string;
  /** Peer color token (teal, purple, accent…). */
  color: string | null;
  injected: boolean;
}
type RouteFn = (dir: "tx" | "rx", peer: string | undefined) => Route | null;

interface RouteLabels {
  injected: string;
  sentTitle: (from: string, to: string) => string;
  injectedTitle: (to: string) => string;
}

const Row = memo(function Row({
  frame: f,
  prevTs,
  mode,
  ts,
  ansi,
  hl,
  selected,
  match,
  txLabel,
  rxLabel,
  routeOf,
  routeCh,
  routeLabels,
}: RowProps) {
  const route = routeOf && routeLabels ? routeOf(f.dir, f.peer) : null;
  const cls =
    "log-row" +
    (f.dir === "tx" ? " is-tx" : " is-rx") +
    (hl ? ` hl hl-${hl}` : "") +
    (selected ? " is-selected" : "") +
    (match === 2 ? " is-current" : match === 1 ? " is-match" : "");
  return (
    <div className={cls}>
      {ts !== "off" && (
        <span className={`log-ts log-ts-${ts}`}>
          {ts === "absolute" ? formatClock(f.ts) : prevTs == null ? "" : formatDelta(f.ts - prevTs)}
        </span>
      )}
      {route && routeLabels ? (
        <span
          className={`log-route${route.injected ? " is-injected" : ""}${route.color ? ` peer-${route.color}` : ""}`}
          style={{ width: `${routeCh}ch` }}
          title={route.injected ? routeLabels.injectedTitle(route.to) : routeLabels.sentTitle(route.from ?? "?", route.to)}
        >
          <span className="log-route-from">{route.injected ? routeLabels.injected : route.from}</span>
          <span className="log-route-arrow" aria-hidden>
            →
          </span>
          <span className="log-route-to">{route.to}</span>
        </span>
      ) : (
        <>
          <span className="log-dir" title={f.dir === "tx" ? txLabel : rxLabel} aria-label={f.dir === "tx" ? txLabel : rxLabel}>
            {f.dir === "tx" ? "→" : "←"}
          </span>
          {f.peer && <span className={`log-peer peer-${peerColor(f.peer)}`}>{f.peer}</span>}
        </>
      )}
      <span className="log-data">
        {mode === "hex" ? (
          <span className="log-hex">{frameHex(f)}</span>
        ) : mode === "both" ? (
          <>
            <span className="log-line">{renderAscii(f, ansi)}</span>
            <span className="log-line log-hex log-hex-sub">{frameHex(f)}</span>
          </>
        ) : (
          renderAscii(f, ansi)
        )}
      </span>
    </div>
  );
});

async function copyText(s: string) {
  try {
    await navigator.clipboard.writeText(s);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = s;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

export function LogView({ sessionId }: { sessionId: SessionId }) {
  const t = useT();
  const view = useApp((s) => s.sessions[sessionId]?.view);
  const state = useApp((s) => s.sessions[sessionId]?.info.state);
  const transport = useApp((s) => s.sessions[sessionId]?.info.config.transport);
  const peersKey = useApp((s) => s.sessions[sessionId]?.info.peers.join("\u0000") ?? "");
  const monKind = monitorKind(transport);
  const shKind = shareKind(transport);
  const sideKey = monKind ? (monitorSides(transport) as string[]).join("\u0000") : "";
  const sides = useMemo(() => (sideKey ? sideKey.split("\u0000") : null), [sideKey]);
  const lang = useApp((s) => s.settings?.language ?? "en");
  // Shares: the local side, the network side's label ("clients" / the remote address) and peers.
  const shareLocal = shKind ? shareLocalName(transport) : "";
  const shareNet =
    shKind && transport && (transport.type === "serialShare" || transport.type === "virtualShare")
      ? transport.net.mode === "tcpServer"
        ? t("share.log.clients")
        : shareNetLabel(transport.net)
      : "";
  const sharePeers = useMemo(
    () => (shKind && peersKey ? shareNetPeers(peersKey.split("\u0000"), shareLocal) : []),
    [shKind, peersKey, shareLocal],
  );
  const routed = !!sides || !!shKind;
  const routeLabels = useMemo<RouteLabels | null>(
    () =>
      routed
        ? {
            injected: t("mon.log.you"),
            sentTitle: (from, to) => t("mon.log.sentTitle", { from, to }),
            injectedTitle: (to) => t("mon.log.injectedTitle", { to }),
          }
        : null,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [routed, lang],
  );
  const routeOf = useMemo<RouteFn | null>(() => {
    if (sides) return (dir, peer) => frameRoute(dir, peer, sides);
    if (shKind) return (dir, peer) => shareRoute(dir, peer, shareLocal, shareNet);
    return null;
  }, [sides, shKind, shareLocal, shareNet]);
  const routeCh = !routeLabels
    ? 0
    : sides
      ? routeWidth(sides, routeLabels.injected)
      : shareRouteWidth(shareLocal, sharePeers, shareNet, routeLabels.injected);

  // Find-bar side filter: monitors (by side) and shares (local side / network / one peer).
  const sideOptions = useMemo<SideOption[] | null>(() => {
    if (sides)
      return sideFilterOptions(monKind).map((v) => ({
        value: v,
        label:
          v === "side0" || v === "side1"
            ? t("mon.filter.from", { side: sides[v === "side0" ? 0 : 1] })
            : v === "injected"
              ? t("mon.filter.injected")
              : t("mon.filter.all"),
        dot: v === "side0" ? "side-0" : v === "side1" ? "side-1" : undefined,
      }));
    if (shKind)
      return shareFilterOptions([shareLocal, ...sharePeers], shareLocal).map((v) => ({
        value: v,
        label:
          v === "local"
            ? t("mon.filter.from", { side: shareLocal })
            : v === "network"
              ? t("share.filter.network")
              : v === "injected"
                ? t("mon.filter.injected")
                : v.startsWith("peer:")
                  ? t("mon.filter.from", { side: v.slice(5) })
                  : t("share.filter.all"),
        dot:
          v === "local"
            ? `dot-${SHARE_LOCAL_COLOR}`
            : v.startsWith("peer:")
              ? `dot-${sharePeerColor(v.slice(5))}`
              : undefined,
      }));
    return null;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sides, monKind, shKind, shareLocal, sharePeers, lang]);
  const matchSide = (dir: "tx" | "rx", peer: string | undefined, filter: string) =>
    sides
      ? matchesSideFilter(dir, peer, filter as SideFilter, sides)
      : shKind
        ? matchesShareFilter(dir, peer, filter, shareLocal)
        : true;
  const highlights = useWorkspace((s) => s.workspace.highlights);
  const fontSize = useApp((s) => s.settings?.fontSize ?? 13);
  const rules = useMemo(() => compileRules(highlights), [highlights]);

  const mode: ViewMode = view?.mode ?? "ascii"; // LogView only renders the log modes
  const tsMode: TimestampMode = view?.timestamps ?? "absolute";
  const ansi = view?.ansiColors !== false;
  const showTx = view?.showTx !== false;

  const scrollRef = useRef<HTMLDivElement>(null);
  const probeRef = useRef<HTMLSpanElement>(null);
  const [, setTick] = useState(0);
  const [follow, setFollow] = useState(true);
  const followRef = useRef(true);
  const [newCount, setNewCount] = useState(0);
  const [metrics, setMetrics] = useState({ rowH: 20, charW: 7.8, cols: 100 });
  const pendingTrim = useRef(0);

  // ── selection ──
  const [selection, setSelection] = useState<Set<FrameEntry>>(() => new Set());
  const anchorIdx = useRef<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  // ── search ──
  const [search, setSearch] = useState<SearchState>({ open: false, query: "", kind: "text", dir: "all" });
  const [matches, setMatches] = useState<number[]>([]);
  const [current, setCurrent] = useState(-1);
  const searchInputRef = useRef<HTMLInputElement>(null);

  // ── buffer + visible rows ──
  const buf = frames.get(sessionId) ?? EMPTY;
  // buf mutates in place, so the filtered index is rebuilt on every render tick.
  const sideFilter = search.open && sideOptions ? (search.side ?? "all") : "all";
  let visible: number[] | null = null;
  if (!showTx || sideFilter !== "all") {
    visible = [];
    for (let i = 0; i < buf.length; i++) {
      const f = buf[i];
      if (!showTx && f.dir !== "rx") continue;
      if (sideFilter !== "all" && !matchSide(f.dir, f.peer, sideFilter)) continue;
      visible.push(i);
    }
  }
  const count = visible ? visible.length : buf.length;
  const frameAt = useCallback((i: number) => (visible ? buf[visible[i]] : buf[i]), [buf, visible]);

  // ── subscribe (rAF-batched) ──
  useEffect(() => {
    let raf = 0;
    let lastLen = frames.get(sessionId).length;
    const schedule = () => {
      if (!raf) raf = requestAnimationFrame(() => {
        raf = 0;
        setTick((x) => x + 1);
      });
    };
    const unsub = frames.subscribe(sessionId, (added) => {
      const len = frames.get(sessionId).length;
      const removed = lastLen + added.length - len;
      lastLen = len;
      if (!followRef.current) {
        if (removed > 0) pendingTrim.current += removed;
        let n = 0;
        const rxOnly = useApp.getState().sessions[sessionId]?.view.showTx === false;
        for (const f of added) if (!rxOnly || f.dir === "rx") n++;
        if (n) setNewCount((c) => c + n);
      }
      schedule();
    });
    const unclear = frames.onClear(sessionId, () => {
      lastLen = 0;
      setSelection(new Set());
      setMatches([]);
      setCurrent(-1);
      setNewCount(0);
      followRef.current = true;
      setFollow(true);
      schedule();
    });
    return () => {
      unsub();
      unclear();
      if (raf) cancelAnimationFrame(raf);
    };
  }, [sessionId]);

  // ── metrics: row height / char width / columns ──
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const probe = probeRef.current;
    if (!el || !probe) return;
    const measure = () => {
      const r = probe.getBoundingClientRect();
      const rowH = Math.max(12, Math.round(r.height)) + 2; // + row padding
      const charW = Math.max(4, r.width / 10);
      const gutter =
        (tsMode === "off" ? 0 : (tsMode === "absolute" ? 13 : 9) * charW) + (routeCh ? routeCh + 1 : 3) * charW + 24;
      const cols = Math.max(10, Math.floor((el.clientWidth - gutter) / charW));
      setMetrics((m) => (m.rowH === rowH && m.charW === charW && m.cols === cols ? m : { rowH, charW, cols }));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [fontSize, tsMode, routeCh]);

  const estimateSize = useCallback(
    (i: number) => {
      const f = frameAt(i);
      if (!f) return metrics.rowH;
      const n = f.bytes.length;
      const asciiLines = Math.max(1, Math.ceil(n / metrics.cols));
      const hexLines = Math.max(1, Math.ceil((n * 3) / metrics.cols));
      const lines = mode === "hex" ? hexLines : mode === "both" ? asciiLines + hexLines : asciiLines;
      return lines * (metrics.rowH - 2) + 2;
    },
    [frameAt, metrics, mode],
  );

  const virt = useVirtualizer({
    count,
    getScrollElement: () => scrollRef.current,
    estimateSize,
    overscan: 10,
    getItemKey: (i) => {
      const f = frameAt(i);
      return f ? frameUid(f) : i;
    },
  });

  // Reset cached sizes when layout-affecting settings change.
  useEffect(() => {
    virt.measure();
  }, [virt, metrics, mode, tsMode, ansi]);

  // ── follow (auto-scroll) ──
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    if (followRef.current) {
      const target = el.scrollHeight - el.clientHeight;
      if (Math.abs(el.scrollTop - target) > 1) el.scrollTop = target;
    } else if (pendingTrim.current > 0) {
      el.scrollTop = Math.max(0, el.scrollTop - pendingTrim.current * metrics.rowH);
      pendingTrim.current = 0;
    }
  });

  const onScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 6;
    if (atBottom !== followRef.current) {
      followRef.current = atBottom;
      setFollow(atBottom);
      if (atBottom) setNewCount(0);
    }
  };

  const scrollToEnd = useCallback(() => {
    followRef.current = true;
    setFollow(true);
    setNewCount(0);
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, []);

  const stopFollow = () => {
    followRef.current = false;
    setFollow(false);
  };

  // ── search ──
  const matcher = useMemo(
    () => (search.query ? makeMatcher(search.query, search.kind) : null),
    [search.query, search.kind],
  );
  const invalidQuery = search.query !== "" && matcher === null;
  const searchKey = `${search.open}|${search.query}|${search.kind}|${search.dir}|${sideFilter}|${ansi}|${showTx}`;
  const lastSearchRun = useRef({ key: "", len: -1, at: 0 });
  useEffect(() => {
    if (!search.open || !matcher) {
      if (matches.length) setMatches([]);
      if (current !== -1) setCurrent(-1);
      lastSearchRun.current = { key: searchKey, len: -1, at: 0 };
      return;
    }
    const keyChanged = lastSearchRun.current.key !== searchKey;
    const now = performance.now();
    if (!keyChanged && (count === lastSearchRun.current.len || now - lastSearchRun.current.at < 300)) {
      if (count !== lastSearchRun.current.len) {
        const id = setTimeout(() => setTick((x) => x + 1), 320);
        return () => clearTimeout(id);
      }
      return;
    }
    lastSearchRun.current = { key: searchKey, len: count, at: now };
    const out: number[] = [];
    for (let i = 0; i < count; i++) {
      const f = frameAt(i);
      if (!sideOptions && search.dir !== "all" && f.dir !== search.dir) continue;
      if (matcher(ansi ? framePlainText(f) : frameText(f), f.bytes)) out.push(i);
    }
    setMatches(out);
    if (keyChanged) {
      const next = out.length ? out.length - 1 : -1;
      setCurrent(next);
      if (next >= 0) {
        stopFollow();
        virt.scrollToIndex(out[next], { align: "center" });
      }
    } else if (current >= out.length) setCurrent(out.length - 1);
  });

  const matchSet = useMemo(() => new Set(matches), [matches]);
  const gotoMatch = (dir: 1 | -1) => {
    if (!matches.length) return;
    const n = current < 0 ? (dir > 0 ? 0 : matches.length - 1) : (current + dir + matches.length) % matches.length;
    setCurrent(n);
    stopFollow();
    virt.scrollToIndex(matches[n], { align: "center" });
  };

  const [focusTick, setFocusTick] = useState(0);
  const openSearch = useCallback(() => {
    setSearch((s) => ({ ...s, open: true }));
    setFocusTick((x) => x + 1);
  }, []);
  useEffect(() => {
    if (!focusTick) return;
    searchInputRef.current?.focus();
    searchInputRef.current?.select();
  }, [focusTick]);

  useEffect(
    () =>
      onTerminalCommand(sessionId, (cmd) => {
        if (cmd === "find") openSearch();
        else if (cmd === "scrollEnd") scrollToEnd();
      }),
    [sessionId, openSearch, scrollToEnd],
  );

  // ── selection & copy ──
  const selectedList = (): FrameEntry[] => {
    if (selection.size === 0) return [];
    const out: FrameEntry[] = [];
    for (let i = 0; i < count; i++) {
      const f = frameAt(i);
      if (selection.has(f)) out.push(f);
    }
    return out;
  };

  const copyAs = async (kind: "text" | "hex" | "c") => {
    const list = selectedList();
    if (!list.length) return;
    const s =
      kind === "text"
        ? list.map((f) => (ansi ? framePlainText(f) : frameText(f))).join("\n")
        : kind === "hex"
          ? list.map((f) => toHex(f.bytes)).join("\n")
          : toCArray(concatBytes(...list.map((f) => f.bytes)));
    await copyText(s);
    toast(t("log.copied", { n: list.length }), "success");
  };

  const indexFromEvent = (e: MouseEvent): number | null => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-index]");
    return el ? Number(el.dataset.index) : null;
  };

  const onRowClick = (e: MouseEvent) => {
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed && sel.toString().length > 0) return; // user is selecting text
    const i = indexFromEvent(e);
    if (i == null) {
      setSelection(new Set());
      return;
    }
    const f = frameAt(i);
    if (e.shiftKey && anchorIdx.current != null) {
      const [a, b] = [Math.min(anchorIdx.current, i), Math.max(anchorIdx.current, i)];
      const next = new Set<FrameEntry>();
      for (let k = a; k <= b; k++) next.add(frameAt(k));
      setSelection(next);
    } else if (e.metaKey || e.ctrlKey) {
      const next = new Set(selection);
      if (next.has(f)) next.delete(f);
      else next.add(f);
      setSelection(next);
      anchorIdx.current = i;
    } else {
      setSelection(selection.size === 1 && selection.has(f) ? new Set() : new Set([f]));
      anchorIdx.current = i;
    }
  };

  const onContextMenu = (e: MouseEvent) => {
    const i = indexFromEvent(e);
    if (i == null) return;
    e.preventDefault();
    const f = frameAt(i);
    if (!selection.has(f)) {
      setSelection(new Set([f]));
      anchorIdx.current = i;
    }
    setMenu({ x: e.clientX, y: e.clientY });
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const mod = e.metaKey || e.ctrlKey;
    if (mod && e.key.toLowerCase() === "c") {
      const sel = window.getSelection();
      if (sel && !sel.isCollapsed && sel.toString()) return; // native copy
      if (selection.size) {
        e.preventDefault();
        void copyAs("text");
      }
    } else if (mod && e.key.toLowerCase() === "a") {
      e.preventDefault();
      const all = new Set<FrameEntry>();
      for (let i = 0; i < count; i++) all.add(frameAt(i));
      setSelection(all);
    } else if (e.key === "Escape" && selection.size) {
      setSelection(new Set());
    } else if (e.key === "End") {
      scrollToEnd();
    }
  };

  const menuItems: MenuEntry[] = [
    {
      id: "copy-text",
      label: t("log.copyText"),
      icon: <IconClipboardText size={15} />,
      hint: selection.size > 1 ? t("log.nRows", { n: selection.size }) : shortcut("C"),
      onSelect: () => void copyAs("text"),
    },
    { id: "copy-hex", label: t("log.copyHex"), icon: <IconHexagon size={15} />, onSelect: () => void copyAs("hex") },
    { id: "copy-c", label: t("log.copyC"), icon: <IconCode size={15} />, onSelect: () => void copyAs("c") },
    "separator",
    {
      id: "decode",
      label: t("log.decode"),
      icon: <IconListSearch size={15} />,
      disabled: !hasCommand("decoder.open"),
      onSelect: () => runCommand("decoder.open"),
    },
    "separator",
    { id: "clear", label: t("log.clear"), icon: <IconTrash size={15} />, danger: true, onSelect: () => clearLog(sessionId) },
  ];

  const items = virt.getVirtualItems();
  const currentIdx = current >= 0 ? matches[current] : -1;

  return (
    <div className="log" style={{ ["--log-row-h" as string]: `${metrics.rowH}px` }}>
      {search.open && (
        <SearchBar
          inputRef={searchInputRef}
          state={search}
          onChange={(p) => setSearch((s) => ({ ...s, ...p }))}
          onClose={() => {
            // The side filter lives in the find bar: closing it shows every frame again.
            setSearch((s) => ({ ...s, open: false, side: "all" }));
            scrollRef.current?.focus();
          }}
          onNext={() => gotoMatch(1)}
          onPrev={() => gotoMatch(-1)}
          total={matches.length}
          current={current}
          invalid={invalidQuery}
          sideOptions={sideOptions ?? undefined}
        />
      )}
      <div
        ref={scrollRef}
        className={`log-scroll ts-${tsMode}`}
        tabIndex={0}
        role="log"
        aria-label={t("log.label")}
        aria-live="off"
        onScroll={onScroll}
        onClick={onRowClick}
        onContextMenu={onContextMenu}
        onKeyDown={onKeyDown}
      >
        <span ref={probeRef} className="log-probe" aria-hidden>
          0000000000
        </span>
        {count === 0 ? (
          <div className="log-empty">
            {sideFilter !== "all" && buf.length > 0
              ? t("mon.filter.empty")
              : state === "connected"
                ? t("log.emptyConnected") : state === "connecting" ? t("log.emptyConnecting") : t("log.empty")}
          </div>
        ) : (
          <div className="log-inner" style={{ height: virt.getTotalSize() }}>
            <div className="log-window" style={{ transform: `translateY(${items[0]?.start ?? 0}px)` }}>
              {items.map((it) => {
                const f = frameAt(it.index);
                if (!f) return null;
                const prev = it.index > 0 ? frameAt(it.index - 1) : null;
                const text = ansi ? framePlainText(f) : frameText(f);
                return (
                  <div key={it.key} data-index={it.index} ref={virt.measureElement}>
                    <Row
                      frame={f}
                      prevTs={prev ? prev.ts : null}
                      mode={mode}
                      ts={tsMode}
                      ansi={ansi}
                      hl={rules.length ? matchHighlight(rules, text, f.bytes) : null}
                      selected={selection.has(f)}
                      match={it.index === currentIdx ? 2 : matchSet.has(it.index) ? 1 : 0}
                      txLabel={t("log.tx")}
                      rxLabel={t("log.rx")}
                      routeOf={routeOf}
                      routeCh={routeCh}
                      routeLabels={routeLabels}
                    />
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
      {!follow && count > 0 && (
        <button type="button" className="log-pill" onClick={scrollToEnd}>
          {newCount > 0 ? t("log.newLines", { n: newCount > 9999 ? "9999+" : newCount }) : t("log.toEnd")}
          <IconArrowDown size={14} aria-hidden />
        </button>
      )}
      <Menu open={menu !== null} anchor={menu} onClose={() => setMenu(null)} items={menuItems} label={t("log.menu")} />
    </div>
  );
}
