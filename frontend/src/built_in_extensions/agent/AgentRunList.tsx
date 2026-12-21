import { useState, type ReactNode } from "react";
import { CornerDownRight, Eye, GitCompareArrows, Pause, Play, RotateCcw, Search, Square, Trash2, X } from "lucide-react";
import type { AgentRun, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { cn } from "@/lib/cn";
import { isActiveRun } from "@/lib/use-agent-run";
import { formatTokens, inputClassName, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type Props = {
  runs: AgentRun[];
  tabs: TabInfo[];
  selectedId: number | null;
  onSelect: (id: number) => void;
  onDelete: (id: number) => void;
  onClear: () => void;
  onClose: () => void;
  onShowTab: (tabId: number) => void;
  onPause?: (id: number) => void;
  onResume?: (id: number) => void;
  onStop?: (id: number) => void;
  onDuplicate?: (run: AgentRun) => void;
  onCompare?: (runId: number) => void;
  /** Sits where the back button is. The page uses it to collapse the task list. */
  toolbarEnd?: ReactNode;
  /** Prefix for element ids, so a second list can sit beside this one. */
  listId?: string;
};

type RunFilter = "all" | "active" | "needs_you" | "failed" | "helpers";

function needsUser(run: AgentRun) {
  return !!run.approval || run.status === "waiting" || run.status === "paused" || !!run.dialog;
}

function startOfToday() {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
}

function when(at: number, today: number) {
  const date = new Date(at);
  return at >= today
    ? date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : date.toLocaleDateString([], { month: "short", day: "numeric" });
}

/** Every task in this window, searchable, with helpers under the task that started them. */
export function AgentRunList({
  runs,
  tabs,
  selectedId,
  onSelect,
  onDelete,
  onClear,
  onClose,
  onShowTab,
  onPause,
  onResume,
  onStop,
  onDuplicate,
  onCompare,
  toolbarEnd,
  listId = "agent-runs",
}: Props) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<RunFilter>("all");
  const needle = query.trim().toLowerCase();
  const tabTitle = (tabId: number) => {
    const tab = tabs.find((item) => item.id === tabId);
    if (!tab) {
      return `Tab ${tabId}`;
    }
    return tab.title || tab.url || `Tab ${tabId}`;
  };
  const matches = (run: AgentRun) =>
    !needle ||
    run.goal.toLowerCase().includes(needle) ||
    run.result.toLowerCase().includes(needle) ||
    tabTitle(run.tabId).toLowerCase().includes(needle);

  const counts = {
    all: runs.length,
    active: runs.filter((run) => isActiveRun(run)).length,
    needs_you: runs.filter(needsUser).length,
    failed: runs.filter((run) => run.status === "failed").length,
    helpers: runs.filter((run) => run.parent !== null).length,
  };

  const filterChips: { id: RunFilter; label: string; count: number }[] = [
    { id: "all", label: "All", count: counts.all },
    { id: "active", label: "Active", count: counts.active },
    { id: "needs_you", label: "Needs you", count: counts.needs_you },
    { id: "failed", label: "Failed", count: counts.failed },
    { id: "helpers", label: "Helpers", count: counts.helpers },
  ];

  const matchesFilter = (run: AgentRun) => {
    switch (filter) {
      case "active":
        return isActiveRun(run);
      case "needs_you":
        return needsUser(run);
      case "failed":
        return run.status === "failed";
      case "helpers":
        return run.parent !== null;
      default:
        return true;
    }
  };

  const ids = new Set(runs.map((run) => run.id));
  const childCountByParent = new Map<number, number>();
  for (const run of runs) {
    if (run.parent !== null) {
      childCountByParent.set(run.parent, (childCountByParent.get(run.parent) ?? 0) + 1);
    }
  }

  let visibleRoots: AgentRun[];
  let childrenFor: (root: AgentRun) => AgentRun[];
  if (filter === "all") {
    const roots = runs.filter((run) => run.parent === null || !ids.has(run.parent));
    visibleRoots = roots.filter((run) => matches(run) || runs.some((child) => child.parent === run.id && matches(child)));
    childrenFor = (root) =>
      runs.filter((child) => child.parent === root.id && (!needle || matches(root) || matches(child)));
  } else {
    const filtered = runs.filter((run) => matchesFilter(run) && matches(run));
    const filteredIds = new Set(filtered.map((run) => run.id));
    visibleRoots = filtered.filter((run) => run.parent === null || !filteredIds.has(run.parent));
    childrenFor = (root) => filtered.filter((child) => child.parent === root.id);
  }

  const today = startOfToday();
  const groups = [
    { id: "today", label: "Today", runs: visibleRoots.filter((run) => run.started >= today) },
    { id: "earlier", label: "Earlier", runs: visibleRoots.filter((run) => run.started < today) },
  ].filter((group) => group.runs.length > 0);
  const finished = runs.some((run) => !isActiveRun(run));

  const row = (run: AgentRun, child: boolean, stripe: number) => {
    const active = isActiveRun(run);
    const totalTokens = run.tokensIn + run.tokensOut;
    const helperCount = childCountByParent.get(run.id) ?? 0;
    const selected = selectedId === run.id;
    const details = [
      run.approval ? "Needs you" : STATUS_TEXT[run.status],
      `${run.actions} ${run.actions === 1 ? "action" : "actions"}`,
      totalTokens > 0 ? `${formatTokens(totalTokens)} tok` : null,
      !child && helperCount > 0 ? `${helperCount} ${helperCount === 1 ? "helper" : "helpers"}` : null,
      run.source === "mcp" ? "MCP" : null,
      run.background ? "background" : null,
      tabTitle(run.tabId),
    ].filter(Boolean);
    return (
      <li
        id={`${listId}-item-${run.id}`}
        key={run.id}
        className={cn(
          "group flex flex-col",
          child && "ml-3 border-l border-zinc-800",
          selected ? "bg-sky-950/40 hover:bg-sky-900/55" : stripe % 2 === 0 ? "bg-zinc-900/75 hover:bg-zinc-800" : "bg-zinc-950 hover:bg-zinc-800",
        )}
      >
        <button
          id={`${listId}-item-${run.id}-open`}
          type="button"
          className="flex min-w-0 items-start gap-2.5 px-3 py-2.5 text-left"
          onClick={() => onSelect(run.id)}
        >
          {child ? (
            <CornerDownRight id={`${listId}-item-${run.id}-tree`} className="mt-1 size-3.5 shrink-0 text-zinc-500" aria-hidden />
          ) : null}
          <span
            id={`${listId}-item-${run.id}-dot`}
            className={cn("mt-1.5 size-2 shrink-0 rounded-full", STATUS_TONE[run.status], active && "animate-pulse")}
          />
          <span id={`${listId}-item-${run.id}-body`} className="min-w-0 flex-1">
            <span id={`${listId}-item-${run.id}-goal`} className="line-clamp-3 text-[13px] leading-5 text-zinc-100">
              {child ? (
                <span className="mr-1.5 inline-block rounded bg-zinc-800 px-1 py-0 text-[9px] font-medium uppercase tracking-wide text-zinc-400">
                  Helper
                </span>
              ) : null}
              {run.goal}
            </span>
            <span
              id={`${listId}-item-${run.id}-meta`}
              className={cn(
                "mt-1 block text-[11px] leading-4",
                run.approval ? "text-amber-300" : run.status === "failed" ? "text-red-300" : "text-zinc-400",
              )}
            >
              {details.join(" · ")}
            </span>
          </span>
        </button>
        <div
          id={`${listId}-item-${run.id}-actions`}
          className="flex cursor-pointer items-center gap-0.5 px-3 pb-2 pl-8"
          onClick={(event) => {
            if ((event.target as HTMLElement).closest("button")) {
              return;
            }
            onSelect(run.id);
          }}
        >
          {active && run.status === "paused" && onResume ? (
            <IconButton
              id={`${listId}-item-${run.id}-resume`}
              label="Resume task"
              className="size-6 text-sky-400 hover:text-sky-300"
              onClick={() => onResume(run.id)}
            >
              <Play id={`${listId}-item-${run.id}-resume-icon`} aria-hidden />
            </IconButton>
          ) : active && run.source === "agent" && onPause ? (
            <IconButton
              id={`${listId}-item-${run.id}-pause`}
              label="Pause / Take over"
              className="size-6 text-zinc-400 hover:text-zinc-100"
              onClick={() => onPause(run.id)}
            >
              <Pause id={`${listId}-item-${run.id}-pause-icon`} aria-hidden />
            </IconButton>
          ) : null}
          {active && onStop ? (
            <IconButton
              id={`${listId}-item-${run.id}-stop`}
              label="Stop task"
              className="size-6 text-red-400 hover:text-red-300"
              onClick={() => onStop(run.id)}
            >
              <Square id={`${listId}-item-${run.id}-stop-icon`} aria-hidden />
            </IconButton>
          ) : null}
          {!active && onDuplicate ? (
            <IconButton
              id={`${listId}-item-${run.id}-duplicate`}
              label="Re-run / Duplicate task"
              className="size-6 text-zinc-400 hover:text-zinc-100"
              onClick={() => onDuplicate(run)}
            >
              <RotateCcw id={`${listId}-item-${run.id}-duplicate-icon`} aria-hidden />
            </IconButton>
          ) : null}
          {onCompare && runs.length >= 2 ? (
            <IconButton
              id={`${listId}-item-${run.id}-compare`}
              label="Compare with another run"
              className="size-6 text-zinc-400 hover:text-zinc-100"
              onClick={() => onCompare(run.id)}
            >
              <GitCompareArrows id={`${listId}-item-${run.id}-compare-icon`} aria-hidden />
            </IconButton>
          ) : null}
          <IconButton
            id={`${listId}-item-${run.id}-tab`}
            label="Jump to its tab"
            className="size-6 text-zinc-400 hover:text-zinc-100"
            onClick={() => onShowTab(run.tabId)}
          >
            <Eye id={`${listId}-item-${run.id}-tab-icon`} aria-hidden />
          </IconButton>
          <IconButton
            id={`${listId}-item-${run.id}-delete`}
            label="Delete this task"
            className="size-6 text-zinc-400 hover:text-red-300"
            onClick={() => onDelete(run.id)}
          >
            <Trash2 id={`${listId}-item-${run.id}-delete-icon`} aria-hidden />
          </IconButton>
          <span id={`${listId}-item-${run.id}-time`} className="ml-auto shrink-0 pl-2 text-[11px] leading-4 text-zinc-500">
            {when(run.started, today)}
          </span>
        </div>
      </li>
    );
  };

  return (
    <section id={`${listId}`} aria-label="Tasks" className="flex min-h-0 flex-1 flex-col">
      <div id={`${listId}-toolbar`} className="flex shrink-0 items-center gap-2 px-3 pt-2 pb-1.5">
        <div id={`${listId}-search`} className="relative min-w-0 flex-1">
          <Search id={`${listId}-search-icon`} className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-zinc-500" aria-hidden />
          <input
            id={`${listId}-search-input`}
            className={cn(inputClassName, "h-7 py-1 pl-7 pr-7 text-xs")}
            placeholder="Search tasks"
            value={query}
            autoFocus
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                if (query) {
                  setQuery("");
                  return;
                }
                onClose();
              }
            }}
          />
          {query ? (
            <IconButton
              id={`${listId}-search-clear`}
              label="Clear search"
              className="absolute right-0.5 top-1/2 size-6 -translate-y-1/2"
              onClick={() => setQuery("")}
            >
              <X id={`${listId}-search-clear-icon`} aria-hidden />
            </IconButton>
          ) : null}
        </div>
        {toolbarEnd ?? (
          <IconButton id={`${listId}-close`} label="Back to the task" className="size-7" onClick={onClose}>
            <X id={`${listId}-close-icon`} aria-hidden />
          </IconButton>
        )}
      </div>
      <div id={`${listId}-filters`} role="tablist" aria-label="Filter tasks" className="flex shrink-0 flex-wrap items-center gap-1 border-b border-zinc-800/80 px-3 pb-2">
        {filterChips.map((chip) => {
          const selected = filter === chip.id;
          return (
            <button
              id={`${listId}-filter-${chip.id}`}
              key={chip.id}
              type="button"
              role="tab"
              aria-selected={selected}
              className={cn(
                "inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] transition-colors ring-1",
                selected
                  ? "bg-sky-950/60 font-medium text-sky-300 ring-sky-700/70"
                  : "bg-zinc-900 text-zinc-400 ring-zinc-800 hover:bg-zinc-800 hover:text-zinc-200",
              )}
              onClick={() => setFilter(chip.id)}
            >
              <span>{chip.label}</span>
              <span
                id={`${listId}-filter-${chip.id}-count`}
                className={cn("rounded px-1 text-[10px]", selected ? "bg-sky-900/70 text-sky-200" : "bg-zinc-800 text-zinc-500")}
              >
                {chip.count}
              </span>
          </button>
        );
        })}
      </div>
      <div id={`${listId}-scroll`} className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {groups.length === 0 ? (
          <p id={`${listId}-empty`} className="px-2 py-6 text-center text-xs text-zinc-500">
            {needle || filter !== "all" ? "No tasks match." : "No tasks yet."}
          </p>
        ) : (
          groups.map((group) => (
            <div id={`${listId}-group-${group.id}`} key={group.id} className="mb-2">
              <h2 id={`${listId}-group-${group.id}-title`} className="px-2 pb-1 pt-2 text-[10px] font-semibold uppercase tracking-wide text-zinc-500">
                {group.label}
              </h2>
              <ul id={`${listId}-group-${group.id}-list`} className="flex flex-col overflow-hidden rounded-md">
                {group.runs
                  .flatMap((run) => [
                    { run, child: filter === "helpers" || (run.parent !== null && !visibleRoots.some((root) => root.id === run.parent)) },
                    ...childrenFor(run).map((child) => ({ run: child, child: true })),
                  ])
                  .map((entry, index) => row(entry.run, entry.child, index))}
              </ul>
            </div>
          ))
        )}
      </div>
      {finished ? (
        <div id={`${listId}-footer`} className="shrink-0 border-t border-zinc-800 px-3 py-2">
          <Button id={`${listId}-clear`} size="xs" variant="ghost" className="w-full" onClick={onClear}>
            <Trash2 id={`${listId}-clear-icon`} className="size-3" aria-hidden />
            Clear finished tasks
          </Button>
        </div>
      ) : null}
    </section>
  );
}
