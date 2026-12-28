import { useState } from "react";
import { ChevronDown, ChevronRight, CornerLeftUp, Download, GitFork, KeyRound, LayoutGrid, Rocket, Users } from "lucide-react";
import type { AgentRun } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { DownloadRow } from "@/features/Downloads/DownloadRow";
import { useDownloads } from "@/lib/use-browser";
import { cn } from "@/lib/cn";
import { isActiveRun } from "@/lib/use-agent-run";
import { formatTokens, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type Props = {
  run: AgentRun;
  helpers: AgentRun[];
  onSelect: (id: number) => void;
  onCompareFork?: (sourceRunId: number, currentRunId: number) => void;
  onOpenSwarm?: () => void;
};

/** Compact run chrome: helpers, fork origin, and parent link. The goal itself is a chat message. */
export function AgentGoalCard({ run, helpers, onSelect, onCompareFork, onOpenSwarm }: Props) {
  const [expanded, setExpanded] = useState<Record<number, boolean>>({});
  const [collapsedRun, setCollapsedRun] = useState<number | null>(null);
  const helpersOpen = collapsedRun !== run.id;
  const HelpersChevron = helpersOpen ? ChevronDown : ChevronRight;
  const active = isActiveRun(run);
  const fullAuto = active && run.autonomy === "full";
  const passwordAutofill = active && !!run.access?.passwordAutofill;
  const forkedFrom = run.forkedFrom ?? null;
  const helperRunning = helpers.filter((helper) => isActiveRun(helper) && !helper.approval).length;
  const helperNeedsApproval = helpers.filter((helper) => !!helper.approval).length;
  const downloads = useDownloads().filter((item) =>
    item.agentRun?.id === run.id && item.agentRun.started === run.started
  );
  if (!downloads.length && !fullAuto && !passwordAutofill && helpers.length === 0 && run.parent === null && !forkedFrom) {
    return null;
  }

  return (
    <section id="agent-panel-goal" className="flex flex-col gap-2">
      {fullAuto || passwordAutofill ? (
        <div id="agent-panel-goal-banners" className="flex flex-wrap items-center gap-1.5">
          {fullAuto ? (
            <div id="agent-panel-goal-full" className="flex items-center gap-1.5 rounded-lg bg-fuchsia-950/60 px-3 py-1 text-[11px] text-fuchsia-200 ring-1 ring-fuchsia-900/60">
              <Rocket id="agent-panel-goal-full-icon" className="size-3 shrink-0" aria-hidden />
              Full auto. Only payments and uploads ask. Esc stops it.
            </div>
          ) : null}
          {passwordAutofill ? (
            <div
              id="agent-panel-goal-autofill"
              className="flex items-center gap-1.5 rounded-lg bg-amber-950/50 px-2.5 py-1 text-[11px] text-amber-200 ring-1 ring-amber-800/60"
              title="Password manager autofill is enabled for this run"
            >
              <KeyRound id="agent-panel-goal-autofill-icon" className="size-3 shrink-0" aria-hidden />
              Password autofill on
            </div>
          ) : null}
        </div>
      ) : null}
      {run.parent !== null || forkedFrom ? (
        <div id="agent-panel-goal-links" className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {run.parent !== null ? (
            <Button id="agent-panel-goal-parent" size="xs" variant="link" onClick={() => onSelect(run.parent!)}>
              <CornerLeftUp id="agent-panel-goal-parent-icon" className="size-3" aria-hidden />
              Back to the main task
            </Button>
          ) : null}
          {forkedFrom ? (
            <button
              id="agent-panel-goal-fork-badge"
              type="button"
              title={forkedFrom.atUrl ? `Forked at ${forkedFrom.atUrl} (${forkedFrom.mode})` : undefined}
              className="inline-flex items-center gap-1 rounded-full bg-sky-950/50 px-2.5 py-0.5 text-[11px] text-sky-300 ring-1 ring-sky-800/60 transition-colors hover:bg-sky-900/60 hover:text-sky-200"
              onClick={() => (onCompareFork ? onCompareFork(forkedFrom.runId, run.id) : onSelect(forkedFrom.runId))}
            >
              <GitFork id="agent-panel-goal-fork-icon" className="size-3 shrink-0" aria-hidden />
              <span>{`Forked from #${forkedFrom.runId} @ step ${forkedFrom.stepIndex} · Compare`}</span>
            </button>
          ) : null}
        </div>
      ) : null}
      {downloads.length > 0 && (
        <details key={run.id} id="agent-goal-downloads" className="group/downloads rounded-lg bg-zinc-900/70 ring-1 ring-zinc-800">
          <summary id="agent-goal-downloads-toggle" className="flex cursor-pointer list-none items-center gap-1.5 rounded-lg px-2.5 py-2 text-xs text-zinc-300 hover:text-white focus-visible:outline-sky-400">
            <ChevronRight aria-hidden className="size-3 group-open/downloads:rotate-90" />
            <Download aria-hidden className="size-3.5 text-sky-400" />
            Downloads
            <span id="agent-goal-download-count" className="rounded bg-zinc-800 px-1.5 text-[11px] tabular-nums">{downloads.length}</span>
          </summary>
          <div id="agent-goal-download-list" className="max-h-60 overflow-y-auto border-t border-zinc-800 p-1">
            {downloads.map((item) => <DownloadRow key={item.id} item={item} compact />)}
          </div>
        </details>
      )}
      {helpers.length > 0 ? (
        <div id="agent-panel-goal-helpers" className="rounded-lg bg-zinc-900/70 p-2 ring-1 ring-zinc-800">
          <div id="agent-panel-goal-helpers-title" className="flex items-center gap-1.5 text-[11px] text-zinc-400">
            <button
              id="agent-panel-goal-helpers-toggle"
              type="button"
              aria-expanded={helpersOpen}
              aria-controls="agent-panel-goal-helpers-list"
              className="flex grow items-center gap-1.5 rounded py-1 hover:text-zinc-100 focus-visible:outline-sky-400"
              onClick={() => setCollapsedRun(helpersOpen ? run.id : null)}
            >
              <HelpersChevron id="agent-panel-goal-helpers-chevron" className="size-3 shrink-0" aria-hidden />
              <Users id="agent-panel-goal-helpers-icon" className="size-3 shrink-0 text-sky-400" aria-hidden />
              <span id="agent-panel-goal-helpers-label">Helpers</span>
              <span id="agent-panel-goal-helpers-count" className="rounded bg-zinc-800 px-1 text-[10px] text-zinc-400">
                {helpers.length}
              </span>
            </button>
            {onOpenSwarm ? (
              <button
                id="agent-panel-goal-swarm-open"
                type="button"
                title="Open Swarm Command"
                className={cn(
                  "ml-auto inline-flex min-w-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] ring-1 transition-colors",
                  helperNeedsApproval > 0
                    ? "bg-amber-950/50 text-amber-200 ring-amber-800/60 hover:bg-amber-900/50"
                    : "bg-sky-950/50 text-sky-300 ring-sky-800/60 hover:bg-sky-900/60",
                )}
                onClick={onOpenSwarm}
              >
                <LayoutGrid id="agent-panel-goal-swarm-open-icon" className="size-3 shrink-0" aria-hidden />
                <span className="truncate">
                  {`Swarm Command · ${helpers.length} ${helpers.length === 1 ? "helper" : "helpers"} · ${helperRunning} running · ${helperNeedsApproval} needs approval`}
                </span>
              </button>
            ) : null}
          </div>
          <ul id="agent-panel-goal-helpers-list" className={cn("mt-1.5 flex-col gap-1.5", helpersOpen ? "flex" : "hidden")}>
            {helpers.map((helper) => {
              const helperActive = isActiveRun(helper);
              const hasResult = !helperActive && helper.result.trim().length > 0;
              const isExpanded = !!expanded[helper.id];
              const totalTokens = helper.tokensIn + helper.tokensOut;
              return (
                <li
                  id={`agent-panel-goal-helper-${helper.id}`}
                  key={helper.id}
                  className="overflow-hidden rounded-md bg-zinc-950/60 ring-1 ring-zinc-800/80"
                >
                  <div className="flex items-start gap-1 p-1">
                    <button
                      id={`agent-panel-goal-helper-${helper.id}-open`}
                      type="button"
                      className="flex min-w-0 flex-1 items-start gap-2 rounded px-1.5 py-1 text-left text-xs text-zinc-200 hover:bg-zinc-800/80"
                      onClick={() => onSelect(helper.id)}
                    >
                      <span
                        id={`agent-panel-goal-helper-${helper.id}-dot`}
                        className={cn("mt-1.5 size-1.5 shrink-0 rounded-full", STATUS_TONE[helper.status], helperActive && "animate-pulse")}
                      />
                      <span id={`agent-panel-goal-helper-${helper.id}-body`} className="min-w-0 flex-1">
                        <span id={`agent-panel-goal-helper-${helper.id}-goal`} className="line-clamp-2 text-xs text-zinc-200">
                          {helper.goal}
                        </span>
                        <span id={`agent-panel-goal-helper-${helper.id}-meta`} className="mt-1 flex flex-wrap items-center gap-1 text-[10px]">
                          <span
                            className={cn(
                              "rounded px-1 py-0 ring-1",
                              helper.approval
                                ? "bg-amber-950/50 text-amber-200 ring-amber-800/60"
                                : helper.status === "failed"
                                  ? "bg-red-950/40 text-red-300 ring-red-900/60"
                                  : helperActive
                                    ? "bg-sky-950/40 text-sky-300 ring-sky-900/60"
                                    : "bg-zinc-900 text-zinc-400 ring-zinc-800",
                            )}
                          >
                            {helper.approval ? "Needs you" : STATUS_TEXT[helper.status]}
                          </span>
                          <span className="rounded bg-zinc-900 px-1 py-0 text-zinc-400 ring-1 ring-zinc-800">
                            {helper.actions} {helper.actions === 1 ? "action" : "actions"}
                          </span>
                          {totalTokens > 0 ? (
                            <span className="rounded bg-zinc-900 px-1 py-0 text-zinc-400 ring-1 ring-zinc-800">
                              {formatTokens(totalTokens)} tok
                            </span>
                          ) : null}
                          {helper.model ? (
                            <span className="max-w-32 truncate rounded bg-zinc-900 px-1 py-0 text-zinc-500 ring-1 ring-zinc-800">
                              {helper.model}
                            </span>
                          ) : null}
                        </span>
                      </span>
                    </button>
                    {hasResult ? (
                      <IconButton
                        id={`agent-panel-goal-helper-${helper.id}-preview-toggle`}
                        label={isExpanded ? "Hide result preview" : "Preview result"}
                        aria-expanded={isExpanded}
                        className="mt-0.5 size-6 shrink-0"
                        onClick={() => setExpanded((previous) => ({ ...previous, [helper.id]: !previous[helper.id] }))}
                      >
                        {isExpanded ? (
                          <ChevronDown id={`agent-panel-goal-helper-${helper.id}-preview-icon`} aria-hidden />
                        ) : (
                          <ChevronRight id={`agent-panel-goal-helper-${helper.id}-preview-icon`} aria-hidden />
                        )}
                      </IconButton>
                    ) : null}
                  </div>
                  {hasResult && isExpanded ? (
                    <div
                      id={`agent-panel-goal-helper-${helper.id}-preview`}
                      className="max-h-40 overflow-y-auto border-t border-zinc-800/80 bg-zinc-950/90 px-2.5 py-2 text-[11px] leading-relaxed text-zinc-300 whitespace-pre-wrap break-words"
                    >
                      {helper.result}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}
    </section>
  );
}
