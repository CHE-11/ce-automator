import { useState } from "react";
import { Footprints, Search } from "lucide-react";
import type { StepsSessionEntry } from "@type/browser";
import { cn } from "@/lib/cn";
import { clock, useStepImage } from "@/lib/steps-format";

type StepsLibraryProps = {
  items: StepsSessionEntry[];
  selected: string;
  liveId: string;
  onSelect: (id: string) => void;
};

export function StepsLibrary({ items, selected, liveId, onSelect }: StepsLibraryProps) {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();
  const shown = needle
    ? items.filter((item) => item.title.toLowerCase().includes(needle) || item.apps.some((app) => app.toLowerCase().includes(needle)))
    : items;
  const groups = groupByDay(shown);

  return (
    <aside id="steps-library" className="flex w-72 shrink-0 flex-col border-r border-zinc-800">
      {items.length > 3 ? (
        <div id="steps-library-search" className="relative border-b border-zinc-800 p-2">
          <Search id="steps-library-search-icon" className="pointer-events-none absolute top-1/2 left-4 size-3.5 -translate-y-1/2 text-zinc-500" aria-hidden />
          <input
            id="steps-library-search-input"
            value={query}
            placeholder="Search sessions"
            aria-label="Search sessions"
            className="h-7 w-full rounded-md border border-zinc-700 bg-zinc-950 pr-2 pl-7 text-sm text-zinc-100 placeholder:text-zinc-600"
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
      ) : null}
      {items.length === 0 ? (
        <div id="steps-library-empty" className="flex flex-col items-center gap-2 px-6 py-10 text-center">
          <Footprints id="steps-library-empty-icon" className="size-8 text-zinc-700" aria-hidden />
          <p id="steps-library-empty-text" className="text-sm text-zinc-500">
            Recorded sessions show up here. Each one keeps its screenshots, written steps, and summary.
          </p>
        </div>
      ) : shown.length === 0 ? (
        <p id="steps-library-none" className="px-4 py-3 text-sm text-zinc-500">
          No sessions match.
        </p>
      ) : (
        <div id="steps-library-items" className="min-h-0 flex-1 overflow-y-auto pb-2">
          {groups.map((group) => (
            <section id={`steps-library-group-${group.id}`} key={group.id}>
              <h3 id={`steps-library-group-${group.id}-title`} className="px-3 pt-3 pb-1 text-[11px] font-medium tracking-wide text-zinc-500 uppercase">
                {group.label}
              </h3>
              {group.items.map((item) => (
                <LibraryItem key={item.id} item={item} active={item.id === selected} live={item.id === liveId} onSelect={() => onSelect(item.id)} />
              ))}
            </section>
          ))}
        </div>
      )}
    </aside>
  );
}

function LibraryItem({ item, active, live, onSelect }: { item: StepsSessionEntry; active: boolean; live: boolean; onSelect: () => void }) {
  const thumb = useStepImage(item.id, item.thumb);
  const id = `steps-library-item-${item.id}`;
  return (
    <button
      id={id}
      type="button"
      aria-current={active}
      className={cn("flex w-full gap-2.5 px-3 py-2 text-left hover:bg-zinc-900", active && "bg-zinc-900 ring-1 ring-zinc-800 ring-inset")}
      onClick={onSelect}
    >
      <span id={`${id}-thumb`} className="relative h-12 w-20 shrink-0 overflow-hidden rounded bg-zinc-900 ring-1 ring-zinc-800">
        {thumb ? <img id={`${id}-thumb-image`} src={thumb} alt="" className="size-full object-cover" /> : null}
        {live ? (
          <span id={`${id}-live`} className="absolute top-1 left-1 inline-flex items-center gap-1 rounded bg-rose-600 px-1 text-[9px] font-semibold text-white uppercase">
            <span id={`${id}-live-dot`} className="size-1.5 animate-pulse rounded-full bg-white" />
            Live
          </span>
        ) : null}
      </span>
      <span id={`${id}-text`} className="flex min-w-0 flex-1 flex-col">
        <span id={`${id}-title`} className="truncate text-sm text-zinc-100">
          {item.title || "Steps"}
        </span>
        <span id={`${id}-meta`} className="truncate text-xs text-zinc-500 tabular-nums">
          {item.stepCount} {item.stepCount === 1 ? "step" : "steps"} · {clock(item.durationMs)} · {new Date(item.createdAt).toLocaleTimeString(undefined, { timeStyle: "short" })}
        </span>
        {item.apps.length > 0 ? (
          <span id={`${id}-apps`} className="truncate text-xs text-zinc-600">
            {item.apps.slice(0, 3).join(", ")}
            {item.apps.length > 3 ? ` +${item.apps.length - 3}` : ""}
          </span>
        ) : null}
      </span>
    </button>
  );
}

function groupByDay(items: StepsSessionEntry[]) {
  const today = startOfDay(Date.now());
  const day = 24 * 60 * 60 * 1000;
  const groups: { id: string; label: string; items: StepsSessionEntry[] }[] = [];
  for (const item of items) {
    const start = startOfDay(item.createdAt);
    const id = String(start);
    const label =
      start === today
        ? "Today"
        : start === today - day
          ? "Yesterday"
          : new Date(start).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric", year: start < today - 300 * day ? "numeric" : undefined });
    const group = groups.find((entry) => entry.id === id);
    if (group) group.items.push(item);
    else groups.push({ id, label, items: [item] });
  }
  return groups;
}

function startOfDay(ms: number) {
  const date = new Date(ms);
  date.setHours(0, 0, 0, 0);
  return date.getTime();
}
