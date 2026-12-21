import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FavIcon } from "@/components/FavIcon";
import { IconButton } from "@/components/IconButton";
import { PopupFrame } from "@/components/PopupFrame";
import { closePopup, createTab, navigate } from "@/lib/browser-client";
import { CHROME, historyIconClass, historyMetaClass, historyRowClass, historyTitleClass, metric } from "@/lib/chrome-metrics";
import { cn } from "@/lib/cn";
import { focusRow } from "@/lib/focus-ring";
import { hostOf } from "@/lib/format";
import { useHistorySearch } from "@/lib/history-search";
import { matchesPinned } from "@/lib/pins";
import { absoluteTime, relativeTime } from "@/lib/time";
import { useHistoryState, useSettings, useTabs } from "@/lib/use-browser";
import { HistoryHit } from "@type/browser";
import { History, Search, SearchX, SquareArrowOutUpRight, X } from "lucide-react";

const PANEL_LIMIT = 10;

function openVisit(url: string, activeId: number | null) {
  if (activeId === null) {
    void createTab(url);
  } else {
    void navigate(activeId, url);
  }
  void closePopup();
}

function HistoryPopoverRow({
  item,
  activeId,
  selected,
}: {
  item: HistoryHit;
  activeId: number | null;
  selected: boolean;
}) {
  const domId = `history-popover-${item.id}`;
  const when = new Date(item.lastVisited).toISOString();
  const title = item.title || hostOf(item.url);
  return (
    <button
      id={domId}
      type="button"
      title={item.url}
      className={cn(
        "flex w-full items-center gap-3 rounded-md text-left hover:bg-zinc-800",
        selected && "bg-zinc-800",
        historyRowClass,
        focusRow,
      )}
      onClick={() => openVisit(item.url, activeId)}
    >
      <FavIcon id={`${domId}-icon`} url={item.url} className={historyIconClass} />
      <span id={`${domId}-body`} className="min-w-0 flex-1">
        <span id={`${domId}-title`} className={historyTitleClass}>
          {title}
        </span>
        <span id={`${domId}-host`} className={cn(historyMetaClass, "block")}>
          {hostOf(item.url)}
        </span>
        {item.snippet ? (
          <span id={`${domId}-snippet`} className="mt-0.5 line-clamp-2 block text-[length:var(--history-meta)] text-zinc-500">
            {item.snippet}
          </span>
        ) : null}
      </span>
      <span id={`${domId}-time`} className={cn(historyMetaClass, "shrink-0")} title={absoluteTime(when)}>
        {relativeTime(when)}
      </span>
    </button>
  );
}

export function HistoryPopover() {
  const { history, loaded } = useHistoryState();
  const settings = useSettings();
  const { activeId } = useTabs();
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const searching = useRef(false);
  const searched = useHistorySearch(history, query);
  const pins = settings?.pinnedTabs ?? [];
  const rows = useMemo(() => {
    const visible = searched.filter((item) => !matchesPinned(item.url, pins));
    return query.trim() ? visible : visible.slice(0, PANEL_LIMIT);
  }, [pins, query, searched]);
  const selected = rows.length === 0 ? 0 : Math.min(highlight, rows.length - 1);
  const selectedId = rows[selected]?.id;

  useEffect(() => {
    setHighlight(0);
  }, [query]);

  useLayoutEffect(() => {
    const active = query.length > 0;
    if (active && !searching.current) {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(query.length, query.length);
    }
    searching.current = active;
  }, [query]);

  useEffect(() => {
    if (selectedId === undefined) {
      return;
    }
    document.getElementById(`history-popover-${selectedId}`)?.scrollIntoView({ block: "nearest" });
  }, [selectedId]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        if (query) {
          setQuery("");
          return;
        }
        void closePopup();
        return;
      }
      if (event.key === "Enter" && event.target instanceof HTMLButtonElement) {
        return;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        setHighlight((current) => {
          if (rows.length === 0) {
            return 0;
          }
          const next = event.key === "ArrowDown" ? current + 1 : current - 1;
          return (next + rows.length) % rows.length;
        });
        return;
      }
      if (event.key === "Enter") {
        const item = rows[selected];
        if (!item) {
          return;
        }
        event.preventDefault();
        openVisit(item.url, activeId);
        return;
      }
      if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement) {
        return;
      }
      if (event.key.length === 1) {
        event.preventDefault();
        setQuery((value) => value + event.key);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [activeId, query, rows, selected]);

  const historyPage = query.trim() ? `ce://history?q=${encodeURIComponent(query.trim())}` : "ce://history";

  return (
    <PopupFrame id="history-popover" width={metric(settings?.historyPanelWidth, CHROME.historyPanelWidth)} maxHeight={520} ready={loaded}>
      <div id="history-popover-header" className="flex items-center justify-between gap-2 py-1 pr-1 pl-4">
        <h2 id="history-popover-title" className="text-sm font-medium">
          History
        </h2>
        <IconButton id="history-popover-close" label="Close" onClick={() => void closePopup()}>
          <X id="history-popover-close-icon" aria-hidden />
        </IconButton>
      </div>
      {query ? (
        <label id="history-popover-search" className="mx-2 mb-1 flex h-8 items-center gap-2 rounded-md border border-zinc-700 bg-zinc-950 px-2">
          <Search id="history-popover-search-icon" className="size-4 shrink-0 text-zinc-500" aria-hidden />
          <input
            id="history-popover-search-input"
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search titles, addresses, and page text"
            className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-zinc-500"
          />
        </label>
      ) : null}
      <div id="history-popover-list" className="px-1 pb-1">
        {rows.length === 0 ? (
          <div id="history-popover-empty" className="flex flex-col items-center gap-2 px-4 py-8 text-sm text-zinc-500">
            {query.trim() ? (
              <>
                <SearchX id="history-popover-empty-icon" className="size-6" aria-hidden />
                No history matches that search.
              </>
            ) : (
              <>
                <History id="history-popover-empty-icon" className="size-6" aria-hidden />
                Pages you visit appear here.
              </>
            )}
          </div>
        ) : (
          rows.map((item, index) => (
            <HistoryPopoverRow key={item.id} item={item} activeId={activeId} selected={index === selected} />
          ))
        )}
      </div>
      <div id="history-popover-footer" className="border-t border-zinc-800">
        <button
          id="history-popover-open"
          type="button"
          className={cn(
            "flex w-full items-center justify-between gap-3 px-4 py-3 text-left text-sm hover:bg-zinc-800",
            focusRow,
          )}
          onClick={() => {
            void createTab(historyPage);
            void closePopup();
          }}
        >
          <span id="history-popover-open-label">Open History</span>
          <SquareArrowOutUpRight id="history-popover-open-icon" className="size-4 shrink-0 text-zinc-400" aria-hidden />
        </button>
      </div>
    </PopupFrame>
  );
}
