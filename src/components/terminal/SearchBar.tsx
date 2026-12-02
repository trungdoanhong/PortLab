import type { RefObject } from "react";
import {
  IconChevronDown,
  IconChevronUp,
  IconSearch,
  IconX,
} from "@tabler/icons-react";
import type { MatchKind } from "../../api/types";
import { useT } from "../../i18n";
import { IconButton } from "../common/controls";

export interface SearchState {
  open: boolean;
  query: string;
  kind: MatchKind;
  dir: "all" | "tx" | "rx";
}

export function SearchBar({
  inputRef,
  state,
  onChange,
  onClose,
  onNext,
  onPrev,
  total,
  current,
  invalid,
  showDir = true,
}: {
  inputRef: RefObject<HTMLInputElement | null>;
  state: SearchState;
  onChange(p: Partial<SearchState>): void;
  onClose(): void;
  onNext(): void;
  onPrev(): void;
  total: number;
  current: number;
  invalid: boolean;
  /** Hide the TX/RX filter (Text view has no per-frame direction). */
  showDir?: boolean;
}) {
  const t = useT();
  const toggleKind = (k: MatchKind) =>
    onChange({ kind: state.kind === k ? "text" : k });
  const dirs: SearchState["dir"][] = ["all", "tx", "rx"];
  return (
    <div className="log-search" role="search">
      <IconSearch size={14} className="log-search-icon" aria-hidden />
      <input
        ref={inputRef}
        className={`log-search-input${invalid ? " is-invalid" : ""}`}
        value={state.query}
        placeholder={
          state.kind === "hex"
            ? t("search.placeholderHex")
            : t("search.placeholder")
        }
        aria-label={t("search.label")}
        aria-invalid={invalid}
        spellCheck={false}
        onChange={(e) => onChange({ query: e.target.value })}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            if (e.shiftKey) onPrev();
            else onNext();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          }
        }}
      />
      <span className="log-search-count" aria-live="polite">
        {invalid
          ? t("search.invalid")
          : state.query
            ? total
              ? `${current + 1}/${total}`
              : t("search.none")
            : ""}
      </span>
      <IconButton
        label={t("search.regex")}
        size="sm"
        active={state.kind === "regex"}
        onClick={() => toggleKind("regex")}
        className="log-search-toggle"
      >
        <span className="pl-mono">.*</span>
      </IconButton>
      <IconButton
        label={t("search.hex")}
        size="sm"
        active={state.kind === "hex"}
        onClick={() => toggleKind("hex")}
        className="log-search-toggle"
      >
        <span className="pl-mono">0x</span>
      </IconButton>
      {showDir && (
        <button
          type="button"
          className="log-search-dir"
          title={t("search.dirTitle")}
          aria-label={`${t("search.dirTitle")}: ${t(`search.dir.${state.dir}`)}`}
          onClick={() =>
            onChange({ dir: dirs[(dirs.indexOf(state.dir) + 1) % dirs.length] })
          }
        >
          {t(`search.dir.${state.dir}`)}
        </button>
      )}
      <span className="log-search-sep" />
      <IconButton
        label={t("search.prev")}
        size="sm"
        onClick={onPrev}
        disabled={!total}
      >
        <IconChevronUp size={14} />
      </IconButton>
      <IconButton
        label={t("search.next")}
        size="sm"
        onClick={onNext}
        disabled={!total}
      >
        <IconChevronDown size={14} />
      </IconButton>
      <IconButton label={t("search.close")} size="sm" onClick={onClose}>
        <IconX size={14} />
      </IconButton>
    </div>
  );
}
