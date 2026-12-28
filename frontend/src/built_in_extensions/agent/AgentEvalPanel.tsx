import { AI_PROVIDERS } from "@/lib/ai/ai-providers";
import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, FlaskConical, ListPlus, Play, Plus, Square, Trash2, X } from "lucide-react";
import type { AssertionSpec, EvalCase, EvalCellResult, EvalRun, EvalSuite, ModelTarget } from "@type/browser";
import { Button } from "@/components/Button";
import { EmptyState } from "@/components/EmptyState";
import { IconButton } from "@/components/IconButton";
import {
  agentEvalDeleteSuite,
  agentEvalList,
  agentEvalPromoteRun,
  agentEvalResults,
  agentEvalSaveSuite,
  agentEvalStart,
  agentEvalStop,
  listAiModelsForProvider,
  onAgentEvalChanged,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { formatCost } from "@/lib/use-model-prices";
import { AgentError } from "./AgentError";
import { formatElapsed, formatTokens, inputClassName } from "./agent-styles";

type CheckKind = "none" | "textPresent" | "urlMatch" | "textAbsent";

type Props = {
  id?: string;
  /** Run on show in the chat; offered as a case to promote into the suite. */
  currentRunId?: number | null;
  onSelectRun?: (id: number) => void;
  onNotice?: (text: string) => void;
};

type TargetStats = {
  key: string;
  target: ModelTarget;
  cells: EvalCellResult[];
  passRate: number;
  avgActions: number;
  avgLatencyMs: number;
  tokens: number;
  cost: number;
  judgeAvg: number | null;
};

function newId(prefix: string) {
  return `${prefix}-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

function targetKey(target: ModelTarget) {
  return `${target.provider}/${target.model}${target.thinking ? `:${target.thinking}` : ""}`;
}

function targetLabel(target: ModelTarget) {
  return `${target.provider} · ${target.model || "default"}${target.thinking ? ` (${target.thinking})` : ""}`;
}

function cellPassed(cell: EvalCellResult) {
  return cell.deterministicPass && !cell.error && cell.status !== "failed" && cell.status !== "stopped";
}

function cellPending(cell: EvalCellResult) {
  return cell.status === "running" || cell.status === "queued" || cell.status === "pending";
}

function average(values: number[]) {
  return values.length === 0 ? 0 : values.reduce((sum, value) => sum + value, 0) / values.length;
}

function computeStats(run: EvalRun | null): TargetStats[] {
  if (!run) {
    return [];
  }
  const targets = run.targets.length > 0 ? run.targets : [];
  const keys = new Map<string, ModelTarget>();
  for (const target of targets) {
    keys.set(targetKey(target), target);
  }
  for (const cell of run.results) {
    if (!keys.has(targetKey(cell.target))) {
      keys.set(targetKey(cell.target), cell.target);
    }
  }
  return [...keys.entries()].map(([key, target]) => {
    const cells = run.results.filter((cell) => targetKey(cell.target) === key);
    const judged = cells.filter((cell) => cell.judgeScore != null).map((cell) => cell.judgeScore as number);
    return {
      key,
      target,
      cells,
      passRate: cells.length === 0 ? 0 : (cells.filter(cellPassed).length / cells.length) * 100,
      avgActions: average(cells.map((cell) => cell.actions)),
      avgLatencyMs: average(cells.map((cell) => cell.latencyMs)),
      tokens: cells.reduce((sum, cell) => sum + cell.tokensIn + cell.tokensOut, 0),
      cost: cells.reduce((sum, cell) => sum + cell.costUsd, 0),
      judgeAvg: judged.length > 0 ? average(judged) : null,
    };
  });
}

function Delta({ value, unit, lowerIsBetter = false }: { value: number | null; unit: string; lowerIsBetter?: boolean }) {
  if (value === null) {
    return <span className="text-zinc-600">baseline</span>;
  }
  if (Math.abs(value) < 0.05) {
    return <span className="text-zinc-500">±0{unit}</span>;
  }
  const good = lowerIsBetter ? value < 0 : value > 0;
  return (
    <span className={cn("tabular-nums", good ? "text-emerald-400" : "text-rose-400")}>
      {value > 0 ? "+" : ""}
      {value.toFixed(Math.abs(value) >= 10 ? 0 : 1)}
      {unit}
    </span>
  );
}

function formatWhen(at: number) {
  return at ? new Date(at).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
}

function buildCheck(kind: CheckKind, value: string): AssertionSpec[] {
  const trimmed = value.trim();
  if (kind === "none" || !trimmed) {
    return [];
  }
  if (kind === "urlMatch") {
    return [{ id: newId("chk"), label: `URL matches ${trimmed}`, kind, pattern: trimmed, mode: "contains" }];
  }
  return [{ id: newId("chk"), label: `${kind === "textPresent" ? "Page shows" : "Page lacks"} "${trimmed}"`, kind, text: trimmed }];
}

/** Eval Harness: replay a suite of goals across model targets and compare them in a benchmark matrix. */
export function AgentEvalPanel({ id = "agent-eval", currentRunId = null, onSelectRun, onNotice }: Props) {
  const [suites, setSuites] = useState<EvalSuite[]>([]);
  const [runs, setRuns] = useState<EvalRun[]>([]);
  const [suiteId, setSuiteId] = useState<string>("");
  const [evalRunId, setEvalRunId] = useState<string>("");
  const [targets, setTargets] = useState<ModelTarget[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [baselineKey, setBaselineKey] = useState<string>("");

  const [creating, setCreating] = useState(false);
  const [newSuiteName, setNewSuiteName] = useState("");
  const [addingCase, setAddingCase] = useState(false);
  const [caseName, setCaseName] = useState("");
  const [caseGoal, setCaseGoal] = useState("");
  const [caseUrl, setCaseUrl] = useState("");
  const [caseMaxSteps, setCaseMaxSteps] = useState(20);
  const [caseCheckKind, setCaseCheckKind] = useState<CheckKind>("none");
  const [caseCheckValue, setCaseCheckValue] = useState("");
  const [caseRubric, setCaseRubric] = useState("");

  const [provider, setProvider] = useState<string>("local");
  const [model, setModel] = useState("");
  const [thinking, setThinking] = useState("");
  const [modelOptions, setModelOptions] = useState<string[]>([]);

  const fail = (reason: unknown) => setError(reason instanceof Error ? reason.message : String(reason));

  const upsertRun = useCallback((run: EvalRun) => {
    setRuns((prev) => {
      const index = prev.findIndex((entry) => entry.id === run.id);
      if (index === -1) {
        return [run, ...prev];
      }
      const next = [...prev];
      next[index] = run;
      return next;
    });
  }, []);

  const reload = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [nextSuites, nextRuns] = await Promise.all([agentEvalList(), agentEvalResults()]);
      setSuites(nextSuites);
      setRuns(nextRuns);
      setSuiteId((prev) => (nextSuites.some((suite) => suite.id === prev) ? prev : (nextSuites[0]?.id ?? "")));
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void onAgentEvalChanged(upsertRun).then((stop) => {
      if (cancelled) {
        stop();
      } else {
        unlisten = stop;
      }
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [upsertRun]);

  useEffect(() => {
    let cancelled = false;
    setModelOptions([]);
    listAiModelsForProvider(provider)
      .then((models) => {
        if (!cancelled) {
          setModelOptions(models);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setModelOptions([]);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [provider]);

  const suite = suites.find((entry) => entry.id === suiteId) ?? null;
  const suiteRuns = useMemo(
    () => runs.filter((run) => run.suiteId === suiteId).sort((a, b) => b.started - a.started),
    [runs, suiteId],
  );
  const shownRun = suiteRuns.find((run) => run.id === evalRunId) ?? suiteRuns[0] ?? null;
  const runningRun = suiteRuns.find((run) => run.status === "running") ?? null;
  const stats = useMemo(() => computeStats(shownRun), [shownRun]);
  const baseline = stats.find((row) => row.key === baselineKey) ?? stats[0] ?? null;
  const caseNames = useMemo(() => new Map((suite?.cases ?? []).map((entry) => [entry.id, entry.name])), [suite]);

  const saveSuite = async (next: EvalSuite) => {
    const saved = await agentEvalSaveSuite(next);
    setSuites((prev) => (prev.some((entry) => entry.id === saved.id) ? prev.map((entry) => (entry.id === saved.id ? saved : entry)) : [...prev, saved]));
    return saved;
  };

  const createSuite = async () => {
    const name = newSuiteName.trim();
    if (!name) {
      return;
    }
    setBusy("create");
    setError(null);
    try {
      const now = Date.now();
      const saved = await saveSuite({ id: newId("suite"), name, description: "", cases: [], created: now, updated: now });
      setSuiteId(saved.id);
      setNewSuiteName("");
      setCreating(false);
      onNotice?.(`Created eval suite “${saved.name}”.`);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const deleteSuite = async () => {
    if (!suite) {
      return;
    }
    setBusy("delete");
    setError(null);
    try {
      await agentEvalDeleteSuite(suite.id);
      const remaining = suites.filter((entry) => entry.id !== suite.id);
      setSuites(remaining);
      setSuiteId(remaining[0]?.id ?? "");
      onNotice?.(`Deleted eval suite “${suite.name}”.`);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const promote = async () => {
    if (!suite || currentRunId == null) {
      return;
    }
    setBusy("promote");
    setError(null);
    try {
      const updated = await agentEvalPromoteRun(currentRunId, suite.id);
      setSuites((prev) => prev.map((entry) => (entry.id === updated.id ? updated : entry)));
      onNotice?.(`Added this run to “${updated.name}” as an eval case.`);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const addCase = async () => {
    if (!suite || !caseGoal.trim()) {
      return;
    }
    setBusy("case");
    setError(null);
    try {
      const entry: EvalCase = {
        id: newId("case"),
        name: caseName.trim() || caseGoal.trim().slice(0, 48),
        goal: caseGoal.trim(),
        startUrl: caseUrl.trim(),
        sourceRunId: null,
        access: null,
        maxSteps: Math.max(1, Math.round(caseMaxSteps) || 20),
        checks: buildCheck(caseCheckKind, caseCheckValue),
        judgeRubric: caseRubric.trim(),
      };
      await saveSuite({ ...suite, cases: [...suite.cases, entry], updated: Date.now() });
      setCaseName("");
      setCaseGoal("");
      setCaseUrl("");
      setCaseCheckKind("none");
      setCaseCheckValue("");
      setCaseRubric("");
      setAddingCase(false);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const removeCase = async (caseId: string) => {
    if (!suite) {
      return;
    }
    setBusy(`rm-${caseId}`);
    setError(null);
    try {
      await saveSuite({ ...suite, cases: suite.cases.filter((entry) => entry.id !== caseId), updated: Date.now() });
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const addTarget = () => {
    const next: ModelTarget = { provider, model: model.trim(), ...(thinking.trim() ? { thinking: thinking.trim() } : {}) };
    if (!next.model && provider !== "local") {
      return;
    }
    if (targets.some((entry) => targetKey(entry) === targetKey(next))) {
      return;
    }
    setTargets((prev) => [...prev, next]);
    setModel("");
  };

  const start = async () => {
    if (!suite || targets.length === 0) {
      return;
    }
    setBusy("start");
    setError(null);
    try {
      const run = await agentEvalStart(suite.id, targets);
      upsertRun(run);
      setEvalRunId(run.id);
      setExpanded(null);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const stop = async () => {
    if (!runningRun) {
      return;
    }
    setBusy("stop");
    setError(null);
    try {
      await agentEvalStop(runningRun.id);
    } catch (reason: unknown) {
      fail(reason);
    } finally {
      setBusy(null);
    }
  };

  const doneCells = shownRun ? shownRun.results.filter((cell) => !cellPending(cell)).length : 0;
  const totalCells = shownRun ? Math.max(shownRun.results.length, shownRun.targets.length * (suite?.cases.length ?? 0)) : 0;

  return (
    <div id={id} className="min-h-0 flex-1 overflow-y-auto px-3 py-3">
      <div id={`${id}-body`} className="mx-auto flex max-w-[968px] flex-col gap-3">
        {error ? <AgentError id={`${id}-error`} text={error} alert /> : null}

        {/* Suite bar */}
        <div id={`${id}-suite-bar`} className="flex flex-wrap items-center gap-2 rounded-lg bg-zinc-900/70 px-3 py-2 ring-1 ring-zinc-800">
          <FlaskConical id={`${id}-suite-icon`} className="size-4 shrink-0 text-sky-400" aria-hidden />
          <select
            id={`${id}-suite-select`}
            aria-label="Eval suite"
            className={cn(inputClassName, "w-auto min-w-[10rem] max-w-[16rem]")}
            value={suiteId}
            disabled={suites.length === 0}
            onChange={(event) => {
              setSuiteId(event.target.value);
              setEvalRunId("");
              setExpanded(null);
              setBaselineKey("");
            }}
          >
            {suites.length === 0 ? <option value="">{loading ? "Loading…" : "No suites yet"}</option> : null}
            {suites.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name} ({entry.cases.length})
              </option>
            ))}
          </select>
          <Button id={`${id}-suite-new`} size="sm" variant="outline" onClick={() => setCreating((open) => !open)}>
            <Plus className="size-3.5" aria-hidden />
            New suite
          </Button>
          <Button
            id={`${id}-suite-promote`}
            size="sm"
            variant="outline"
            disabled={!suite || currentRunId == null || busy === "promote"}
            title={currentRunId == null ? "Open a run in the chat first" : "Save this run's goal, start URL and checks as an eval case"}
            onClick={() => void promote()}
          >
            <ListPlus className="size-3.5" aria-hidden />
            Promote current run to eval case
          </Button>
          <IconButton
            id={`${id}-suite-delete`}
            label="Delete suite"
            className="ml-auto size-7 text-rose-400 hover:text-rose-300"
            disabled={!suite || busy === "delete"}
            onClick={() => void deleteSuite()}
          >
            <Trash2 id={`${id}-suite-delete-icon`} aria-hidden />
          </IconButton>
        </div>

        {creating ? (
          <form
            id={`${id}-create-form`}
            className="flex items-center gap-2 rounded-lg bg-zinc-900/70 px-3 py-2 ring-1 ring-zinc-800"
            onSubmit={(event) => {
              event.preventDefault();
              void createSuite();
            }}
          >
            <input
              id={`${id}-create-name`}
              aria-label="Suite name"
              className={inputClassName}
              placeholder="Suite name, e.g. Checkout smoke tests"
              value={newSuiteName}
              autoFocus
              onChange={(event) => setNewSuiteName(event.target.value)}
            />
            <Button id={`${id}-create-save`} type="submit" size="sm" variant="primary" disabled={!newSuiteName.trim() || busy === "create"}>
              Create
            </Button>
            <Button id={`${id}-create-cancel`} size="sm" variant="ghost" onClick={() => setCreating(false)}>
              Cancel
            </Button>
          </form>
        ) : null}

        {!suite ? (
          <EmptyState
            id={`${id}-empty`}
            icon={FlaskConical}
            title={loading ? "Loading eval suites…" : "No eval suites yet"}
            hint="Create a suite, then add cases by promoting finished runs or writing goals by hand."
          />
        ) : (
          <>
            {/* Cases */}
            <section id={`${id}-cases`} aria-label="Eval cases" className="rounded-lg bg-zinc-900/70 ring-1 ring-zinc-800">
              <div id={`${id}-cases-header`} className="flex items-center justify-between gap-2 px-3 py-2">
                <h3 className="text-xs font-semibold text-zinc-200">
                  Cases <span className="font-normal text-zinc-500">({suite.cases.length})</span>
                </h3>
                <Button id={`${id}-case-toggle`} size="xs" variant="outline" onClick={() => setAddingCase((open) => !open)}>
                  <Plus className="size-3" aria-hidden />
                  Add case
                </Button>
              </div>
              {addingCase ? (
                <form
                  id={`${id}-case-form`}
                  className="grid gap-2 border-t border-zinc-800 px-3 py-2 sm:grid-cols-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void addCase();
                  }}
                >
                  <input id={`${id}-case-name`} aria-label="Case name" className={inputClassName} placeholder="Name (optional)" value={caseName} onChange={(event) => setCaseName(event.target.value)} />
                  <input id={`${id}-case-url`} aria-label="Start URL" className={inputClassName} placeholder="Start URL (optional)" value={caseUrl} onChange={(event) => setCaseUrl(event.target.value)} />
                  <textarea
                    id={`${id}-case-goal`}
                    aria-label="Goal"
                    rows={2}
                    className={cn(inputClassName, "resize-y sm:col-span-2")}
                    placeholder="Goal the agent should achieve"
                    value={caseGoal}
                    onChange={(event) => setCaseGoal(event.target.value)}
                  />
                  <div id={`${id}-case-check`} className="flex gap-2 sm:col-span-2">
                    <select
                      id={`${id}-case-check-kind`}
                      aria-label="Deterministic check"
                      className={cn(inputClassName, "w-auto shrink-0")}
                      value={caseCheckKind}
                      onChange={(event) => setCaseCheckKind(event.target.value as CheckKind)}
                    >
                      <option value="none">No check</option>
                      <option value="textPresent">Page shows text</option>
                      <option value="textAbsent">Page lacks text</option>
                      <option value="urlMatch">URL contains</option>
                    </select>
                    <input
                      id={`${id}-case-check-value`}
                      aria-label="Check value"
                      className={inputClassName}
                      placeholder="Check value"
                      disabled={caseCheckKind === "none"}
                      value={caseCheckValue}
                      onChange={(event) => setCaseCheckValue(event.target.value)}
                    />
                    <input
                      id={`${id}-case-max-steps`}
                      aria-label="Max steps"
                      type="number"
                      min={1}
                      className={cn(inputClassName, "w-20 shrink-0")}
                      title="Max steps"
                      value={caseMaxSteps}
                      onChange={(event) => setCaseMaxSteps(Number(event.target.value))}
                    />
                  </div>
                  <input
                    id={`${id}-case-rubric`}
                    aria-label="Judge rubric"
                    className={cn(inputClassName, "sm:col-span-2")}
                    placeholder="AI judge rubric (optional), e.g. “Cart contains exactly one item”"
                    value={caseRubric}
                    onChange={(event) => setCaseRubric(event.target.value)}
                  />
                  <div className="flex justify-end gap-2 sm:col-span-2">
                    <Button id={`${id}-case-cancel`} size="sm" variant="ghost" onClick={() => setAddingCase(false)}>
                      Cancel
                    </Button>
                    <Button id={`${id}-case-save`} type="submit" size="sm" variant="primary" disabled={!caseGoal.trim() || busy === "case"}>
                      Add case
                    </Button>
                  </div>
                </form>
              ) : null}
              {suite.cases.length === 0 ? (
                <p id={`${id}-cases-empty`} className="border-t border-zinc-800 px-3 py-2 text-[11px] text-zinc-500">
                  No cases yet. Promote the current run or add one by hand.
                </p>
              ) : (
                <ul id={`${id}-cases-list`} className="divide-y divide-zinc-800 border-t border-zinc-800">
                  {suite.cases.map((entry) => (
                    <li key={entry.id} id={`${id}-case-${entry.id}`} className="flex items-start gap-2 px-3 py-1.5">
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-medium text-zinc-200">{entry.name}</div>
                        <div className="truncate text-[11px] text-zinc-500" title={entry.goal}>
                          {entry.goal}
                        </div>
                        <div className="text-[10px] text-zinc-600">
                          {entry.checks.length} check{entry.checks.length === 1 ? "" : "s"} · ≤{entry.maxSteps} steps
                          {entry.judgeRubric ? " · judged" : ""}
                          {entry.sourceRunId != null ? ` · from run #${entry.sourceRunId}` : ""}
                        </div>
                      </div>
                      {entry.sourceRunId != null && onSelectRun ? (
                        <Button id={`${id}-case-${entry.id}-open`} size="xs" variant="ghost" onClick={() => onSelectRun(entry.sourceRunId as number)}>
                          Open run
                        </Button>
                      ) : null}
                      <IconButton
                        id={`${id}-case-${entry.id}-remove`}
                        label="Remove case"
                        className="size-6"
                        disabled={busy === `rm-${entry.id}`}
                        onClick={() => void removeCase(entry.id)}
                      >
                        <X id={`${id}-case-${entry.id}-remove-icon`} aria-hidden />
                      </IconButton>
                    </li>
                  ))}
                </ul>
              )}
            </section>

            {/* Targets */}
            <section id={`${id}-targets`} aria-label="Model targets" className="rounded-lg bg-zinc-900/70 px-3 py-2 ring-1 ring-zinc-800">
              <h3 className="mb-2 text-xs font-semibold text-zinc-200">Model targets</h3>
              <div id={`${id}-target-builder`} className="flex flex-wrap items-center gap-2">
                <select
                  id={`${id}-target-provider`}
                  aria-label="Provider"
                  className={cn(inputClassName, "w-auto")}
                  value={provider}
                  onChange={(event) => setProvider(event.target.value)}
                >
                  {AI_PROVIDERS.map((entry) => (
                    <option id={`${id}-target-${entry.id}`} key={entry.id} value={entry.id}>
                      {entry.label}
                    </option>
                  ))}
                </select>
                <input
                  id={`${id}-target-model`}
                  aria-label="Model"
                  list={`${id}-target-model-options`}
                  className={cn(inputClassName, "min-w-[10rem] flex-1")}
                  placeholder={provider === "local" ? "Model (blank = local default)" : "Model"}
                  value={model}
                  onChange={(event) => setModel(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      addTarget();
                    }
                  }}
                />
                <datalist id={`${id}-target-model-options`}>
                  {modelOptions.map((entry) => (
                    <option key={entry} value={entry} />
                  ))}
                </datalist>
                <input
                  id={`${id}-target-thinking`}
                  aria-label="Thinking level"
                  className={cn(inputClassName, "w-24")}
                  placeholder="Thinking"
                  value={thinking}
                  onChange={(event) => setThinking(event.target.value)}
                />
                <Button id={`${id}-target-add`} size="sm" variant="outline" disabled={!model.trim() && provider !== "local"} onClick={addTarget}>
                  <Plus className="size-3.5" aria-hidden />
                  Add target
                </Button>
              </div>
              {targets.length > 0 ? (
                <ul id={`${id}-target-list`} className="mt-2 flex flex-wrap gap-1.5">
                  {targets.map((entry) => (
                    <li
                      key={targetKey(entry)}
                      className="inline-flex items-center gap-1 rounded-full bg-zinc-800 py-0.5 pl-2 pr-1 text-[11px] text-zinc-200 ring-1 ring-zinc-700"
                    >
                      {targetLabel(entry)}
                      <button
                        type="button"
                        aria-label={`Remove ${targetLabel(entry)}`}
                        className="rounded-full p-0.5 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100"
                        onClick={() => setTargets((prev) => prev.filter((other) => targetKey(other) !== targetKey(entry)))}
                      >
                        <X className="size-3" aria-hidden />
                      </button>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="mt-2 text-[11px] text-zinc-500">Add one or more targets to benchmark. The first row of the matrix is the baseline by default.</p>
              )}
              <div id={`${id}-run-bar`} className="mt-3 flex flex-wrap items-center gap-2">
                <Button
                  id={`${id}-run`}
                  size="sm"
                  variant="primary"
                  disabled={targets.length === 0 || suite.cases.length === 0 || runningRun !== null || busy === "start"}
                  onClick={() => void start()}
                >
                  <Play className="size-3.5" aria-hidden />
                  Run Eval
                </Button>
                {runningRun ? (
                  <Button id={`${id}-stop`} size="sm" variant="destructiveOutline" disabled={busy === "stop"} onClick={() => void stop()}>
                    <Square className="size-3.5" aria-hidden />
                    Stop
                  </Button>
                ) : null}
                <span className="text-[11px] text-zinc-500">
                  {suite.cases.length} case{suite.cases.length === 1 ? "" : "s"} × {targets.length} target{targets.length === 1 ? "" : "s"}
                  {runningRun ? ` · ${doneCells}/${totalCells} cells finished` : ""}
                </span>
              </div>
            </section>

            {/* Matrix */}
            <section id={`${id}-matrix`} aria-label="Benchmark matrix" className="rounded-lg bg-zinc-900/70 ring-1 ring-zinc-800">
              <div id={`${id}-matrix-header`} className="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
                <h3 className="text-xs font-semibold text-zinc-200">Benchmark matrix</h3>
                {suiteRuns.length > 0 ? (
                  <select
                    id={`${id}-matrix-run`}
                    aria-label="Eval run"
                    className={cn(inputClassName, "w-auto max-w-[14rem] py-1 text-xs")}
                    value={shownRun?.id ?? ""}
                    onChange={(event) => {
                      setEvalRunId(event.target.value);
                      setExpanded(null);
                      setBaselineKey("");
                    }}
                  >
                    {suiteRuns.map((run) => (
                      <option key={run.id} value={run.id}>
                        {formatWhen(run.started)} · {run.status}
                      </option>
                    ))}
                  </select>
                ) : null}
              </div>
              {!shownRun || stats.length === 0 ? (
                <p id={`${id}-matrix-empty`} className="border-t border-zinc-800 px-3 py-3 text-[11px] text-zinc-500">
                  No results yet. Run the suite to fill the matrix.
                </p>
              ) : (
                <div className="overflow-x-auto border-t border-zinc-800">
                  <table id={`${id}-matrix-table`} className="w-full min-w-[640px] text-left text-[11px]">
                    <thead className="text-[10px] uppercase tracking-wide text-zinc-500">
                      <tr>
                        <th className="px-3 py-1.5 font-medium">Model target</th>
                        <th className="px-2 py-1.5 text-right font-medium">Pass rate</th>
                        <th className="px-2 py-1.5 text-right font-medium">Avg actions</th>
                        <th className="px-2 py-1.5 text-right font-medium">Avg latency</th>
                        <th className="px-2 py-1.5 text-right font-medium">Tokens</th>
                        <th className="px-2 py-1.5 text-right font-medium">Est. cost</th>
                        <th className="px-3 py-1.5 text-right font-medium">Δ vs. baseline</th>
                      </tr>
                    </thead>
                    <tbody>
                      {stats.map((row) => {
                        const isBaseline = baseline?.key === row.key;
                        const open = expanded === row.key;
                        return (
                          <Fragment key={row.key}>
                            <tr
                              id={`${id}-row-${row.key}`}
                              className={cn("cursor-pointer border-t border-zinc-800 hover:bg-zinc-800/40", open && "bg-zinc-800/30")}
                              onClick={() => setExpanded(open ? null : row.key)}
                            >
                              <td className="px-3 py-1.5">
                                <button
                                  type="button"
                                  aria-expanded={open}
                                  className="inline-flex items-center gap-1 text-left font-medium text-zinc-100"
                                  onClick={(event) => {
                                    event.stopPropagation();
                                    setExpanded(open ? null : row.key);
                                  }}
                                >
                                  {open ? <ChevronDown className="size-3" aria-hidden /> : <ChevronRight className="size-3" aria-hidden />}
                                  {targetLabel(row.target)}
                                </button>
                                {isBaseline ? (
                                  <span className="ml-1.5 rounded bg-sky-500/15 px-1 text-[9px] font-semibold uppercase text-sky-300">base</span>
                                ) : (
                                  <button
                                    type="button"
                                    className="ml-1.5 text-[9px] uppercase text-zinc-500 hover:text-sky-300"
                                    onClick={(event) => {
                                      event.stopPropagation();
                                      setBaselineKey(row.key);
                                    }}
                                  >
                                    set base
                                  </button>
                                )}
                              </td>
                              <td className="px-2 py-1.5 text-right tabular-nums text-zinc-100">
                                {row.passRate.toFixed(0)}%
                                <span className="ml-1 text-zinc-500">
                                  ({row.cells.filter(cellPassed).length}/{row.cells.length})
                                </span>
                              </td>
                              <td className="px-2 py-1.5 text-right tabular-nums text-zinc-300">{row.avgActions.toFixed(1)}</td>
                              <td className="px-2 py-1.5 text-right tabular-nums text-zinc-300">{formatElapsed(row.avgLatencyMs)}</td>
                              <td className="px-2 py-1.5 text-right tabular-nums text-zinc-300">{formatTokens(row.tokens)}</td>
                              <td className="px-2 py-1.5 text-right tabular-nums text-zinc-300">{formatCost(row.cost)}</td>
                              <td className="px-3 py-1.5 text-right">
                                {isBaseline || !baseline ? (
                                  <Delta value={null} unit="" />
                                ) : (
                                  <span className="inline-flex flex-col items-end leading-tight">
                                    <Delta value={row.passRate - baseline.passRate} unit=" pts" />
                                    <span className="text-[10px] text-zinc-500">
                                      <Delta value={row.cost - baseline.cost} unit="" lowerIsBetter />
                                      {" cost"}
                                    </span>
                                  </span>
                                )}
                              </td>
                            </tr>
                            {open ? (
                              <tr id={`${id}-row-${row.key}-details`} className="bg-zinc-950/60">
                                <td colSpan={7} className="px-3 py-2">
                                  <ul className="flex flex-col gap-1.5">
                                    {row.cells.map((cell) => (
                                      <li
                                        key={`${cell.caseId}-${cell.runId ?? "x"}`}
                                        className="rounded-md bg-zinc-900 px-2 py-1.5 ring-1 ring-zinc-800"
                                      >
                                        <div className="flex flex-wrap items-center gap-2">
                                          <span
                                            className={cn(
                                              "rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase",
                                              cellPending(cell)
                                                ? "bg-sky-500/15 text-sky-300"
                                                : cellPassed(cell)
                                                  ? "bg-emerald-500/15 text-emerald-300"
                                                  : "bg-rose-500/15 text-rose-300",
                                            )}
                                          >
                                            {cellPending(cell) ? "running" : cellPassed(cell) ? "pass" : "fail"}
                                          </span>
                                          <span className="min-w-0 flex-1 truncate font-medium text-zinc-200">{caseNames.get(cell.caseId) ?? cell.caseId}</span>
                                          <span className="tabular-nums text-zinc-500">
                                            {cell.actions} actions · {formatElapsed(cell.latencyMs)} · {formatTokens(cell.tokensIn + cell.tokensOut)} tok · {formatCost(cell.costUsd)}
                                          </span>
                                          {cell.runId != null && onSelectRun ? (
                                            <Button id={`${id}-cell-${cell.caseId}-open`} size="xs" variant="ghost" onClick={() => onSelectRun(cell.runId as number)}>
                                              Open run
                                            </Button>
                                          ) : null}
                                        </div>
                                        {cell.judgeScore != null || cell.judgeRationale ? (
                                          <p className="mt-1 text-[11px] text-zinc-400">
                                            {cell.judgeScore != null ? <strong className="mr-1 tabular-nums text-zinc-200">Judge {cell.judgeScore.toFixed(2)}</strong> : null}
                                            {cell.judgeRationale}
                                          </p>
                                        ) : null}
                                        {cell.error ? <p className="mt-1 text-[11px] text-rose-300">{cell.error}</p> : null}
                                      </li>
                                    ))}
                                  </ul>
                                </td>
                              </tr>
                            ) : null}
                          </Fragment>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          </>
        )}
      </div>
    </div>
  );
}
