// "Text" view: the session's byte stream rendered like a real terminal screen
// (line breaks, carriage returns, ANSI colors) — no timestamps, arrows or escape markers.
// The default view; the per-frame log (ASCII/HEX/Both) is in LogView.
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
import {
  IconArrowDown,
  IconClipboardText,
  IconTrash,
} from "@tabler/icons-react";
import type { HighlightColor, SessionId } from "../../api/types";
import { useApp } from "../../store/app";
import { useWorkspace } from "../../workspace/store";
import { retainScreen } from "../../store/screens";
import { onTerminalCommand } from "../../store/terminalBus";
import { clearLog } from "../../store/sessions";
import { toast } from "../../store/toast";
import { useT } from "../../i18n";
import { compileRules, makeMatcher, matchHighlight } from "../../lib/highlight";
import { ansiClass, ansiInline } from "../../lib/ansi";
import type { ScreenLine, TextScreen } from "../../lib/screen";
import { Menu, type MenuEntry } from "../common/Popover";
import { SearchBar, type SearchState } from "./SearchBar";

const encoder = new TextEncoder();

const Line = memo(function Line({
  line,
  hl,
  match,
}: {
  line: ScreenLine;
  hl: HighlightColor | null;
  match: 0 | 1 | 2;
}) {
  const cls =
    "text-line" +
    (hl ? ` hl hl-${hl}` : "") +
    (match === 2 ? " is-current" : match === 1 ? " is-match" : "");
  return (
    <div className={cls}>
      {line.segs.length === 0
        ? "​"
        : line.segs.map((s, i) => {
            const c =
              (s.tx ? "is-tx " : "") + (s.style ? ansiClass(s.style) : "");
            return (
              <span
                key={i}
                className={c || undefined}
                style={s.style ? ansiInline(s.style) : undefined}
              >
                {s.text}
              </span>
            );
          })}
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

export function TextView({ sessionId }: { sessionId: SessionId }) {
  const t = useT();
  const view = useApp((s) => s.sessions[sessionId]?.view);
  const state = useApp((s) => s.sessions[sessionId]?.info.state);
  const maxLines = useApp((s) => s.settings?.maxLogFrames ?? 100_000);
  const highlights = useWorkspace((s) => s.workspace.highlights);
  const rules = useMemo(() => compileRules(highlights), [highlights]);
  const ansi = view?.ansiColors !== false;
  const showTx = view?.showTx !== false;

  const [, setTick] = useState(0);
  const screenRef = useRef<{ screen: () => TextScreen } | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const followRef = useRef(true);
  const [follow, setFollow] = useState(true);
  const [newCount, setNewCount] = useState(0);
  const lastCount = useRef(0);
  const lastTrimmed = useRef(0);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  // ── screen subscription (rAF-batched) ──
  useEffect(() => {
    let raf = 0;
    const schedule = () => {
      if (!raf)
        raf = requestAnimationFrame(() => {
          raf = 0;
          setTick((x) => x + 1);
        });
    };
    const h = retainScreen(sessionId, { ansi, showTx, maxLines }, schedule);
    screenRef.current = h;
    lastCount.current = h.screen().lineCount();
    lastTrimmed.current = h.screen().trimmed;
    setTick((x) => x + 1);
    return () => {
      h.release();
      if (raf) cancelAnimationFrame(raf);
    };
  }, [sessionId, ansi, showTx, maxLines]);

  const screen = screenRef.current?.screen();
  const count = screen && !screen.isEmpty() ? screen.lineCount() : 0;
  const lineAt = useCallback((i: number) => screen?.line(i), [screen, count]); // eslint-disable-line react-hooks/exhaustive-deps

  // New-line counter while the user is scrolled up.
  useEffect(() => {
    if (!screen) return;
    const total = screen.lineCount() + screen.trimmed;
    const before = lastCount.current + lastTrimmed.current;
    if (!followRef.current && total > before)
      setNewCount((c) => c + (total - before));
    lastCount.current = screen.lineCount();
    lastTrimmed.current = screen.trimmed;
  });

  const virt = useVirtualizer({
    count,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 20,
    overscan: 20,
    getItemKey: (i) => lineAt(i)?.id ?? i,
  });

  // ── follow (auto-scroll) ──
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el || !followRef.current) return;
    const target = el.scrollHeight - el.clientHeight;
    if (Math.abs(el.scrollTop - target) > 1) el.scrollTop = target;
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

  // ── search ──
  const [search, setSearch] = useState<SearchState>({
    open: false,
    query: "",
    kind: "text",
    dir: "all",
  });
  const [matches, setMatches] = useState<number[]>([]);
  const [current, setCurrent] = useState(-1);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const matcher = useMemo(
    () => (search.query ? makeMatcher(search.query, search.kind) : null),
    [search.query, search.kind],
  );
  const invalidQuery = search.query !== "" && matcher === null;
  const searchKey = `${search.open}|${search.query}|${search.kind}`;
  const lastRun = useRef({ key: "", version: -1, at: 0 });

  useEffect(() => {
    if (!search.open || !matcher || !screen) {
      if (matches.length) setMatches([]);
      if (current !== -1) setCurrent(-1);
      lastRun.current = { key: searchKey, version: -1, at: 0 };
      return;
    }
    const keyChanged = lastRun.current.key !== searchKey;
    const now = performance.now();
    if (
      !keyChanged &&
      (screen.version === lastRun.current.version ||
        now - lastRun.current.at < 300)
    )
      return;
    lastRun.current = { key: searchKey, version: screen.version, at: now };
    const out: number[] = [];
    for (let i = 0; i < count; i++) {
      const l = screen.line(i);
      if (l && matcher(l.text, encoder.encode(l.text))) out.push(i);
    }
    setMatches(out);
    if (keyChanged) {
      const next = out.length ? out.length - 1 : -1;
      setCurrent(next);
      if (next >= 0) {
        followRef.current = false;
        setFollow(false);
        virt.scrollToIndex(out[next], { align: "center" });
      }
    } else if (current >= out.length) setCurrent(out.length - 1);
  });

  const matchSet = useMemo(() => new Set(matches), [matches]);
  const gotoMatch = (dir: 1 | -1) => {
    if (!matches.length) return;
    const n =
      current < 0
        ? dir > 0
          ? 0
          : matches.length - 1
        : (current + dir + matches.length) % matches.length;
    setCurrent(n);
    followRef.current = false;
    setFollow(false);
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

  // ── copy ──
  const allText = () =>
    screen
      ? screen
          .lines()
          .map((l) => l.text)
          .join("\n")
      : "";
  const copyAll = async () => {
    await copyText(allText());
    toast(t("log.copiedAll"), "success");
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "End") scrollToEnd();
  };
  const onContextMenu = (e: MouseEvent) => {
    e.preventDefault();
    setMenu({ x: e.clientX, y: e.clientY });
  };
  const menuItems: MenuEntry[] = [
    {
      id: "copy-sel",
      label: t("log.copySelection"),
      icon: <IconClipboardText size={15} />,
      disabled: !window.getSelection()?.toString(),
      onSelect: () => void copyText(window.getSelection()?.toString() ?? ""),
    },
    {
      id: "copy-all",
      label: t("log.copyAll"),
      icon: <IconClipboardText size={15} />,
      onSelect: () => void copyAll(),
    },
    "separator",
    {
      id: "clear",
      label: t("log.clear"),
      icon: <IconTrash size={15} />,
      danger: true,
      onSelect: () => clearLog(sessionId),
    },
  ];

  const items = virt.getVirtualItems();
  const currentIdx = current >= 0 ? matches[current] : -1;

  return (
    <div className="log">
      {search.open && (
        <SearchBar
          inputRef={searchInputRef}
          state={search}
          showDir={false}
          onChange={(p) => setSearch((s) => ({ ...s, ...p }))}
          onClose={() => {
            setSearch((s) => ({ ...s, open: false }));
            scrollRef.current?.focus();
          }}
          onNext={() => gotoMatch(1)}
          onPrev={() => gotoMatch(-1)}
          total={matches.length}
          current={current}
          invalid={invalidQuery}
        />
      )}
      <div
        ref={scrollRef}
        className="log-scroll text-scroll"
        tabIndex={0}
        role="log"
        aria-label={t("log.label")}
        aria-live="off"
        onScroll={onScroll}
        onKeyDown={onKeyDown}
        onContextMenu={onContextMenu}
      >
        {count === 0 ? (
          <div className="log-empty">
            {state === "connected"
              ? t("log.emptyConnected")
              : state === "connecting"
                ? t("log.emptyConnecting")
                : t("log.empty")}
          </div>
        ) : (
          <div className="log-inner" style={{ height: virt.getTotalSize() }}>
            <div
              className="log-window"
              style={{ transform: `translateY(${items[0]?.start ?? 0}px)` }}
            >
              {items.map((it) => {
                const l = lineAt(it.index);
                if (!l) return null;
                return (
                  <div
                    key={it.key}
                    data-index={it.index}
                    ref={virt.measureElement}
                  >
                    <Line
                      line={l}
                      hl={
                        rules.length && l.text
                          ? matchHighlight(
                              rules,
                              l.text,
                              encoder.encode(l.text),
                            )
                          : null
                      }
                      match={
                        it.index === currentIdx
                          ? 2
                          : matchSet.has(it.index)
                            ? 1
                            : 0
                      }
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
          {newCount > 0
            ? t("log.newLines", { n: newCount > 9999 ? "9999+" : newCount })
            : t("log.toEnd")}
          <IconArrowDown size={14} aria-hidden />
        </button>
      )}
      <Menu
        open={menu !== null}
        anchor={menu}
        onClose={() => setMenu(null)}
        items={menuItems}
        label={t("log.menu")}
      />
    </div>
  );
}
