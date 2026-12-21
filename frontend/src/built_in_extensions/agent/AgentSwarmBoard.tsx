import { useEffect, useMemo, useState } from "react";
import {
  Check,
  ClipboardCopy,
  ExternalLink,
  Megaphone,
  MessagesSquare,
  Pause,
  Play,
  Search,
  Square,
  StopCircle,
  Users,
  X,
} from "lucide-react";
import type { AgentRun, HelperMessage } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { agentStopChildren, agentSteerHelpers, copyText, tabThumbnail } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useModelCatalog, useModelPrice, runCost, formatCost } from "@/lib/use-model-prices";
import { isActiveRun } from "@/lib/use-agent-run";
import { formatClock, formatElapsed, formatTokens, inputClassName, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type Props = {
  id?: string;
  parentRun: AgentRun;
  helpers: AgentRun[];
  onSelectRun: (id: number) => void;
  onShowTab: (tabId: number) => void;
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onStop: (id: number) => void;
  onApprove: (runId: number, approvalId: number, allow: boolean) => void;
  onNotice?: (text: string) => void;
  onClose: () => void;
};

type BusEntry = {
  key: string;
  at: number;
  fromId: number;
  toId: number | null;
  kind: string;
  text: string;
};

function latestThumb(run: AgentRun) {
  for (let index = run.steps.length - 1; index >= 0; index -= 1) {
    if (run.steps[index].thumb) {
      return run.steps[index].thumb;
    }
  }
  return null;
}

function lastStepLabel(run: AgentRun) {
  const step = run.steps[run.steps.length - 1];
  if (step) {
    return step.text || step.detail || step.kind;
  }
  return run.status === "running" ? "Starting…" : STATUS_TEXT[run.status];
}

/** The newest page picture for a helper: its last step thumbnail, else a polled tab snapshot. */
function HelperThumb({ id, run }: { id: string; run: AgentRun }) {
  const stepThumb = latestThumb(run);
  const [polled, setPolled] = useState<string | null>(null);
  const active = isActiveRun(run);

  useEffect(() => {
    if (stepThumb || !active || run.tabId < 0) {
      return;
    }
    let live = true;
    const poll = () => {
      void tabThumbnail(run.tabId)
        .then((next) => live && next && setPolled(next))
        .catch(() => undefined);
    };
    poll();
    const timer = window.setInterval(poll, 4000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [stepThumb, active, run.tabId]);

  const src = stepThumb ?? polled;
  return (
    <div id={id} className="relative aspect-video w-full overflow-hidden rounded bg-zinc-900 ring-1 ring-zinc-800">
      {src ? (
        <img id={`${id}-img`} src={src} alt="" className="size-full object-cover object-top" draggable={false} />
      ) : (
        <div id={`${id}-empty`} className="flex size-full items-center justify-center text-[10px] text-zinc-600">
          No preview yet
        </div>
      )}
    </div>
  );
}

type CardProps = {
  id: string;
  helper: AgentRun;
  onSelectRun: (id: number) => void;
  onShowTab: (tabId: number) => void;
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onStop: (id: number) => void;
  onApprove: (runId: number, approvalId: number, allow: boolean) => void;
};

function HelperCard({ id, helper, onSelectRun, onShowTab, onPause, onResume, onStop, onApprove }: CardProps) {
  const active = isActiveRun(helper);
  const approval = helper.approval;
  const tokens = helper.tokensIn + helper.tokensOut;
  return (
    <li
      id={id}
      className={cn(
        "flex min-w-0 flex-col gap-2 rounded-lg bg-zinc-900/70 p-2 ring-1",
        approval ? "ring-amber-700/70" : "ring-zinc-800",
      )}
    >
      <div id={`${id}-head`} className="flex min-w-0 items-start gap-1.5">
        <span
          id={`${id}-dot`}
          className={cn("mt-1 size-2 shrink-0 rounded-full", STATUS_TONE[helper.status], helper.status === "running" && "animate-pulse")}
          title={STATUS_TEXT[helper.status]}
        />
        <span id={`${id}-goal`} className="line-clamp-2 min-w-0 flex-1 text-xs text-zinc-200" title={helper.goal}>
          {helper.goal}
        </span>
        <span id={`${id}-num`} className="shrink-0 text-[10px] text-zinc-500">
          #{helper.id}
        </span>
      </div>
      <HelperThumb id={`${id}-thumb`} run={helper} />
      <div id={`${id}-step`} className="truncate text-[11px] text-zinc-400" title={lastStepLabel(helper)}>
        {lastStepLabel(helper)}
      </div>
      <div id={`${id}-meta`} className="flex flex-wrap items-center gap-1 text-[10px] text-zinc-400">
        <span className="rounded bg-zinc-950 px-1 ring-1 ring-zinc-800">{approval ? "Needs you" : STATUS_TEXT[helper.status]}</span>
        <span className="rounded bg-zinc-950 px-1 ring-1 ring-zinc-800">
          {helper.actions} {helper.actions === 1 ? "action" : "actions"}
        </span>
        {tokens > 0 ? <span className="rounded bg-zinc-950 px-1 ring-1 ring-zinc-800">{formatTokens(tokens)} tok</span> : null}
      </div>
      {approval ? (
        <div id={`${id}-approval`} className="flex flex-col gap-1.5 rounded-md bg-amber-950/40 p-2 ring-1 ring-amber-800/60">
          <div id={`${id}-approval-prompt`} className="line-clamp-3 text-[11px] text-amber-100" title={approval.prompt}>
            {approval.risk ? <span className="mr-1 rounded bg-amber-900/60 px-1 text-[10px] uppercase">{approval.risk}</span> : null}
            {approval.prompt}
          </div>
          {approval.kind === "confirm" ? (
            <div id={`${id}-approval-actions`} className="flex gap-1.5">
              <Button id={`${id}-approve`} size="xs" variant="primary" onClick={() => onApprove(helper.id, approval.id, true)}>
                <Check className="size-3" aria-hidden />
                Approve
              </Button>
              <Button id={`${id}-deny`} size="xs" variant="destructiveOutline" onClick={() => onApprove(helper.id, approval.id, false)}>
                <X className="size-3" aria-hidden />
                Deny
              </Button>
            </div>
          ) : (
            <Button id={`${id}-answer`} size="xs" variant="secondary" onClick={() => onSelectRun(helper.id)}>
              Answer in helper chat
            </Button>
          )}
        </div>
      ) : null}
      <div id={`${id}-actions`} className="mt-auto flex flex-wrap items-center gap-1">
        <IconButton id={`${id}-jump`} label="Jump to tab" className="size-6" disabled={helper.tabId < 0} onClick={() => onShowTab(helper.tabId)}>
          <ExternalLink aria-hidden />
        </IconButton>
        {active ? (
          helper.status === "paused" ? (
            <IconButton id={`${id}-resume`} label="Resume" className="size-6" onClick={() => onResume(helper.id)}>
              <Play aria-hidden />
            </IconButton>
          ) : (
            <IconButton id={`${id}-pause`} label="Pause" className="size-6" onClick={() => onPause(helper.id)}>
              <Pause aria-hidden />
            </IconButton>
          )
        ) : null}
        {active ? (
          <IconButton id={`${id}-stop`} label="Stop helper" className="size-6" onClick={() => onStop(helper.id)}>
            <Square aria-hidden />
          </IconButton>
        ) : null}
        <Button id={`${id}-inspect`} size="xs" variant="ghost" className="ml-auto" onClick={() => onSelectRun(helper.id)}>
          <Search className="size-3" aria-hidden />
          Inspect
        </Button>
      </div>
    </li>
  );
}

/** Swarm Command: topology, live helper cards, and the findings feed for one parent run. */
export function AgentSwarmBoard({
  id = "agent-swarm",
  parentRun,
  helpers,
  onSelectRun,
  onShowTab,
  onPause,
  onResume,
  onStop,
  onApprove,
  onNotice,
  onClose,
}: Props) {
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState<"stop" | "note" | null>(null);
  const [busOpen, setBusOpen] = useState(true);
  const { prices } = useModelCatalog();
  const parentPrice = useModelPrice(parentRun.model);

  const counts = useMemo(() => {
    let active = 0;
    let done = 0;
    let waiting = 0;
    let failed = 0;
    for (const helper of helpers) {
      if (helper.approval || helper.status === "waiting") {
        waiting += 1;
      } else if (helper.status === "running" || helper.status === "paused") {
        active += 1;
      } else if (helper.status === "done") {
        done += 1;
      } else {
        failed += 1;
      }
    }
    return { active, done, waiting, failed };
  }, [helpers]);

  const spend = useMemo(() => {
    let tokensIn = 0;
    let tokensOut = 0;
    let cost = 0;
    let unknown = false;
    for (const helper of helpers) {
      tokensIn += helper.tokensIn;
      tokensOut += helper.tokensOut;
      const price = helper.model ? (prices[helper.model] ?? parentPrice) : parentPrice;
      const value = runCost(price, helper.tokensIn, helper.tokensOut);
      if (value === null) {
        unknown ||= helper.tokensIn + helper.tokensOut > 0;
      } else {
        cost += value;
      }
    }
    return { tokens: tokensIn + tokensOut, cost, unknown };
  }, [helpers, prices, parentPrice]);

  const anyActive = helpers.some(isActiveRun);

  const bus = useMemo<BusEntry[]>(() => {
    const entries: BusEntry[] = (parentRun.messages ?? []).map((message: HelperMessage, index) => ({
      key: `m-${index}-${message.at}`,
      at: message.at,
      fromId: message.fromId,
      toId: message.toId,
      kind: message.kind,
      text: message.text,
    }));
    for (const helper of helpers) {
      if (!isActiveRun(helper) && helper.result.trim()) {
        entries.push({
          key: `r-${helper.id}`,
          at: helper.finished || helper.started,
          fromId: helper.id,
          toId: parentRun.id,
          kind: helper.status === "failed" ? "failed" : "result",
          text: helper.result.trim(),
        });
      }
    }
    return entries.sort((a, b) => a.at - b.at);
  }, [parentRun.messages, parentRun.id, helpers]);

  const who = (runId: number) => (runId === parentRun.id ? "Main" : `Helper #${runId}`);

  const stopAll = async () => {
    setBusy("stop");
    try {
      const count = await agentStopChildren(parentRun.id);
      onNotice?.(count > 0 ? `Stopped ${count} ${count === 1 ? "helper" : "helpers"}.` : "No running helpers to stop.");
    } catch (error) {
      onNotice?.(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(null);
    }
  };

  const broadcast = async () => {
    const text = note.trim();
    if (!text) {
      return;
    }
    setBusy("note");
    try {
      const count = await agentSteerHelpers(parentRun.id, text);
      setNote("");
      onNotice?.(`Sent note to ${count} ${count === 1 ? "helper" : "helpers"}.`);
    } catch (error) {
      onNotice?.(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(null);
    }
  };

  const copyFindings = async () => {
    if (bus.length === 0) {
      return;
    }
    const text = bus
      .map((entry) => `[${formatClock(entry.at)}] ${who(entry.fromId)}${entry.toId !== null ? ` → ${who(entry.toId)}` : ""} (${entry.kind})\n${entry.text}`)
      .join("\n\n");
    try {
      await copyText(text);
      onNotice?.("Copied all findings.");
    } catch (error) {
      onNotice?.(error instanceof Error ? error.message : String(error));
    }
  };

  const stat = (key: string, label: string, value: number, tone: string) => (
    <span id={`${id}-count-${key}`} className={cn("inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] ring-1", tone)}>
      <span className="font-medium">{value}</span>
      {label}
    </span>
  );

  return (
    <section id={id} className="@container flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3">
      <header id={`${id}-header`} className="flex flex-col gap-2 rounded-lg bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
        <div id={`${id}-title-row`} className="flex items-start gap-2">
          <Users id={`${id}-icon`} className="mt-0.5 size-4 shrink-0 text-sky-400" aria-hidden />
          <div id={`${id}-title`} className="min-w-0 flex-1">
            <div className="text-xs font-medium text-zinc-100">Swarm Command</div>
            <div id={`${id}-goal`} className="line-clamp-2 text-[11px] text-zinc-400" title={parentRun.goal}>
              {parentRun.goal}
            </div>
          </div>
          <IconButton id={`${id}-close`} label="Close Swarm Command" className="size-6" onClick={onClose}>
            <X aria-hidden />
          </IconButton>
        </div>
        <div id={`${id}-counts`} className="flex flex-wrap items-center gap-1.5">
          {stat("active", "active", counts.active, "bg-sky-950/40 text-sky-300 ring-sky-900/60")}
          {stat("waiting", "waiting", counts.waiting, "bg-amber-950/40 text-amber-200 ring-amber-800/60")}
          {stat("done", "done", counts.done, "bg-emerald-950/40 text-emerald-300 ring-emerald-900/60")}
          {stat("failed", "failed", counts.failed, "bg-red-950/40 text-red-300 ring-red-900/60")}
          <span id={`${id}-spend`} className="ml-auto text-[10px] text-zinc-400">
            {formatTokens(spend.tokens)} tok
            {spend.unknown ? " · cost n/a" : ` · ${formatCost(spend.cost)}`}
          </span>
        </div>
        <div id={`${id}-controls`} className="flex flex-wrap items-center gap-1.5">
          <Button
            id={`${id}-stop-all`}
            size="sm"
            variant="destructiveOutline"
            disabled={!anyActive || busy === "stop"}
            onClick={() => void stopAll()}
          >
            <StopCircle className="size-3.5" aria-hidden />
            Stop all helpers
          </Button>
          <form
            id={`${id}-broadcast`}
            className="flex min-w-48 flex-1 items-center gap-1.5"
            onSubmit={(event) => {
              event.preventDefault();
              void broadcast();
            }}
          >
            <input
              id={`${id}-broadcast-input`}
              className={cn(inputClassName, "h-7 min-w-0 flex-1 py-0 text-xs")}
              value={note}
              placeholder="Broadcast note to all helpers…"
              disabled={!anyActive}
              onChange={(event) => setNote(event.target.value)}
            />
            <Button id={`${id}-broadcast-send`} size="sm" variant="secondary" type="submit" disabled={!anyActive || !note.trim() || busy === "note"}>
              <Megaphone className="size-3.5" aria-hidden />
              Broadcast
            </Button>
          </form>
        </div>
      </header>

      {helpers.length === 0 ? (
        <div id={`${id}-empty`} className="rounded-lg border border-dashed border-zinc-800 p-6 text-center text-xs text-zinc-500">
          No helpers yet. They appear here when the agent starts helper tabs.
        </div>
      ) : (
        <ul id={`${id}-grid`} className="grid grid-cols-1 gap-2 @xl:grid-cols-2 @4xl:grid-cols-3">
          {helpers.map((helper) => (
            <HelperCard
              key={helper.id}
              id={`${id}-card-${helper.id}`}
              helper={helper}
              onSelectRun={onSelectRun}
              onShowTab={onShowTab}
              onPause={onPause}
              onResume={onResume}
              onStop={onStop}
              onApprove={onApprove}
            />
          ))}
        </ul>
      )}

      <section id={`${id}-bus`} className="rounded-lg bg-zinc-900/70 ring-1 ring-zinc-800">
        <div id={`${id}-bus-head`} className="flex items-center gap-1.5 p-2">
          <button
            id={`${id}-bus-toggle`}
            type="button"
            className="flex min-w-0 flex-1 items-center gap-1.5 text-left text-[11px] text-zinc-300"
            aria-expanded={busOpen}
            onClick={() => setBusOpen((open) => !open)}
          >
            <MessagesSquare className="size-3.5 shrink-0 text-sky-400" aria-hidden />
            <span>Findings &amp; Message Bus</span>
            <span id={`${id}-bus-count`} className="rounded bg-zinc-800 px-1 text-[10px] text-zinc-400">
              {bus.length}
            </span>
          </button>
          <Button id={`${id}-copy-findings`} size="xs" variant="ghost" disabled={bus.length === 0} onClick={() => void copyFindings()}>
            <ClipboardCopy className="size-3" aria-hidden />
            Copy all findings
          </Button>
        </div>
        {busOpen ? (
          bus.length === 0 ? (
            <div id={`${id}-bus-empty`} className="border-t border-zinc-800 p-3 text-center text-[11px] text-zinc-500">
              No messages or findings yet.
            </div>
          ) : (
            <ol id={`${id}-bus-list`} className="flex max-h-72 flex-col gap-1.5 overflow-y-auto border-t border-zinc-800 p-2">
              {bus.map((entry) => (
                <li key={entry.key} id={`${id}-bus-${entry.key}`} className="rounded-md bg-zinc-950/60 p-2 ring-1 ring-zinc-800/80">
                  <div className="mb-0.5 flex flex-wrap items-center gap-1 text-[10px] text-zinc-500">
                    <span>{formatClock(entry.at)}</span>
                    <button
                      type="button"
                      className="text-sky-400 hover:underline"
                      disabled={entry.fromId === parentRun.id}
                      onClick={() => onSelectRun(entry.fromId)}
                    >
                      {who(entry.fromId)}
                    </button>
                    {entry.toId !== null ? <span>→ {who(entry.toId)}</span> : null}
                    <span className={cn("rounded px-1", entry.kind === "failed" ? "bg-red-950/50 text-red-300" : "bg-zinc-800 text-zinc-400")}>
                      {entry.kind}
                    </span>
                    {entry.kind === "result" || entry.kind === "failed" ? (
                      <span>
                        {(() => {
                          const helper = helpers.find((item) => item.id === entry.fromId);
                          return helper && helper.finished ? `took ${formatElapsed(helper.finished - helper.started)}` : "";
                        })()}
                      </span>
                    ) : null}
                  </div>
                  <div className="max-h-40 overflow-y-auto whitespace-pre-wrap break-words text-[11px] leading-relaxed text-zinc-300">
                    {entry.text}
                  </div>
                </li>
              ))}
            </ol>
          )
        ) : null}
      </section>
    </section>
  );
}
