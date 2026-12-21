import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowLeftRight,
  Brain,
  CheckCircle2,
  ExternalLink,
  GitCompareArrows,
  Globe,
  MousePointerClick,
  ShieldAlert,
  ShieldCheck,
  User,
  Wrench,
  X,
} from "lucide-react";
import type { AgentRun, AgentStep, AgentStepKind } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { Markdown } from "@/components/Markdown";
import { agentRun } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useSettings } from "@/lib/use-browser";
import { formatCost, useModelPrice } from "@/lib/use-model-prices";
import { computeRunDiff, type DiffRow, type DiffRowKind } from "./agent-run-diff";
import { formatClock, formatElapsed, formatTokens, inputClassName, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type Props = {
  id?: string;
  runs: AgentRun[];
  initialLeftId?: number | null;
  initialRightId?: number | null;
  onSelectRun?: (id: number) => void;
  onClose: () => void;
};

type StepFilter = "all" | "diff";

const STEP_ICONS: Record<AgentStepKind, typeof Brain> = {
  think: Brain,
  action: MousePointerClick,
  tool: Wrench,
  approved: ShieldCheck,
  blocked: ShieldAlert,
  error: AlertTriangle,
  user: User,
  answer: CheckCircle2,
};

const ROW_BADGE: Record<DiffRowKind, { label: string; className: string }> = {
  same: { label: "Same", className: "bg-zinc-900 text-zinc-400 ring-zinc-800" },
  changed: { label: "Changed", className: "bg-amber-950/60 text-amber-300 ring-amber-800/60" },
  added: { label: "Only B", className: "bg-emerald-950/60 text-emerald-300 ring-emerald-800/60" },
  removed: { label: "Only A", className: "bg-red-950/60 text-red-300 ring-red-800/60" },
};

function pickInitialPair(
  runs: AgentRun[],
  initialLeftId?: number | null,
  initialRightId?: number | null,
): [number | null, number | null] {
  const byId = new Set(runs.map((item) => item.id));
  const validLeft = initialLeftId != null && byId.has(initialLeftId) ? initialLeftId : null;
  const validRight = initialRightId != null && byId.has(initialRightId) ? initialRightId : null;

  if (validLeft !== null && validRight !== null) {
    return [validLeft, validRight];
  }
  if (validRight !== null) {
    const rightRun = runs.find((item) => item.id === validRight);
    const forkSource = rightRun?.forkedFrom?.runId;
    if (forkSource != null && byId.has(forkSource) && forkSource !== validRight) {
      return [forkSource, validRight];
    }
    const other = runs.find((item) => item.id !== validRight);
    return [other?.id ?? null, validRight];
  }
  if (validLeft !== null) {
    const other = runs.find((item) => item.id !== validLeft);
    return [validLeft, other?.id ?? null];
  }

  if (runs.length === 0) {
    return [null, null];
  }
  const newest = runs[0];
  if (newest.forkedFrom?.runId != null && byId.has(newest.forkedFrom.runId)) {
    return [newest.forkedFrom.runId, newest.id];
  }
  if (runs.length >= 2) {
    return [runs[1].id, runs[0].id];
  }
  return [runs[0].id, runs[0].id];
}

function formatSignedNumber(delta: number, unit = ""): string {
  if (delta === 0) {
    return `0${unit}`;
  }
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${Math.abs(delta)}${unit}`;
}

function formatSignedDuration(deltaMs: number): string {
  if (deltaMs === 0) {
    return "0s";
  }
  const sign = deltaMs > 0 ? "+" : "-";
  return `${sign}${formatElapsed(Math.abs(deltaMs))}`;
}

function formatSignedTokens(delta: number): string {
  if (delta === 0) {
    return "0";
  }
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${formatTokens(Math.abs(delta))}`;
}

function formatSignedCost(delta: number | null): string {
  if (delta === null) {
    return "—";
  }
  if (Math.abs(delta) < 0.0005) {
    return "$0";
  }
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${formatCost(Math.abs(delta))}`;
}

function runLabel(run: AgentRun): string {
  const goal = run.goal.trim() || "(Untitled task)";
  const trimmed = goal.length > 52 ? `${goal.slice(0, 51)}…` : goal;
  return `#${run.id} · ${STATUS_TEXT[run.status]} · ${trimmed}`;
}

function StepCell({
  id,
  side,
  step,
  stepIndex,
  rowKind,
}: {
  id: string;
  side: "left" | "right";
  step: AgentStep | null;
  stepIndex: number | null;
  rowKind: DiffRowKind;
}) {
  if (!step || stepIndex === null) {
    return (
      <div
        id={id}
        className="flex min-h-10 items-center justify-center rounded border border-dashed border-zinc-800/80 bg-zinc-950/40 px-2 py-1.5 text-[11px] italic text-zinc-600"
      >
        {side === "left" ? "— Not in Run A —" : "— Not in Run B —"}
      </div>
    );
  }

  const Icon = STEP_ICONS[step.kind] ?? Wrench;
  const tone =
    rowKind === "added"
      ? "bg-emerald-950/20 ring-emerald-800/50"
      : rowKind === "removed"
        ? "bg-red-950/20 ring-red-800/50"
        : rowKind === "changed"
          ? "bg-amber-950/20 ring-amber-800/50"
          : "bg-zinc-900/50 ring-zinc-800/80";

  return (
    <div id={id} className={cn("flex min-w-0 flex-col gap-1 rounded px-2 py-1.5 ring-1", tone)}>
      <div className="flex items-center justify-between gap-1.5 text-[10px] text-zinc-400">
        <div className="flex min-w-0 items-center gap-1">
          <span className="rounded bg-zinc-900 px-1 py-0 font-mono text-[10px] text-zinc-500 ring-1 ring-zinc-800">
            #{stepIndex}
          </span>
          <Icon className="size-3 shrink-0 text-zinc-400" aria-hidden />
          <span className="font-medium uppercase tracking-wide text-zinc-300">{step.kind}</span>
          {step.toolName ? (
            <span className="truncate rounded bg-zinc-800/80 px-1 py-0 font-mono text-[10px] text-sky-300">
              {step.toolName}
            </span>
          ) : null}
        </div>
        <time className="shrink-0 text-[10px] text-zinc-600">{formatClock(step.at)}</time>
      </div>
      <div className="whitespace-pre-wrap break-words text-xs text-zinc-200">{step.text || "(empty)"}</div>
      {step.detail ? (
        <div className="line-clamp-2 whitespace-pre-wrap break-words text-[11px] text-zinc-500">{step.detail}</div>
      ) : null}
      {step.url ? (
        <div className="truncate text-[10px] text-zinc-500" title={step.url}>
          {step.url}
        </div>
      ) : null}
    </div>
  );
}

/** Side-by-side comparison of two agent runs: KPI deltas, URL trajectory, LCS step diff, and final answer. */
export function AgentRunDiffView({
  id = "agent-diff",
  runs,
  initialLeftId = null,
  initialRightId = null,
  onSelectRun,
  onClose,
}: Props) {
  const settings = useSettings();
  const [pair, setPair] = useState<[number | null, number | null]>(() =>
    pickInitialPair(runs, initialLeftId, initialRightId),
  );
  const [stepFilter, setStepFilter] = useState<StepFilter>("all");
  const [answerMode, setAnswerMode] = useState<"side" | "line">("side");
  const [hydrated, setHydrated] = useState<Record<number, AgentRun>>({});
  const [loadingIds, setLoadingIds] = useState<Record<number, boolean>>({});
  const inFlight = useRef<Set<number>>(new Set());

  useEffect(() => {
    if (initialLeftId != null || initialRightId != null) {
      setPair(pickInitialPair(runs, initialLeftId, initialRightId));
    }
  }, [initialLeftId, initialRightId, runs]);

  const [leftId, rightId] = pair;

  useEffect(() => {
    if (runs.length === 0) {
      return;
    }
    const byId = new Set(runs.map((item) => item.id));
    const missingLeft = leftId === null || !byId.has(leftId);
    const missingRight = rightId === null || !byId.has(rightId);
    if (missingLeft || missingRight) {
      setPair(pickInitialPair(runs, initialLeftId, initialRightId));
    }
  }, [runs, leftId, rightId, initialLeftId, initialRightId]);

  const resolveRun = (runId: number | null): AgentRun | null => {
    if (runId === null) {
      return null;
    }
    const fromList = runs.find((item) => item.id === runId) ?? null;
    const cached = hydrated[runId] ?? null;
    if (!fromList) {
      return cached;
    }
    if (fromList.steps.length < fromList.stepCount && cached && cached.steps.length >= fromList.steps.length) {
      return { ...fromList, steps: cached.steps };
    }
    return fromList;
  };

  const leftRun = resolveRun(leftId);
  const rightRun = resolveRun(rightId);

  useEffect(() => {
    let active = true;
    const targets = [leftRun, rightRun].filter(
      (item): item is AgentRun =>
        item !== null && item.steps.length < item.stepCount && !inFlight.current.has(item.id),
    );
    if (targets.length === 0) {
      return;
    }
    for (const target of targets) {
      inFlight.current.add(target.id);
      setLoadingIds((prev) => ({ ...prev, [target.id]: true }));
      void agentRun(target.id)
        .then((full) => {
          if (active && full) {
            setHydrated((prev) => ({ ...prev, [full.id]: full }));
          }
        })
        .catch(() => undefined)
        .finally(() => {
          inFlight.current.delete(target.id);
          if (active) {
            setLoadingIds((prev) => {
              const next = { ...prev };
              delete next[target.id];
              return next;
            });
          }
        });
    }
    return () => {
      active = false;
    };
  }, [leftRun?.id, leftRun?.steps.length, leftRun?.stepCount, rightRun?.id, rightRun?.steps.length, rightRun?.stepCount]);

  const defaultModel =
    settings?.automation.agentModel ||
    (settings ? settings.aiProviders[settings.aiProvider]?.model : "") ||
    "";
  const leftModel = leftRun ? leftRun.model || defaultModel : "";
  const rightModel = rightRun ? rightRun.model || defaultModel : "";
  const priceLeft = useModelPrice(
    leftRun && leftRun.source === "agent" && leftRun.tokensIn + leftRun.tokensOut > 0 ? leftModel : "",
  );
  const priceRight = useModelPrice(
    rightRun && rightRun.source === "agent" && rightRun.tokensIn + rightRun.tokensOut > 0 ? rightModel : "",
  );

  const summary = useMemo(() => {
    if (!leftRun || !rightRun) {
      return null;
    }
    return computeRunDiff(leftRun, rightRun, priceLeft, priceRight);
  }, [leftRun, rightRun, priceLeft, priceRight]);

  const visibleRows: DiffRow[] = useMemo(() => {
    if (!summary) {
      return [];
    }
    return stepFilter === "diff" ? summary.rows.filter((row) => row.kind !== "same") : summary.rows;
  }, [summary, stepFilter]);

  const loadingAny =
    (leftRun !== null && !!loadingIds[leftRun.id]) || (rightRun !== null && !!loadingIds[rightRun.id]);

  const diffCount = summary
    ? summary.stepStats.changed + summary.stepStats.added + summary.stepStats.removed
    : 0;

  return (
    <section id={id} aria-label="Compare runs" className="flex min-h-0 flex-1 flex-col bg-zinc-950 text-zinc-100">
      <header
        id={`${id}-header`}
        className="flex shrink-0 items-center justify-between gap-2 border-b border-zinc-800 px-3 py-2"
      >
        <div className="flex min-w-0 items-center gap-2">
          <GitCompareArrows className="size-4 shrink-0 text-sky-400" aria-hidden />
          <h2 id={`${id}-title`} className="truncate text-sm font-semibold text-zinc-100">
            Compare Runs
          </h2>
          {loadingAny ? (
            <span id={`${id}-loading`} className="rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-800">
              Loading steps…
            </span>
          ) : null}
        </div>
        <IconButton id={`${id}-close`} label="Close comparison" className="size-7" onClick={onClose}>
          <X id={`${id}-close-icon`} aria-hidden />
        </IconButton>
      </header>

      <div id={`${id}-scroll`} className="min-h-0 flex-1 overflow-y-auto p-3">
        {runs.length === 0 ? (
          <div id={`${id}-empty`} className="rounded-lg bg-zinc-900/50 p-4 text-center text-xs text-zinc-400 ring-1 ring-zinc-800">
            No runs available to compare yet.
          </div>
        ) : (
          <div className="mx-auto flex max-w-[1160px] flex-col gap-3">
            {/* Run A / Run B Pickers + Swap */}
            <div
              id={`${id}-pickers`}
              className="grid grid-cols-1 items-end gap-2 rounded-lg bg-zinc-900/60 p-2.5 ring-1 ring-zinc-800 md:grid-cols-[1fr_auto_1fr]"
            >
              <div className="flex min-w-0 flex-col gap-1">
                <div className="flex items-center justify-between gap-2">
                  <label htmlFor={`${id}-select-left`} className="text-[11px] font-medium text-zinc-400">
                    Run A (baseline)
                  </label>
                  {onSelectRun && leftRun ? (
                    <button
                      id={`${id}-open-left`}
                      type="button"
                      className="inline-flex items-center gap-1 text-[10px] text-sky-400 hover:text-sky-300"
                      onClick={() => onSelectRun(leftRun.id)}
                    >
                      Open #{leftRun.id}
                      <ExternalLink className="size-2.5" aria-hidden />
                    </button>
                  ) : null}
                </div>
                <select
                  id={`${id}-select-left`}
                  className={cn(inputClassName, "h-8 py-1 text-xs")}
                  value={leftId ?? ""}
                  onChange={(event) => {
                    const next = Number(event.target.value);
                    if (Number.isFinite(next)) {
                      setPair(([, r]) => [next, r]);
                    }
                  }}
                >
                  {runs.map((item) => (
                    <option key={item.id} value={item.id}>
                      {runLabel(item)}
                    </option>
                  ))}
                </select>
              </div>

              <div className="flex justify-center">
                <Button
                  id={`${id}-swap`}
                  size="sm"
                  variant="outline"
                  title="Swap Run A and Run B"
                  aria-label="Swap Run A and Run B"
                  onClick={() => setPair(([l, r]) => [r, l])}
                >
                  <ArrowLeftRight className="size-3.5" aria-hidden />
                  <span className="md:sr-only">Swap</span>
                </Button>
              </div>

              <div className="flex min-w-0 flex-col gap-1">
                <div className="flex items-center justify-between gap-2">
                  <label htmlFor={`${id}-select-right`} className="text-[11px] font-medium text-zinc-400">
                    Run B (candidate)
                  </label>
                  {onSelectRun && rightRun ? (
                    <button
                      id={`${id}-open-right`}
                      type="button"
                      className="inline-flex items-center gap-1 text-[10px] text-sky-400 hover:text-sky-300"
                      onClick={() => onSelectRun(rightRun.id)}
                    >
                      Open #{rightRun.id}
                      <ExternalLink className="size-2.5" aria-hidden />
                    </button>
                  ) : null}
                </div>
                <select
                  id={`${id}-select-right`}
                  className={cn(inputClassName, "h-8 py-1 text-xs")}
                  value={rightId ?? ""}
                  onChange={(event) => {
                    const next = Number(event.target.value);
                    if (Number.isFinite(next)) {
                      setPair(([l]) => [l, next]);
                    }
                  }}
                >
                  {runs.map((item) => (
                    <option key={item.id} value={item.id}>
                      {runLabel(item)}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {summary && leftRun && rightRun ? (
              <>
                {/* KPI Delta Strip */}
                <div id={`${id}-kpi-strip`} className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Status</div>
                    <div className="mt-1 flex flex-wrap items-center gap-1 text-xs">
                      <span className="inline-flex items-center gap-1 text-zinc-300">
                        <span className={cn("size-1.5 rounded-full", STATUS_TONE[summary.left.status])} />
                        {STATUS_TEXT[summary.left.status]}
                      </span>
                      <span className="text-zinc-600">→</span>
                      <span className="inline-flex items-center gap-1 font-medium text-zinc-100">
                        <span className={cn("size-1.5 rounded-full", STATUS_TONE[summary.right.status])} />
                        {STATUS_TEXT[summary.right.status]}
                      </span>
                    </div>
                  </div>

                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Duration</div>
                    <div className="mt-1 flex items-baseline justify-between gap-1 text-xs">
                      <span className="tabular-nums text-zinc-200">
                        {formatElapsed(summary.left.durationMs)} → {formatElapsed(summary.right.durationMs)}
                      </span>
                      <span
                        className={cn(
                          "tabular-nums text-[11px]",
                          summary.deltas.durationMs < 0
                            ? "text-emerald-400"
                            : summary.deltas.durationMs > 0
                              ? "text-amber-300"
                              : "text-zinc-500",
                        )}
                      >
                        {formatSignedDuration(summary.deltas.durationMs)}
                      </span>
                    </div>
                  </div>

                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Actions</div>
                    <div className="mt-1 flex items-baseline justify-between gap-1 text-xs">
                      <span className="tabular-nums text-zinc-200">
                        {summary.left.actions} → {summary.right.actions}
                      </span>
                      <span
                        className={cn(
                          "tabular-nums text-[11px]",
                          summary.deltas.actions < 0
                            ? "text-emerald-400"
                            : summary.deltas.actions > 0
                              ? "text-amber-300"
                              : "text-zinc-500",
                        )}
                      >
                        {formatSignedNumber(summary.deltas.actions)}
                      </span>
                    </div>
                  </div>

                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Tokens In / Out</div>
                    <div className="mt-1 flex flex-col gap-0.5 text-[11px]">
                      <div className="flex items-baseline justify-between gap-1">
                        <span className="tabular-nums text-zinc-300">
                          In: {formatTokens(summary.left.tokensIn)} → {formatTokens(summary.right.tokensIn)}
                        </span>
                        <span className="tabular-nums text-zinc-400">
                          {formatSignedTokens(summary.deltas.tokensIn)}
                        </span>
                      </div>
                      <div className="flex items-baseline justify-between gap-1">
                        <span className="tabular-nums text-zinc-300">
                          Out: {formatTokens(summary.left.tokensOut)} → {formatTokens(summary.right.tokensOut)}
                        </span>
                        <span className="tabular-nums text-zinc-400">
                          {formatSignedTokens(summary.deltas.tokensOut)}
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Est. Cost</div>
                    <div className="mt-1 flex items-baseline justify-between gap-1 text-xs">
                      <span className="tabular-nums text-zinc-200">
                        {summary.left.costUsd !== null ? formatCost(summary.left.costUsd) : "—"} →{" "}
                        {summary.right.costUsd !== null ? formatCost(summary.right.costUsd) : "—"}
                      </span>
                      <span
                        className={cn(
                          "tabular-nums text-[11px]",
                          summary.deltas.costUsd === null || summary.deltas.costUsd === 0
                            ? "text-zinc-500"
                            : summary.deltas.costUsd < 0
                              ? "text-emerald-400"
                              : "text-amber-300",
                        )}
                      >
                        {formatSignedCost(summary.deltas.costUsd)}
                      </span>
                    </div>
                  </div>

                  <div className="rounded-lg bg-zinc-900/60 p-2 ring-1 ring-zinc-800">
                    <div className="text-[10px] uppercase tracking-wide text-zinc-500">Assertions</div>
                    <div className="mt-1 flex items-baseline justify-between gap-1 text-xs">
                      <span className="tabular-nums text-zinc-200">
                        {summary.left.assertionsTotal > 0
                          ? `${summary.left.assertionsPassed}/${summary.left.assertionsTotal}`
                          : "—"}
                        {" → "}
                        {summary.right.assertionsTotal > 0
                          ? `${summary.right.assertionsPassed}/${summary.right.assertionsTotal}`
                          : "—"}
                      </span>
                      <span
                        className={cn(
                          "tabular-nums text-[11px]",
                          summary.deltas.assertionsPassed > 0
                            ? "text-emerald-400"
                            : summary.deltas.assertionsPassed < 0
                              ? "text-red-400"
                              : "text-zinc-500",
                        )}
                      >
                        {summary.left.assertionsTotal > 0 || summary.right.assertionsTotal > 0
                          ? formatSignedNumber(summary.deltas.assertionsPassed)
                          : "—"}
                      </span>
                    </div>
                  </div>
                </div>

                {/* URL Trajectory Comparison */}
                <div id={`${id}-urls`} className="rounded-lg bg-zinc-900/50 p-2.5 ring-1 ring-zinc-800">
                  <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 text-xs font-medium text-zinc-200">
                      <Globe className="size-3.5 text-sky-400" aria-hidden />
                      <span>URL Trajectory</span>
                    </div>
                    {summary.urls.firstDivergenceIndex === null ? (
                      <span className="rounded-full bg-emerald-950/60 px-2 py-0.5 text-[10px] text-emerald-300 ring-1 ring-emerald-800/60">
                        Identical trajectory ({summary.urls.leftUrls.length})
                      </span>
                    ) : (
                      <span className="rounded-full bg-amber-950/60 px-2 py-0.5 text-[10px] text-amber-300 ring-1 ring-amber-800/60">
                        First divergence at index #{summary.urls.firstDivergenceIndex} ({summary.urls.sharedPrefixLength} shared)
                      </span>
                    )}
                  </div>
                  <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
                    <div className="min-w-0 rounded bg-zinc-950/60 p-2 ring-1 ring-zinc-800/80">
                      <div className="mb-1 text-[10px] font-medium uppercase tracking-wide text-zinc-500">
                        Run A ({summary.urls.leftUrls.length} URLs)
                      </div>
                      {summary.urls.leftUrls.length === 0 ? (
                        <p className="text-[11px] text-zinc-500">No URLs recorded.</p>
                      ) : (
                        <ol className="flex flex-col gap-1">
                          {summary.urls.leftUrls.map((url, idx) => {
                            const diverged =
                              summary.urls.firstDivergenceIndex !== null && idx >= summary.urls.firstDivergenceIndex;
                            return (
                              <li
                                key={`${idx}-${url}`}
                                className={cn(
                                  "flex items-center gap-1.5 rounded px-1.5 py-0.5 text-[11px]",
                                  diverged ? "bg-amber-950/30 text-amber-200 ring-1 ring-amber-800/50" : "text-zinc-300",
                                )}
                              >
                                <span className="shrink-0 font-mono text-[10px] text-zinc-500">{idx}</span>
                                <span className="min-w-0 flex-1 truncate" title={url}>
                                  {url}
                                </span>
                              </li>
                            );
                          })}
                        </ol>
                      )}
                    </div>
                    <div className="min-w-0 rounded bg-zinc-950/60 p-2 ring-1 ring-zinc-800/80">
                      <div className="mb-1 text-[10px] font-medium uppercase tracking-wide text-zinc-500">
                        Run B ({summary.urls.rightUrls.length} URLs)
                      </div>
                      {summary.urls.rightUrls.length === 0 ? (
                        <p className="text-[11px] text-zinc-500">No URLs recorded.</p>
                      ) : (
                        <ol className="flex flex-col gap-1">
                          {summary.urls.rightUrls.map((url, idx) => {
                            const diverged =
                              summary.urls.firstDivergenceIndex !== null && idx >= summary.urls.firstDivergenceIndex;
                            return (
                              <li
                                key={`${idx}-${url}`}
                                className={cn(
                                  "flex items-center gap-1.5 rounded px-1.5 py-0.5 text-[11px]",
                                  diverged ? "bg-amber-950/30 text-amber-200 ring-1 ring-amber-800/50" : "text-zinc-300",
                                )}
                              >
                                <span className="shrink-0 font-mono text-[10px] text-zinc-500">{idx}</span>
                                <span className="min-w-0 flex-1 truncate" title={url}>
                                  {url}
                                </span>
                              </li>
                            );
                          })}
                        </ol>
                      )}
                    </div>
                  </div>
                </div>

                {/* Aligned Step Diff Table */}
                <div id={`${id}-steps`} className="rounded-lg bg-zinc-900/50 p-2.5 ring-1 ring-zinc-800">
                  <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-xs font-medium text-zinc-200">Step Alignment</span>
                      <span className="rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-800">
                        {summary.stepStats.same} same
                      </span>
                      <span className="rounded bg-amber-950/50 px-1.5 py-0.5 text-[10px] text-amber-300 ring-1 ring-amber-800/60">
                        {summary.stepStats.changed} changed
                      </span>
                      <span className="rounded bg-emerald-950/50 px-1.5 py-0.5 text-[10px] text-emerald-300 ring-1 ring-emerald-800/60">
                        +{summary.stepStats.added} B
                      </span>
                      <span className="rounded bg-red-950/50 px-1.5 py-0.5 text-[10px] text-red-300 ring-1 ring-red-800/60">
                        -{summary.stepStats.removed} A
                      </span>
                    </div>
                    <div id={`${id}-steps-filter`} role="tablist" aria-label="Filter diff steps" className="flex items-center gap-1">
                      <button
                        id={`${id}-steps-filter-all`}
                        type="button"
                        role="tab"
                        aria-selected={stepFilter === "all"}
                        className={cn(
                          "rounded-full px-2 py-0.5 text-[11px] ring-1 transition-colors",
                          stepFilter === "all"
                            ? "bg-zinc-800 text-sky-300 ring-zinc-600"
                            : "text-zinc-400 ring-zinc-800 hover:text-zinc-100",
                        )}
                        onClick={() => setStepFilter("all")}
                      >
                        All ({summary.rows.length})
                      </button>
                      <button
                        id={`${id}-steps-filter-diff`}
                        type="button"
                        role="tab"
                        aria-selected={stepFilter === "diff"}
                        className={cn(
                          "rounded-full px-2 py-0.5 text-[11px] ring-1 transition-colors",
                          stepFilter === "diff"
                            ? "bg-zinc-800 text-sky-300 ring-zinc-600"
                            : "text-zinc-400 ring-zinc-800 hover:text-zinc-100",
                        )}
                        onClick={() => setStepFilter("diff")}
                      >
                        Differences only ({diffCount})
                      </button>
                    </div>
                  </div>

                  {visibleRows.length === 0 ? (
                    <p id={`${id}-steps-empty`} className="rounded bg-zinc-950/50 px-3 py-4 text-center text-xs text-zinc-500">
                      {summary.rows.length === 0
                        ? "Neither run has recorded steps yet."
                        : "No step differences between Run A and Run B."}
                    </p>
                  ) : (
                    <div id={`${id}-steps-table`} className="flex flex-col gap-2">
                      <div className="hidden grid-cols-[1fr_1fr] gap-2 px-1 text-[10px] font-semibold uppercase tracking-wide text-zinc-500 md:grid">
                        <span>Run A (#{leftRun.id})</span>
                        <span>Run B (#{rightRun.id})</span>
                      </div>
                      {visibleRows.map((row, idx) => {
                        const badge = ROW_BADGE[row.kind];
                        return (
                          <div
                            id={`${id}-step-row-${idx}`}
                            key={`${row.kind}-${row.leftIndex ?? "x"}-${row.rightIndex ?? "x"}-${idx}`}
                            className="flex flex-col gap-1.5 rounded-md bg-zinc-950/50 p-1.5 ring-1 ring-zinc-800/70"
                          >
                            <div className="flex items-center justify-between gap-2 px-0.5">
                              <span className={cn("rounded px-1.5 py-0 text-[10px] font-medium ring-1", badge.className)}>
                                {badge.label}
                              </span>
                              <span className="text-[10px] text-zinc-600">
                                {row.leftIndex !== null ? `A#${row.leftIndex}` : "A—"} ·{" "}
                                {row.rightIndex !== null ? `B#${row.rightIndex}` : "B—"}
                              </span>
                            </div>
                            <div className="grid grid-cols-1 gap-1.5 md:grid-cols-2">
                              <StepCell
                                id={`${id}-step-row-${idx}-left`}
                                side="left"
                                step={row.left}
                                stepIndex={row.leftIndex}
                                rowKind={row.kind}
                              />
                              <StepCell
                                id={`${id}-step-row-${idx}-right`}
                                side="right"
                                step={row.right}
                                stepIndex={row.rightIndex}
                                rowKind={row.kind}
                              />
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>

                {/* Final Answer Side-by-Side Comparison */}
                <div id={`${id}-answer`} className="rounded-lg bg-zinc-900/50 p-2.5 ring-1 ring-zinc-800">
                  <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-medium text-zinc-200">Final Answer</span>
                      {summary.answer.identical ? (
                        <span className="rounded-full bg-emerald-950/60 px-2 py-0.5 text-[10px] text-emerald-300 ring-1 ring-emerald-800/60">
                          Identical
                        </span>
                      ) : (
                        <span className="rounded-full bg-amber-950/60 px-2 py-0.5 text-[10px] text-amber-300 ring-1 ring-amber-800/60">
                          +{summary.answer.addedLines} / -{summary.answer.removedLines} lines
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-1">
                      <button
                        id={`${id}-answer-mode-side`}
                        type="button"
                        className={cn(
                          "rounded-full px-2 py-0.5 text-[10px] ring-1 transition-colors",
                          answerMode === "side"
                            ? "bg-zinc-800 text-sky-300 ring-zinc-600"
                            : "text-zinc-400 ring-zinc-800 hover:text-zinc-100",
                        )}
                        onClick={() => setAnswerMode("side")}
                      >
                        Side-by-side
                      </button>
                      <button
                        id={`${id}-answer-mode-line`}
                        type="button"
                        className={cn(
                          "rounded-full px-2 py-0.5 text-[10px] ring-1 transition-colors",
                          answerMode === "line"
                            ? "bg-zinc-800 text-sky-300 ring-zinc-600"
                            : "text-zinc-400 ring-zinc-800 hover:text-zinc-100",
                        )}
                        onClick={() => setAnswerMode("line")}
                      >
                        Line diff
                      </button>
                    </div>
                  </div>

                  {answerMode === "side" ? (
                    <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
                      <div id={`${id}-answer-left`} className="min-w-0 rounded bg-zinc-950/70 p-2.5 ring-1 ring-zinc-800/80">
                        <div className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-zinc-500">
                          Run A (#{leftRun.id})
                        </div>
                        {summary.answer.leftText ? (
                          <Markdown id={`${id}-answer-left-md`} text={summary.answer.leftText} className="text-xs text-zinc-200" />
                        ) : (
                          <p className="text-xs italic text-zinc-500">No final answer.</p>
                        )}
                      </div>
                      <div id={`${id}-answer-right`} className="min-w-0 rounded bg-zinc-950/70 p-2.5 ring-1 ring-zinc-800/80">
                        <div className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-zinc-500">
                          Run B (#{rightRun.id})
                        </div>
                        {summary.answer.rightText ? (
                          <Markdown id={`${id}-answer-right-md`} text={summary.answer.rightText} className="text-xs text-zinc-200" />
                        ) : (
                          <p className="text-xs italic text-zinc-500">No final answer.</p>
                        )}
                      </div>
                    </div>
                  ) : (
                    <div id={`${id}-answer-lines`} className="overflow-x-auto rounded bg-zinc-950/80 p-2 font-mono text-[11px] ring-1 ring-zinc-800/80">
                      {summary.answer.lines.length === 0 ? (
                        <p className="text-zinc-500">Both final answers are empty.</p>
                      ) : (
                        summary.answer.lines.map((line, index) => (
                          <div
                            key={`${line.kind}-${index}`}
                            className={cn(
                              "flex gap-2 whitespace-pre-wrap break-words px-1.5 py-0.5",
                              line.kind === "added" && "bg-emerald-950/40 text-emerald-200",
                              line.kind === "removed" && "bg-red-950/40 text-red-200",
                              line.kind === "same" && "text-zinc-400",
                            )}
                          >
                            <span className="w-3 shrink-0 select-none text-center">
                              {line.kind === "added" ? "+" : line.kind === "removed" ? "-" : " "}
                            </span>
                            <span className="min-w-0 flex-1">{line.text || " "}</span>
                          </div>
                        ))
                      )}
                    </div>
                  )}
                </div>
              </>
            ) : null}
          </div>
        )}
      </div>
    </section>
  );
}
