import { useCallback, useEffect, useState } from "react";
import {
  Brain,
  Database,
  Download,
  ExternalLink,
  FlaskConical,
  FolderArchive,
  GraduationCap,
  RefreshCw,
  ShieldAlert,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import type {
  AgentDemoState,
  BundleExportResult,
  DatasetExportResult,
  DemoDistillOptions,
  PreferencePair,
  ScrubPreview,
  TabInfo,
  TrainingSummary,
} from "@type/browser";
import { Button } from "@/components/Button";
import { EmptyState } from "@/components/EmptyState";
import { IconButton } from "@/components/IconButton";
import {
  agentDeletePreference,
  agentExportDataset,
  agentExportFinetuneBundle,
  agentListPreferences,
  agentPreviewScrub,
  agentTrainingSummary,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";
import { AgentError } from "./AgentError";
import { AgentEvalPanel } from "./AgentEvalPanel";
import { AgentMemoryView } from "./AgentMemoryView";
import { AgentTeachPanel, type TeachScope } from "./AgentTeachPanel";
import { inputClassName } from "./agent-styles";

type StudioTab = "teach" | "skills" | "dataset" | "eval";
type SftFormat = "openai_chat" | "anthropic_messages" | "unsloth_sharegpt";

const BASE_MODEL_PRESETS = [
  "qwen2.5:7b",
  "qwen2.5:14b",
  "qwen2.5:3b",
  "llama3.1:8b",
  "mistral:7b",
  "gemma2:9b",
];

const REASON_TONES: Record<string, string> = {
  edited: "bg-sky-500/15 text-sky-300 ring-sky-500/30",
  thumbs_down: "bg-rose-500/15 text-rose-300 ring-rose-500/30",
  correction: "bg-amber-500/15 text-amber-300 ring-amber-500/30",
  rejected: "bg-red-500/15 text-red-300 ring-red-500/30",
};

type Props = {
  id?: string;
  memoryEnabled: boolean;
  activeUrl: string;
  draftGoal: string;
  /** Run on show in the chat, used by the Eval Harness to promote it to a case. */
  currentRunId?: number | null;
  onSelectRun?: (id: number) => void;
  onNotice?: (text: string) => void;
  onClose: () => void;
  tabs?: TabInfo[];
  activeTabId?: number | null;
  demo?: AgentDemoState | null;
  /** Bumps when a /teach command should open this tab. */
  teachRequest?: number;
  onStartTeach?: (goal: string, scope: TeachScope, tabIds: number[]) => void;
  onStopTeach?: (options: DemoDistillOptions) => Promise<void>;
  onCancelTeach?: () => Promise<void>;
};

function formatDate(timestamp: number) {
  if (!timestamp) {
    return "";
  }
  return new Date(timestamp).toLocaleDateString([], { month: "short", day: "numeric" });
}

function reasonTone(reason: string) {
  return REASON_TONES[reason.toLowerCase()] ?? "bg-zinc-800 text-zinc-300 ring-zinc-700";
}

/** Training Studio: Skills & Prompt memory manager + Dataset & DPO export studio. */
export function AgentTrainingStudio({
  id = "agent-training-studio",
  memoryEnabled,
  activeUrl,
  draftGoal,
  currentRunId = null,
  onSelectRun,
  onNotice,
  onClose,
  tabs = [],
  activeTabId = null,
  demo = null,
  teachRequest = 0,
  onStartTeach,
  onStopTeach,
  onCancelTeach,
}: Props) {
  const [tab, setTab] = useState<StudioTab>("skills");

  useEffect(() => {
    if (teachRequest > 0) {
      setTab("teach");
    }
  }, [teachRequest]);
  const [summary, setSummary] = useState<TrainingSummary | null>(null);
  const [preferences, setPreferences] = useState<PreferencePair[]>([]);
  const [selectedRunIds, setSelectedRunIds] = useState<number[]>([]);
  const [selectedPairIds, setSelectedPairIds] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [scrubPreview, setScrubPreview] = useState<ScrubPreview | null>(null);
  const [scrubbing, setScrubbing] = useState(false);
  const [sftFormat, setSftFormat] = useState<SftFormat>("openai_chat");
  const [baseModel, setBaseModel] = useState("qwen2.5:7b");
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [deletingPairId, setDeletingPairId] = useState<string | null>(null);
  const [lastDatasetResult, setLastDatasetResult] = useState<DatasetExportResult | null>(null);
  const [lastBundleResult, setLastBundleResult] = useState<BundleExportResult | null>(null);

  const loadDataset = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [nextSummary, nextPrefs] = await Promise.all([
        agentTrainingSummary(),
        agentListPreferences(),
      ]);
      setSummary(nextSummary);
      setPreferences(nextPrefs);
      setSelectedRunIds((prev) => {
        const valid = new Set(nextSummary.curatedRuns.map((r) => r.runId));
        const kept = prev.filter((runId) => valid.has(runId));
        return kept.length > 0 ? kept : nextSummary.curatedRuns.map((r) => r.runId);
      });
      setSelectedPairIds((prev) => {
        const valid = new Set(nextPrefs.map((p) => p.id));
        const kept = prev.filter((pairId) => valid.has(pairId));
        return kept.length > 0 ? kept : nextPrefs.map((p) => p.id);
      });
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (tab === "dataset" && summary === null && !loading) {
      void loadDataset();
    }
  }, [tab, summary, loading, loadDataset]);

  const toggleRun = (runId: number) => {
    setSelectedRunIds((prev) =>
      prev.includes(runId) ? prev.filter((item) => item !== runId) : [...prev, runId],
    );
  };

  const togglePair = (pairId: string) => {
    setSelectedPairIds((prev) =>
      prev.includes(pairId) ? prev.filter((item) => item !== pairId) : [...prev, pairId],
    );
  };

  const handleDeletePreference = async (pairId: string) => {
    setError(null);
    setDeletingPairId(pairId);
    try {
      const deleted = await agentDeletePreference(pairId);
      if (deleted) {
        setPreferences((prev) => prev.filter((p) => p.id !== pairId));
        setSelectedPairIds((prev) => prev.filter((idItem) => idItem !== pairId));
        setSummary((prev) =>
          prev ? { ...prev, preferenceCount: Math.max(0, prev.preferenceCount - 1) } : prev,
        );
        onNotice?.("Deleted preference pair.");
      }
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setDeletingPairId(null);
    }
  };

  const handleScrubPreview = async () => {
    if (selectedRunIds.length === 0) {
      return;
    }
    setError(null);
    setScrubbing(true);
    try {
      const result = await agentPreviewScrub(selectedRunIds);
      setScrubPreview(result);
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setScrubbing(false);
    }
  };

  const handleExportDataset = async (kind: "sft" | "dpo") => {
    setError(null);
    setBusyAction(kind);
    try {
      const result = await agentExportDataset(
        kind,
        sftFormat,
        selectedRunIds,
        kind === "dpo" ? selectedPairIds : [],
      );
      if (result) {
        setLastDatasetResult(result);
        setLastBundleResult(null);
        onNotice?.(
          `Exported ${result.records} ${kind.toUpperCase()} records (${result.redactions} redactions) to ${result.path}`,
        );
      }
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusyAction(null);
    }
  };

  const handleExportBundle = async () => {
    setError(null);
    setBusyAction("bundle");
    try {
      const model = baseModel.trim() || "qwen2.5:7b";
      const result = await agentExportFinetuneBundle(model, selectedRunIds);
      if (result) {
        setLastBundleResult(result);
        setLastDatasetResult(null);
        onNotice?.(
          `Exported fine-tune bundle (${result.trainCount} train, ${result.valCount} val, ${result.dpoCount} DPO) to ${result.dir}`,
        );
      }
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusyAction(null);
    }
  };

  const curatedRuns = summary?.curatedRuns ?? [];

  return (
    <section id={id} aria-label="Training Studio" className="flex min-h-0 flex-1 flex-col bg-zinc-950">
      {/* Studio Tab Header */}
      <div id={`${id}-header`} className="flex shrink-0 items-center justify-between gap-2 border-b border-zinc-800 px-3 py-2">
        <div id={`${id}-heading`} className="flex min-w-0 items-center gap-2">
          <GraduationCap id={`${id}-icon`} className="size-4 shrink-0 text-sky-400" aria-hidden />
          <div
            id={`${id}-tabs`}
            role="tablist"
            aria-label="Training studio sections"
            className="inline-flex flex-wrap rounded-md bg-zinc-900 p-0.5 ring-1 ring-zinc-800"
          >
            <button
              id={`${id}-tab-teach`}
              type="button"
              role="tab"
              aria-selected={tab === "teach"}
              className={cn(
                "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors",
                focusRing,
                tab === "teach" ? "bg-zinc-800 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
              )}
              onClick={() => setTab("teach")}
            >
              <GraduationCap className="size-3.5" aria-hidden />
              Teach
              {demo ? (
                <span className="size-1.5 rounded-full bg-rose-400" />
              ) : null}
            </button>
            <button
              id={`${id}-tab-skills`}
              type="button"
              role="tab"
              aria-selected={tab === "skills"}
              className={cn(
                "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors",
                focusRing,
                tab === "skills" ? "bg-zinc-800 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
              )}
              onClick={() => setTab("skills")}
            >
              <Brain className="size-3.5" aria-hidden />
              Skills &amp; Prompt
            </button>
            <button
              id={`${id}-tab-dataset`}
              type="button"
              role="tab"
              aria-selected={tab === "dataset"}
              className={cn(
                "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors",
                focusRing,
                tab === "dataset" ? "bg-zinc-800 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
              )}
              onClick={() => setTab("dataset")}
            >
              <Database className="size-3.5" aria-hidden />
              Dataset &amp; DPO Studio
            </button>
            <button
              id={`${id}-tab-eval`}
              type="button"
              role="tab"
              aria-selected={tab === "eval"}
              className={cn(
                "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors",
                focusRing,
                tab === "eval" ? "bg-zinc-800 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
              )}
              onClick={() => setTab("eval")}
            >
              <FlaskConical className="size-3.5" aria-hidden />
              Eval Harness
            </button>
          </div>
        </div>
        <IconButton id={`${id}-close`} label="Close Training Studio" className="size-7" onClick={onClose}>
          <X id={`${id}-close-icon`} aria-hidden />
        </IconButton>
      </div>

      {demo && tab !== "teach" ? (
        <button
          id={`${id}-teaching`}
          type="button"
          className="flex shrink-0 items-center justify-between gap-2 border-b border-rose-500/30 bg-rose-950/30 px-3 py-2 text-left text-xs text-rose-200"
          onClick={() => setTab("teach")}
        >
          <span>Teaching “{demo.goal}” · {demo.steps.length} {demo.steps.length === 1 ? "step" : "steps"}</span>
          <span className="font-medium text-rose-100">Open</span>
        </button>
      ) : null}

      {tab === "teach" && onStartTeach && onStopTeach && onCancelTeach ? (
        <div id={`${id}-teach-body`} className="min-h-0 flex-1 overflow-y-auto">
          <AgentTeachPanel
            id={`${id}-teach`}
            tabs={tabs}
            activeTabId={activeTabId}
            demo={demo}
            onStart={onStartTeach}
            onStop={onStopTeach}
            onCancel={onCancelTeach}
          />
        </div>
      ) : tab === "skills" ? (
        <AgentMemoryView
          enabled={memoryEnabled}
          activeUrl={activeUrl}
          draftGoal={draftGoal}
          onClose={onClose}
        />
      ) : tab === "eval" ? (
        <AgentEvalPanel currentRunId={currentRunId} onSelectRun={onSelectRun} onNotice={onNotice} />
      ) : (
        <div id={`${id}-dataset-body`} className="min-h-0 flex-1 overflow-y-auto px-3 py-3">
          <div className="mx-auto flex max-w-[968px] flex-col gap-3">
            {/* Summary Strip */}
            <div
              id={`${id}-summary`}
              className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-zinc-900/70 px-3 py-2 text-xs ring-1 ring-zinc-800"
            >
              <div id={`${id}-stats`} className="flex flex-wrap items-center gap-3 text-[11px] text-zinc-300">
                <span className="tabular-nums">
                  <strong className="font-semibold text-zinc-100">{curatedRuns.length}</strong> curated runs
                </span>
                <span className="tabular-nums">
                  <strong className="font-semibold text-zinc-100">{summary?.totalTurns ?? 0}</strong> turns
                </span>
                <span className="tabular-nums">
                  <strong className="font-semibold text-zinc-100">{preferences.length}</strong> DPO pairs
                </span>
              </div>
              <Button
                id={`${id}-refresh`}
                size="xs"
                variant="secondary"
                disabled={loading}
                onClick={() => void loadDataset()}
              >
                <RefreshCw className={cn("size-3", loading && "animate-spin")} aria-hidden />
                Refresh
              </Button>
            </div>

            {error ? <AgentError id={`${id}-error`} text={error} alert /> : null}

            {/* Curated Gold Runs */}
            <div id={`${id}-runs-card`} className="flex flex-col gap-2 rounded-lg bg-zinc-900/60 p-3 ring-1 ring-zinc-800">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <Sparkles className="size-3.5 text-amber-400" aria-hidden />
                  <h3 className="text-xs font-semibold text-zinc-100">Curated Gold Runs</h3>
                  <span className="text-[11px] tabular-nums text-zinc-500">
                    ({selectedRunIds.length}/{curatedRuns.length} selected)
                  </span>
                </div>
                {curatedRuns.length > 0 ? (
                  <div className="flex items-center gap-1.5">
                    <Button
                      id={`${id}-runs-all`}
                      size="xs"
                      variant="ghost"
                      onClick={() => setSelectedRunIds(curatedRuns.map((r) => r.runId))}
                    >
                      All
                    </Button>
                    <Button
                      id={`${id}-runs-none`}
                      size="xs"
                      variant="ghost"
                      onClick={() => setSelectedRunIds([])}
                    >
                      None
                    </Button>
                  </div>
                ) : null}
              </div>

              {loading && summary === null ? (
                <p className="text-xs text-zinc-500">Loading curated runs…</p>
              ) : curatedRuns.length === 0 ? (
                <EmptyState
                  id={`${id}-runs-empty`}
                  icon={Sparkles}
                  className="py-6"
                  title="No curated gold runs yet"
                  hint="Mark successful runs as Gold in the timeline or record a workflow with /teach."
                />
              ) : (
                <ul id={`${id}-runs-list`} className="flex max-h-56 flex-col gap-1.5 overflow-y-auto">
                  {curatedRuns.map((run) => {
                    const checked = selectedRunIds.includes(run.runId);
                    return (
                      <li
                        id={`${id}-run-${run.runId}`}
                        key={run.runId}
                        className="flex items-start gap-2 rounded-md bg-zinc-950/70 px-2.5 py-2 text-xs ring-1 ring-zinc-800"
                      >
                        <input
                          id={`${id}-run-${run.runId}-check`}
                          type="checkbox"
                          aria-label={`Select run #${run.runId}`}
                          checked={checked}
                          onChange={() => toggleRun(run.runId)}
                          className="mt-0.5 size-3.5 shrink-0 rounded border-zinc-700 bg-zinc-900 text-sky-500 focus:ring-sky-500"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            {onSelectRun ? (
                              <button
                                id={`${id}-run-${run.runId}-open`}
                                type="button"
                                className={cn(
                                  "inline-flex items-center gap-1 truncate text-left font-medium text-sky-300 hover:text-sky-200 hover:underline",
                                  focusRing,
                                )}
                                onClick={() => onSelectRun(run.runId)}
                              >
                                <span className="shrink-0 tabular-nums text-zinc-400">#{run.runId}</span>
                                <span className="truncate">{run.goal || "Untitled run"}</span>
                                <ExternalLink className="size-3 shrink-0 opacity-70" aria-hidden />
                              </button>
                            ) : (
                              <span className="truncate font-medium text-zinc-200">
                                <span className="mr-1 tabular-nums text-zinc-400">#{run.runId}</span>
                                {run.goal || "Untitled run"}
                              </span>
                            )}
                            {run.gold ? (
                              <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-300 ring-1 ring-amber-500/30">
                                Gold
                              </span>
                            ) : null}
                          </div>
                          <div className="mt-0.5 flex flex-wrap items-center gap-2 text-[10px] text-zinc-500">
                            <span className="tabular-nums">{run.turns} turns</span>
                            <span>{run.source}</span>
                            {run.created ? <span>{formatDate(run.created)}</span> : null}
                            {run.url ? <span className="truncate">{run.url}</span> : null}
                          </div>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>

            {/* DPO Preference Pairs */}
            <div id={`${id}-prefs-card`} className="flex flex-col gap-2 rounded-lg bg-zinc-900/60 p-3 ring-1 ring-zinc-800">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <Database className="size-3.5 text-sky-400" aria-hidden />
                  <h3 className="text-xs font-semibold text-zinc-100">DPO Preference Pairs</h3>
                  <span className="text-[11px] tabular-nums text-zinc-500">
                    ({selectedPairIds.length}/{preferences.length} selected)
                  </span>
                </div>
                {preferences.length > 0 ? (
                  <div className="flex items-center gap-1.5">
                    <Button
                      id={`${id}-prefs-all`}
                      size="xs"
                      variant="ghost"
                      onClick={() => setSelectedPairIds(preferences.map((p) => p.id))}
                    >
                      All
                    </Button>
                    <Button
                      id={`${id}-prefs-none`}
                      size="xs"
                      variant="ghost"
                      onClick={() => setSelectedPairIds([])}
                    >
                      None
                    </Button>
                  </div>
                ) : null}
              </div>

              {preferences.length === 0 ? (
                <p id={`${id}-prefs-empty`} className="rounded bg-zinc-950/60 px-3 py-2 text-[11px] text-zinc-500 ring-1 ring-zinc-800/80">
                  No DPO preference pairs recorded yet. Edit a step or give thumbs-down feedback with a correction to generate preference pairs.
                </p>
              ) : (
                <ul id={`${id}-prefs-list`} className="flex max-h-72 flex-col gap-2 overflow-y-auto">
                  {preferences.map((pair) => {
                    const checked = selectedPairIds.includes(pair.id);
                    return (
                      <li
                        id={`${id}-pref-${pair.id}`}
                        key={pair.id}
                        className="flex flex-col gap-1.5 rounded-md bg-zinc-950/70 p-2.5 text-xs ring-1 ring-zinc-800"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <div className="flex min-w-0 flex-1 items-start gap-2">
                            <input
                              id={`${id}-pref-${pair.id}-check`}
                              type="checkbox"
                              aria-label={`Select preference pair ${pair.id}`}
                              checked={checked}
                              onChange={() => togglePair(pair.id)}
                              className="mt-0.5 size-3.5 shrink-0 rounded border-zinc-700 bg-zinc-900 text-sky-500 focus:ring-sky-500"
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span
                                  className={cn(
                                    "rounded px-1.5 py-0.5 text-[10px] font-medium ring-1",
                                    reasonTone(pair.reason),
                                  )}
                                >
                                  {pair.reason || "preference"}
                                </span>
                                {onSelectRun ? (
                                  <button
                                    type="button"
                                    className="text-[11px] tabular-nums text-sky-400 hover:underline"
                                    onClick={() => onSelectRun(pair.runId)}
                                  >
                                    Run #{pair.runId}
                                  </button>
                                ) : (
                                  <span className="text-[11px] tabular-nums text-zinc-400">
                                    Run #{pair.runId}
                                  </span>
                                )}
                                <span className="text-[10px] tabular-nums text-zinc-500">
                                  turn {pair.turnId}
                                </span>
                              </div>
                              {pair.promptSummary ? (
                                <p className="mt-1 line-clamp-2 text-[11px] text-zinc-200">
                                  {pair.promptSummary}
                                </p>
                              ) : null}
                              {pair.note ? (
                                <p className="mt-0.5 text-[10px] text-amber-300/90">
                                  Note: {pair.note}
                                </p>
                              ) : null}
                            </div>
                          </div>
                          <IconButton
                            id={`${id}-pref-${pair.id}-delete`}
                            label="Delete preference pair"
                            className="size-6 shrink-0 text-zinc-500 hover:bg-red-950/60 hover:text-red-400"
                            disabled={deletingPairId === pair.id}
                            onClick={() => void handleDeletePreference(pair.id)}
                          >
                            <Trash2 className="size-3" aria-hidden />
                          </IconButton>
                        </div>

                        <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
                          <div className="rounded bg-emerald-950/25 p-2 ring-1 ring-emerald-800/40">
                            <span className="block text-[10px] font-semibold uppercase tracking-wide text-emerald-400">
                              Chosen
                            </span>
                            <p className="mt-0.5 max-h-24 overflow-y-auto whitespace-pre-wrap break-words text-[11px] text-zinc-200">
                              {pair.chosenText || "—"}
                            </p>
                          </div>
                          <div className="rounded bg-rose-950/25 p-2 ring-1 ring-rose-800/40">
                            <span className="block text-[10px] font-semibold uppercase tracking-wide text-rose-400">
                              Rejected
                            </span>
                            <p className="mt-0.5 max-h-24 overflow-y-auto whitespace-pre-wrap break-words text-[11px] text-zinc-300">
                              {pair.rejectedText || "—"}
                            </p>
                          </div>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>

            {/* Scrub Preview & Export */}
            <div id={`${id}-export-card`} className="flex flex-col gap-3 rounded-lg bg-zinc-900/60 p-3 ring-1 ring-zinc-800">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <ShieldAlert className="size-3.5 text-emerald-400" aria-hidden />
                  <h3 className="text-xs font-semibold text-zinc-100">Privacy Scrub &amp; Export</h3>
                </div>
                <Button
                  id={`${id}-scrub-preview-btn`}
                  size="xs"
                  variant="secondary"
                  disabled={scrubbing || selectedRunIds.length === 0}
                  onClick={() => void handleScrubPreview()}
                >
                  <ShieldAlert className="size-3" aria-hidden />
                  {scrubbing ? "Scanning…" : "Scrub Preview"}
                </Button>
              </div>

              {scrubPreview ? (
                <div id={`${id}-scrub-result`} className="flex flex-col gap-2 rounded-md bg-zinc-950/80 p-2.5 text-[11px] ring-1 ring-zinc-800">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-zinc-300">
                    <span className="tabular-nums">
                      Scanned {scrubPreview.runCount} runs ({scrubPreview.turnCount} turns)
                    </span>
                    <span className="font-semibold tabular-nums text-emerald-300">
                      {scrubPreview.redactions} {scrubPreview.redactions === 1 ? "redaction" : "redactions"}
                    </span>
                  </div>
                  {scrubPreview.categories.length > 0 ? (
                    <div className="flex flex-wrap items-center gap-1">
                      {scrubPreview.categories.map((cat) => (
                        <span
                          key={cat}
                          className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300 ring-1 ring-zinc-700"
                        >
                          {cat}
                        </span>
                      ))}
                    </div>
                  ) : null}
                  {scrubPreview.samples.length > 0 ? (
                    <ul id={`${id}-scrub-samples`} className="flex max-h-36 flex-col gap-1 overflow-y-auto">
                      {scrubPreview.samples.map((sample, idx) => (
                        <li
                          key={`${sample.runId}-${sample.category}-${idx}`}
                          className="rounded bg-zinc-900/90 px-2 py-1 ring-1 ring-zinc-800"
                        >
                          <div className="flex items-center gap-2 text-[10px] text-zinc-400">
                            <span className="tabular-nums">#{sample.runId}</span>
                            <span className="font-medium text-amber-300">{sample.category}</span>
                          </div>
                          <code className="mt-0.5 block break-all font-mono text-[10px] text-zinc-300">
                            {sample.snippet}
                          </code>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p className="text-[11px] text-zinc-500">No sensitive values matched in the selected runs.</p>
                  )}
                </div>
              ) : null}

              {/* SFT / DPO JSONL Export */}
              <div id={`${id}-jsonl-row`} className="flex flex-col gap-2 border-t border-zinc-800 pt-2.5">
                <div className="flex flex-wrap items-center gap-2">
                  <label htmlFor={`${id}-sft-format`} className="text-[11px] font-medium text-zinc-300">
                    SFT Format
                  </label>
                  <select
                    id={`${id}-sft-format`}
                    className={cn(inputClassName, "h-7 w-48 py-1 text-xs")}
                    value={sftFormat}
                    onChange={(event) => setSftFormat(event.target.value as SftFormat)}
                  >
                    <option value="openai_chat">openai_chat</option>
                    <option value="anthropic_messages">anthropic_messages</option>
                    <option value="unsloth_sharegpt">unsloth_sharegpt</option>
                  </select>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Button
                      id={`${id}-export-sft`}
                      size="xs"
                      variant="primary"
                      disabled={busyAction !== null || selectedRunIds.length === 0}
                      onClick={() => void handleExportDataset("sft")}
                    >
                      <Download className="size-3" aria-hidden />
                      {busyAction === "sft" ? "Exporting…" : "Export SFT JSONL"}
                    </Button>
                    <Button
                      id={`${id}-export-dpo`}
                      size="xs"
                      variant="secondary"
                      disabled={busyAction !== null || selectedPairIds.length === 0}
                      onClick={() => void handleExportDataset("dpo")}
                    >
                      <Download className="size-3" aria-hidden />
                      {busyAction === "dpo" ? "Exporting…" : "Export DPO JSONL"}
                    </Button>
                  </div>
                </div>

                {/* Fine-Tune Bundle Export */}
                <div id={`${id}-bundle-row`} className="flex flex-wrap items-center gap-2">
                  <label htmlFor={`${id}-base-model`} className="text-[11px] font-medium text-zinc-300">
                    Base Model
                  </label>
                  <input
                    id={`${id}-base-model`}
                    type="text"
                    list={`${id}-base-model-presets`}
                    className={cn(inputClassName, "h-7 w-48 py-1 text-xs")}
                    value={baseModel}
                    placeholder="qwen2.5:7b"
                    onChange={(event) => setBaseModel(event.target.value)}
                  />
                  <datalist id={`${id}-base-model-presets`}>
                    {BASE_MODEL_PRESETS.map((model) => (
                      <option key={model} value={model} />
                    ))}
                  </datalist>
                  <Button
                    id={`${id}-export-bundle`}
                    size="xs"
                    variant="secondary"
                    disabled={busyAction !== null || selectedRunIds.length === 0}
                    onClick={() => void handleExportBundle()}
                  >
                    <FolderArchive className="size-3" aria-hidden />
                    {busyAction === "bundle" ? "Bundling…" : "Export Fine-Tune Bundle"}
                  </Button>
                </div>
              </div>

              {lastDatasetResult ? (
                <div
                  id={`${id}-dataset-result`}
                  className="rounded-md bg-emerald-950/30 p-2 text-[11px] text-emerald-200 ring-1 ring-emerald-800/50"
                >
                  Exported <strong>{lastDatasetResult.records}</strong> records ({lastDatasetResult.format},{" "}
                  {lastDatasetResult.redactions} redactions) to{" "}
                  <code className="break-all font-mono text-[10px]">{lastDatasetResult.path}</code>
                </div>
              ) : null}

              {lastBundleResult ? (
                <div
                  id={`${id}-bundle-result`}
                  className="rounded-md bg-emerald-950/30 p-2 text-[11px] text-emerald-200 ring-1 ring-emerald-800/50"
                >
                  <div>
                    Bundle exported to <code className="break-all font-mono text-[10px]">{lastBundleResult.dir}</code>
                  </div>
                  <div className="mt-0.5 text-[10px] text-emerald-300/90">
                    train: {lastBundleResult.trainCount} · val: {lastBundleResult.valCount} · dpo:{" "}
                    {lastBundleResult.dpoCount} · redactions: {lastBundleResult.redactions}
                  </div>
                </div>
              ) : null}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
