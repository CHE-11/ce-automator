import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { ArrowUpRight, LockKeyhole, MonitorPlay, Search } from "lucide-react";
import type { AgentRun, TabInfo } from "@type/browser";
import { FavIcon } from "@/components/FavIcon";
import { currentWebviewLabel, currentWindowLabel } from "@/lib/browser-client";
import { agentSiteTabs, agentWindowName, inspectorTabGroups } from "@/lib/agent-tabs";
import { cn } from "@/lib/cn";
import { useAgentRuns, useTabs } from "@/lib/use-browser";
import { AgentTabViewer } from "./AgentTabViewer";
import { STATUS_TONE } from "./agent-styles";

type Props = {
  id: string;
  run: AgentRun | null;
  onShowTab: (tabId: number) => void;
};

export function AgentTabs({ id, run, onShowTab }: Props) {
  const [query, setQuery] = useState("");
  const [watching, setWatching] = useState<number | null>(null);
  const { allTabs, windows, loaded, activeId, split, sidePanels } = useTabs();
  const targets = new Set(agentSiteTabs(allTabs, currentWindowLabel()).map((tab) => tab.id));
  const watched = allTabs.find((tab) => tab.id === watching && targets.has(tab.id));
  const label = currentWebviewLabel();
  const visible = label.startsWith("tab-")
    ? [activeId, split?.left, split?.right].some((tabId) => label === `tab-${tabId}`)
    : sidePanels.some((panel) => panel.id === "agent" && !panel.collapsed);

  useEffect(() => {
    if (!watched) setWatching(null);
  }, [watched]);

  const { runs } = useAgentRuns();
  const { working, taskTabs, windows: groups } = inspectorTabGroups(allTabs, run, runs, query);
  const active = new Set(windows.map((window) => window.activeId));

  const group = (key: string, label: string, tabs: TabInfo[], task = false) => (
    <section id={`${id}-group-${key}`} key={key} className="flex flex-col gap-1">
      <h3 id={`${id}-heading-${key}`} className="flex items-center gap-2 px-1 text-xs font-medium text-zinc-300">
        {label}
        <span id={`${id}-count-${key}`} className="text-[11px] tabular-nums text-zinc-500">{tabs.length}</span>
      </h3>
      {tabs.map((tab) => {
        const row = `${id}-tab-${tab.id}`;
        const worker = working.get(tab.id);
        const title = tab.ephemeral ? "InPrivate tab" : tab.title || tab.url || "New tab";
        const watchable = targets.has(tab.id);
        const showLabel = `Show ${title} in ${agentWindowName(tab)}`;
        const detail = tab.ephemeral ? "" : tab.site || tab.url;
        const status = worker
          ? worker.status === "paused" ? "Paused" : worker.status === "waiting" ? "Waiting" : "Working"
          : task ? "Opened" : tab.automated ? "Automated" : active.has(tab.id) ? "Active" : "";
        return (
          <div
            id={`${row}-row`}
            key={tab.id}
            className={cn(
              "group flex w-full items-center rounded-md hover:bg-zinc-800",
              task && "bg-zinc-900 ring-1 ring-inset ring-zinc-800",
              worker && "bg-sky-950/40 ring-sky-800/60",
            )}
          >
            <button
              id={row}
              type="button"
              title={watchable ? `Watch ${title} live` : showLabel}
              aria-label={watchable ? `Watch ${title} live` : showLabel}
              aria-haspopup={watchable ? "dialog" : undefined}
              onClick={() => watchable ? setWatching(tab.id) : onShowTab(tab.id)}
              className="flex min-w-0 flex-1 items-center gap-2 rounded-md py-2 pl-2 text-left focus-visible:outline-sky-400"
            >
              {tab.ephemeral ? (
                <LockKeyhole id={`${row}-private`} className="size-4 shrink-0 text-violet-300" aria-hidden />
              ) : (
                <FavIcon id={`${row}-icon`} url={tab.url} src={tab.favicon ?? ""} />
              )}
              <span id={`${row}-text`} className="min-w-0 flex-1">
                <span id={`${row}-title`} className="block truncate text-xs text-zinc-100">{title}</span>
                <span id={`${row}-detail`} className="block truncate text-[11px] text-zinc-400">
                  {[task && agentWindowName(tab), detail].filter(Boolean).join(" · ")}
                </span>
              </span>
              {status && (
                <span id={`${row}-status`} className="flex shrink-0 items-center gap-1 text-[10px] font-medium text-zinc-300">
                  {worker && <span id={`${row}-dot`} className={cn("size-1.5 rounded-full", STATUS_TONE[worker.status])} />}
                  {worker && worker.id !== run?.id ? `Helper · ${status}` : status}
                </span>
              )}
              {watchable ? (
                <MonitorPlay id={`${row}-watch`} className="size-3.5 shrink-0 text-sky-400" aria-hidden />
              ) : (
                <ArrowUpRight id={`${row}-show`} className="mr-2 size-3.5 shrink-0 text-zinc-500 group-hover:text-sky-300" aria-hidden />
              )}
            </button>
            {watchable && (
              <button
                id={`${row}-show`}
                type="button"
                aria-label={showLabel}
                title={showLabel}
                onClick={() => onShowTab(tab.id)}
                className="mx-1 rounded p-1.5 text-zinc-400 hover:bg-zinc-700 hover:text-sky-300 focus-visible:outline-sky-400"
              >
                <ArrowUpRight id={`${row}-show-icon`} className="size-3.5" aria-hidden />
              </button>
            )}
          </div>
        );
      })}
    </section>
  );

  return (
    <div id={`${id}-panel-tabs`} role="tabpanel" aria-labelledby={`${id}-tab-tabs`} className="flex flex-col gap-4">
      <label id={`${id}-search-label`} className="flex items-center gap-2 rounded-md border border-zinc-700 bg-zinc-900 px-2 py-1.5 focus-within:border-sky-500">
        <Search id={`${id}-search-icon`} className="size-3.5 text-zinc-400" aria-hidden />
        <input
          id={`${id}-search-tabs`}
          type="search"
          aria-label="Search open tabs"
          placeholder="Search tabs or windows"
          value={query}
          onChange={(event) => setQuery(event.currentTarget.value)}
          className="min-w-0 flex-1 bg-transparent text-xs outline-none placeholder:text-zinc-500"
        />
      </label>
      {watched && createPortal(
        <AgentTabViewer
          id={`${id}-viewer`}
          key={watched.id}
          tab={watched}
          visible={visible}
          onClose={() => setWatching(null)}
          onShowTab={onShowTab}
        />,
        document.body,
      )}
      {taskTabs.length > 0 && group("task", "This task", taskTabs, true)}
      {Array.from(groups, ([name, tabs]) => group(tabs[0].window || "main", name, tabs))}
      {!taskTabs.length && !groups.size && (
        <p id={`${id}-tabs-empty`} role="status" className="text-center text-xs text-zinc-400">
          {!loaded ? "Loading tabs…" : query.trim() ? "No matching tabs" : "No open tabs"}
        </p>
      )}
    </div>
  );
}
