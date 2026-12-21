import { useEffect, useMemo, useRef, useState } from "react";
import { History, Search, SearchX, Trash2 } from "lucide-react";
import { Button } from "@/components/Button";
import { EmptyState } from "@/components/EmptyState";
import { FavIcon } from "@/components/FavIcon";
import { IconButton } from "@/components/IconButton";
import { PageShell } from "@/components/PageShell";
import { SkeletonRows } from "@/components/Skeleton";
import { createTab, removeHistory } from "@/lib/browser-client";
import { ClearHistoryDialog } from "./ClearHistoryDialog";
import { hostOf } from "@/lib/format";
import { useHistorySearch } from "@/lib/history-search";
import { matchesPinned } from "@/lib/pins";
import { useRoute } from "@/lib/route";
import { absoluteTime, relativeTime } from "@/lib/time";
import { useHistoryState, useSettings } from "@/lib/use-browser";
import { HistoryItem } from "../../../../types/browser";


function dayLabel(ms: number) {
  const date = new Date(ms);
  const today = new Date();
  const yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  if (date.toDateString() === today.toDateString()) {
    return "Today";
  }
  if (date.toDateString() === yesterday.toDateString()) {
    return "Yesterday";
  }
  return date.toLocaleDateString(undefined, { dateStyle: "long" });
}

function HistoryRow({ item, snippet }: { item: HistoryItem; snippet?: string }) {
  const domId = `history-${item.id}`;
  const when = new Date(item.lastVisited).toISOString();
  return (
    <div id={domId} className="group flex items-center gap-3 rounded-md border border-zinc-800 bg-zinc-900 px-3 py-3 hover:bg-zinc-800/70">
      <FavIcon id={`${domId}-icon`} url={item.url} className="size-5" />
      <div id={`${domId}-body`} className="min-w-0 flex-1">
        <button
          id={`${domId}-title`}
          type="button"
          title={item.title}
          className="block max-w-full truncate text-left text-sm text-zinc-100 hover:underline"
          onClick={() => void createTab(item.url)}
        >
          {item.title || hostOf(item.url)}
        </button>
        <button
          id={`${domId}-url`}
          type="button"
          title={item.url}
          className="block max-w-full truncate text-left text-xs text-zinc-500 hover:text-sky-400"
          onClick={() => void createTab(item.url)}
        >
          {item.url}
        </button>
        {snippet ? (
          <p id={`${domId}-snippet`} className="mt-1 line-clamp-2 text-xs text-zinc-400">
            {snippet}
          </p>
        ) : null}
      </div>
      <div id={`${domId}-meta`} className="hidden shrink-0 text-right text-xs text-zinc-500 sm:block">
        <div id={`${domId}-time`} title={absoluteTime(when)}>
          {relativeTime(when)}
        </div>
        {item.visitCount > 1 ? (
          <div id={`${domId}-count`}>
            {item.visitCount} visits
          </div>
        ) : null}
      </div>
      <IconButton id={`${domId}-remove`} label="Remove from history" onClick={() => void removeHistory(item.id)}>
        <Trash2 id={`${domId}-remove-icon`} aria-hidden />
      </IconButton>
    </div>
  );
}

export function HistoryPage() {
  const { history, loaded } = useHistoryState();
  const settings = useSettings();
  const route = useRoute();
  const routeQuery = route.kind === "page" && route.page === "history" ? (route.params.get("q") ?? "") : "";
  const [query, setQuery] = useState(routeQuery);
  const routeQuerySeen = useRef(routeQuery);
  const [clearOpen, setClearOpen] = useState(false);
  const searched = useHistorySearch(history, query);
  const pins = settings?.pinnedTabs ?? [];

  useEffect(() => {
    if (routeQuery === routeQuerySeen.current) {
      return;
    }
    routeQuerySeen.current = routeQuery;
    setQuery(routeQuery);
  }, [routeQuery]);

  const groups = useMemo(() => {
    const visible = searched.filter((item) => !matchesPinned(item.url, pins));
    const byDay = new Map<string, typeof visible>();
    for (const item of visible) {
      const label = dayLabel(item.lastVisited);
      byDay.set(label, [...(byDay.get(label) ?? []), item]);
    }
    return [...byDay.entries()];
  }, [pins, searched]);

  return (
    <PageShell
      id="history-page"
      page="history"
      title="History"
      actions={
        <>
          <label id="history-page-search" className="flex h-8 w-64 items-center gap-2 rounded-md border border-zinc-700 bg-zinc-900 px-2">
            <Search id="history-page-search-icon" className="size-4 text-zinc-500" aria-hidden />
            <input
              id="history-page-search-input"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search titles, addresses, and page text"
              className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-zinc-500"
            />
          </label>
          <Button id="history-page-clear" variant="outline" disabled={history.length === 0} onClick={() => setClearOpen(true)}>
            Clear
          </Button>
        </>
      }
    >
      {clearOpen ? <ClearHistoryDialog history={history} onClose={() => setClearOpen(false)} /> : null}
      <div id="history-page-list" className="mx-auto flex max-w-3xl flex-col gap-6">
        {!loaded ? (
          <SkeletonRows id="history-page-loading" rows={8} icon />
        ) : groups.length === 0 ? (
          query.trim() ? (
            <EmptyState id="history-page-empty" icon={SearchX} title="No history matches that search" hint="Search looks at titles, addresses and the text of pages you read." />
          ) : (
            <EmptyState id="history-page-empty" icon={History} title="No history yet" hint="Pages you visit appear here. InPrivate tabs are left out." />
          )
        ) : (
          groups.map(([label, items]) => (
            <section key={label} id={`history-page-day-${label.replace(/\W+/g, "-")}`} className="flex flex-col gap-2">
              <h2 id={`history-page-day-${label.replace(/\W+/g, "-")}-title`} className="text-xs font-semibold uppercase tracking-wide text-zinc-500">
                {label}
              </h2>
              {items.map((item) => (
                <HistoryRow key={item.id} item={item} snippet={item.snippet} />
              ))}
            </section>
          ))
        )}
      </div>
    </PageShell>
  );
}
