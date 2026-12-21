import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertCircle, CheckSquare, Loader2, Play, Plus, Save, ShieldCheck, Sparkles, Square, Trash2 } from "lucide-react";
import type { Flow, FlowStep, PlaybookDraft, VariableSpec } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { IconButton } from "@/components/IconButton";
import { Toggle } from "@/components/Toggle";
import { agentDraftPlaybook, agentPromotePlaybook, runFlow } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";

export type AgentPlaybookModalProps = {
  id?: string;
  open?: boolean;
  runId: number | null;
  stepIndices?: number[] | null;
  tabId: number | null;
  onClose: () => void;
  onSaved?: (flow: Flow) => void;
  onNotice?: (text: string) => void;
};

type HealModeOption = "" | "strict" | "ask";

const VARIABLE_KINDS: VariableSpec["kind"][] = ["text", "url", "number", "date", "secret", "file"];

function errorOf(reason: unknown) {
  return typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Something went wrong.";
}

function normalizeHealMode(mode: FlowStep["healMode"]): HealModeOption {
  if (mode === "strict" || mode === "ask") {
    return mode;
  }
  return "";
}

function stepSummary(step: FlowStep): string {
  if (step.note.trim()) {
    return step.note.trim();
  }
  if (step.target?.description?.trim()) {
    return step.target.description.trim();
  }
  if (step.target?.name?.trim()) {
    return step.target.name.trim();
  }
  if (step.target?.text?.trim()) {
    return step.target.text.trim();
  }
  if (step.prompt.trim()) {
    return step.prompt.trim();
  }
  if (step.url.trim()) {
    return step.url.trim();
  }
  if (step.text.trim()) {
    return step.text.trim();
  }
  if (step.keys.trim()) {
    return step.keys.trim();
  }
  if (step.assertion?.label?.trim()) {
    return step.assertion.label.trim();
  }
  return step.kind;
}

function stepDetail(step: FlowStep): string {
  const parts: string[] = [];
  if (step.url.trim()) {
    parts.push(step.url.trim());
  }
  if (step.text.trim()) {
    parts.push(`"${step.text.trim()}"`);
  }
  if (step.target?.css?.trim()) {
    parts.push(step.target.css.trim());
  }
  return parts.join(" · ");
}

function buildFinalDraft(draft: PlaybookDraft): PlaybookDraft {
  const variables: Record<string, string> = { ...draft.variables };
  const variableSpecs = draft.variableSpecs
    .map((spec) => ({
      ...spec,
      name: spec.name.trim(),
      label: spec.label.trim() || spec.name.trim(),
    }))
    .filter((spec) => spec.name.length > 0);

  for (const spec of variableSpecs) {
    variables[spec.name] = spec.defaultValue;
  }

  return {
    ...draft,
    name: draft.name.trim() || "Untitled playbook",
    description: draft.description.trim(),
    startUrl: draft.startUrl.trim(),
    variableSpecs,
    variables,
  };
}

/** Modal dialog to draft, customize, parameterize, and promote an agent run to a reusable Playbook flow. */
export function AgentPlaybookModal({
  id = "agent-playbook-modal",
  open = true,
  runId,
  stepIndices,
  tabId,
  onClose,
  onSaved,
  onNotice,
}: AgentPlaybookModalProps) {
  const [useAi, setUseAi] = useState(false);
  const [draft, setDraft] = useState<PlaybookDraft | null>(null);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState<"save" | "run" | null>(null);
  const [error, setError] = useState<string | null>(null);

  const stepIndicesKey = stepIndices?.length ? stepIndices.join(",") : "";
  const normalizedIndices = useMemo(
    () => (stepIndicesKey ? stepIndicesKey.split(",").map((value) => Number(value)).filter(Number.isFinite) : null),
    [stepIndicesKey],
  );

  const loadDraft = useCallback(
    async (ai: boolean) => {
      if (!open || runId == null) {
        return;
      }
      setLoading(true);
      setError(null);
      try {
        const next = await agentDraftPlaybook(runId, normalizedIndices, ai);
        setDraft(next);
      } catch (reason: unknown) {
        setError(errorOf(reason));
      } finally {
        setLoading(false);
      }
    },
    [open, runId, normalizedIndices],
  );

  useEffect(() => {
    if (!open || runId == null) {
      return;
    }
    let live = true;
    setLoading(true);
    setError(null);
    void agentDraftPlaybook(runId, normalizedIndices, useAi)
      .then((next) => {
        if (live) {
          setDraft(next);
        }
      })
      .catch((reason: unknown) => {
        if (live) {
          setError(errorOf(reason));
        }
      })
      .finally(() => {
        if (live) {
          setLoading(false);
        }
      });
    return () => {
      live = false;
    };
  }, [open, runId, normalizedIndices, useAi]);

  if (!open || runId == null) {
    return null;
  }

  const includedCount = draft ? draft.steps.filter((step) => !step.disabled).length : 0;
  const totalSteps = draft ? draft.steps.length : 0;

  const updateStep = (index: number, patch: Partial<FlowStep>) => {
    setDraft((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        steps: current.steps.map((step, i) => (i === index ? { ...step, ...patch } : step)),
      };
    });
  };

  const setAllStepsIncluded = (included: boolean) => {
    setDraft((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        steps: current.steps.map((step) => ({ ...step, disabled: !included })),
      };
    });
  };

  const updateVariableSpec = (index: number, patch: Partial<VariableSpec>) => {
    setDraft((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        variableSpecs: current.variableSpecs.map((spec, i) => (i === index ? { ...spec, ...patch } : spec)),
      };
    });
  };

  const addVariableSpec = () => {
    setDraft((current) => {
      if (!current) {
        return current;
      }
      const nextIndex = current.variableSpecs.length + 1;
      const newSpec: VariableSpec = {
        name: `param${nextIndex}`,
        label: `Parameter ${nextIndex}`,
        kind: "text",
        defaultValue: "",
        required: false,
        description: "",
      };
      return {
        ...current,
        variableSpecs: [...current.variableSpecs, newSpec],
      };
    });
  };

  const removeVariableSpec = (index: number) => {
    setDraft((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        variableSpecs: current.variableSpecs.filter((_, i) => i !== index),
      };
    });
  };

  const handleSave = async (andRun: boolean) => {
    if (!draft || saving || loading) {
      return;
    }
    if (!draft.name.trim()) {
      setError("Please enter a playbook name.");
      return;
    }
    if (includedCount === 0) {
      setError("Include at least one step in the playbook.");
      return;
    }

    const finalDraft = buildFinalDraft(draft);
    if (andRun) {
      const missingRequired = finalDraft.variableSpecs.filter((spec) => spec.required && !spec.defaultValue.trim());
      if (missingRequired.length > 0) {
        setError(`Enter a value for required parameter(s): ${missingRequired.map((s) => s.label || s.name).join(", ")}.`);
        return;
      }
    }

    setSaving(andRun ? "run" : "save");
    setError(null);
    try {
      const flow = await agentPromotePlaybook(runId, finalDraft);
      if (andRun) {
        await runFlow(flow.id, tabId ?? undefined, { vars: finalDraft.variables });
        onNotice?.(`Saved and started playbook “${flow.name}”`);
      } else {
        onNotice?.(`Saved playbook “${flow.name}”`);
      }
      onSaved?.(flow);
      onClose();
    } catch (reason: unknown) {
      setError(errorOf(reason));
    } finally {
      setSaving(null);
    }
  };

  const busy = loading || saving !== null;

  return (
    <Dialog
      id={id}
      title="Promote Run to Playbook"
      open={open}
      onClose={onClose}
      panelClassName="max-w-3xl bg-zinc-950 border-zinc-800"
      bodyClassName="flex flex-col gap-3 p-4"
    >
      <div id={`${id}-toolbar`} className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-zinc-900/70 px-3 py-2 ring-1 ring-zinc-800">
        <div className="flex items-center gap-2 text-xs text-zinc-300">
          <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-zinc-200">
            Run #{runId}
          </span>
          {normalizedIndices?.length ? (
            <span className="rounded bg-sky-950/70 px-1.5 py-0.5 text-[11px] text-sky-300 ring-1 ring-sky-900/60">
              {normalizedIndices.length} source step{normalizedIndices.length === 1 ? "" : "s"} selected
            </span>
          ) : (
            <span className="text-[11px] text-zinc-500">Full recorded run</span>
          )}
        </div>
        <div className="flex items-center gap-2">
          <Sparkles className={cn("size-3.5", useAi ? "text-sky-400" : "text-zinc-500")} aria-hidden />
          <span className="text-xs font-medium text-zinc-200">AI Polish</span>
          <Toggle
            id={`${id}-ai-polish`}
            checked={useAi}
            disabled={busy}
            aria-label="AI Polish"
            onChange={(checked) => setUseAi(checked)}
          />
        </div>
      </div>

      {error ? (
        <div id={`${id}-error`} role="alert" className="flex items-center justify-between gap-2 rounded-md bg-red-950/50 px-3 py-2 text-xs text-red-200 ring-1 ring-red-900/60">
          <div className="flex items-center gap-2">
            <AlertCircle className="size-3.5 shrink-0 text-red-400" aria-hidden />
            <span>{error}</span>
          </div>
          {!draft ? (
            <Button id={`${id}-retry`} size="xs" variant="outline" onClick={() => void loadDraft(useAi)}>
              Retry
            </Button>
          ) : null}
        </div>
      ) : null}

      {loading && !draft ? (
        <div id={`${id}-loading`} className="flex items-center justify-center gap-2 py-12 text-xs text-zinc-400">
          <Loader2 className="size-4 animate-spin text-sky-400" aria-hidden />
          <span>{useAi ? "Polishing playbook with AI…" : "Drafting playbook from run…"}</span>
        </div>
      ) : draft ? (
        <>
          <div id={`${id}-meta`} className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <label id={`${id}-name-field`} className="flex flex-col gap-1">
              <span className="text-[11px] font-medium text-zinc-400">Name</span>
              <input
                id={`${id}-name`}
                type="text"
                autoFocus
                className={cn(inputClassName, "h-8 py-1 text-xs")}
                placeholder="Playbook name"
                value={draft.name}
                disabled={busy}
                onChange={(event) => setDraft((current) => (current ? { ...current, name: event.target.value } : current))}
              />
            </label>
            <label id={`${id}-start-url-field`} className="flex flex-col gap-1">
              <span className="text-[11px] font-medium text-zinc-400">Start URL</span>
              <input
                id={`${id}-start-url`}
                type="text"
                className={cn(inputClassName, "h-8 py-1 text-xs")}
                placeholder="https://…"
                value={draft.startUrl}
                disabled={busy}
                onChange={(event) => setDraft((current) => (current ? { ...current, startUrl: event.target.value } : current))}
              />
            </label>
            <label id={`${id}-description-field`} className="flex flex-col gap-1 sm:col-span-2">
              <span className="text-[11px] font-medium text-zinc-400">Description</span>
              <textarea
                id={`${id}-description`}
                rows={2}
                className={cn(inputClassName, "resize-y py-1.5 text-xs")}
                placeholder="What this playbook automates…"
                value={draft.description}
                disabled={busy}
                onChange={(event) => setDraft((current) => (current ? { ...current, description: event.target.value } : current))}
              />
            </label>
          </div>

          <div id={`${id}-autofill-row`} className="flex items-center justify-between gap-2 rounded-md bg-zinc-900/60 px-3 py-2 ring-1 ring-zinc-800">
            <div className="flex flex-col">
              <span className="text-xs font-medium text-zinc-200">Allow password autofill</span>
              <span className="text-[11px] text-zinc-500">Permit password manager autofill steps during replay without exposing secrets.</span>
            </div>
            <Toggle
              id={`${id}-allow-autofill`}
              checked={draft.allowPasswordAutofill}
              disabled={busy}
              aria-label="Allow password autofill"
              onChange={(checked) =>
                setDraft((current) => (current ? { ...current, allowPasswordAutofill: checked } : current))
              }
            />
          </div>

          <section id={`${id}-steps-section`} className="flex flex-col gap-1.5 rounded-md bg-zinc-900/50 p-2.5 ring-1 ring-zinc-800">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="text-xs font-medium text-zinc-200">Steps</span>
                <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                  {includedCount} / {totalSteps} included
                </span>
                {loading ? <Loader2 className="size-3 animate-spin text-sky-400" aria-hidden /> : null}
              </div>
              <div className="flex items-center gap-1">
                <Button
                  id={`${id}-steps-include-all`}
                  size="xs"
                  variant="ghost"
                  disabled={busy || includedCount === totalSteps}
                  onClick={() => setAllStepsIncluded(true)}
                >
                  <CheckSquare className="size-3" aria-hidden />
                  All
                </Button>
                <Button
                  id={`${id}-steps-exclude-all`}
                  size="xs"
                  variant="ghost"
                  disabled={busy || includedCount === 0}
                  onClick={() => setAllStepsIncluded(false)}
                >
                  <Square className="size-3" aria-hidden />
                  None
                </Button>
              </div>
            </div>

            {draft.steps.length > 0 ? (
              <ul id={`${id}-steps-list`} className="flex max-h-52 flex-col gap-1 overflow-y-auto pr-0.5">
                {draft.steps.map((step, index) => {
                  const included = !step.disabled;
                  const detail = stepDetail(step);
                  return (
                    <li
                      id={`${id}-step-${index}`}
                      key={step.id || `${index}-${step.kind}`}
                      className={cn(
                        "flex items-center gap-2 rounded px-2 py-1.5 text-xs ring-1 transition-colors",
                        included ? "bg-zinc-950/70 ring-zinc-800" : "bg-zinc-950/30 opacity-55 ring-zinc-800/50",
                      )}
                    >
                      <input
                        id={`${id}-step-${index}-include`}
                        type="checkbox"
                        aria-label={`Include step ${index + 1}`}
                        className="size-3.5 shrink-0 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                        checked={included}
                        disabled={busy}
                        onChange={(event) => updateStep(index, { disabled: !event.target.checked })}
                      />
                      <span className="shrink-0 text-[10px] tabular-nums text-zinc-500">#{index + 1}</span>
                      <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium text-sky-300">
                        {step.kind}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className={cn("truncate text-zinc-200", !included && "line-through")}>{stepSummary(step)}</div>
                        {detail ? <div className="truncate text-[10px] text-zinc-500">{detail}</div> : null}
                      </div>
                      <label className="flex shrink-0 items-center gap-1 text-[10px] text-zinc-400">
                        <span>Heal</span>
                        <select
                          id={`${id}-step-${index}-heal`}
                          aria-label={`Heal mode for step ${index + 1}`}
                          className="h-6 rounded border border-zinc-700 bg-zinc-900 px-1.5 text-[11px] text-zinc-200 outline-none focus:border-sky-500"
                          value={normalizeHealMode(step.healMode)}
                          disabled={busy}
                          onChange={(event) => updateStep(index, { healMode: event.target.value as HealModeOption })}
                        >
                          <option value="">auto</option>
                          <option value="strict">strict</option>
                          <option value="ask">ask</option>
                        </select>
                      </label>
                    </li>
                  );
                })}
              </ul>
            ) : (
              <p id={`${id}-steps-empty`} className="py-2 text-xs text-zinc-500">
                No replayable steps were recorded for this selection.
              </p>
            )}
          </section>

          <section id={`${id}-params-section`} className="flex flex-col gap-1.5 rounded-md bg-zinc-900/50 p-2.5 ring-1 ring-zinc-800">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="text-xs font-medium text-zinc-200">Detected {"{{var}}"} Parameters</span>
                <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                  {draft.variableSpecs.length}
                </span>
              </div>
              <Button id={`${id}-params-add`} size="xs" variant="ghost" disabled={busy} onClick={addVariableSpec}>
                <Plus className="size-3" aria-hidden />
                Add parameter
              </Button>
            </div>

            {draft.variableSpecs.length > 0 ? (
              <div id={`${id}-params-table-wrap`} className="overflow-x-auto">
                <table id={`${id}-params-table`} className="w-full border-collapse text-left text-[11px]">
                  <thead>
                    <tr className="border-b border-zinc-800 text-[10px] uppercase tracking-wide text-zinc-500">
                      <th className="py-1 pr-2 font-medium">Name</th>
                      <th className="py-1 pr-2 font-medium">Label</th>
                      <th className="py-1 pr-2 font-medium">Kind</th>
                      <th className="py-1 pr-2 font-medium">Default / Value</th>
                      <th className="py-1 pr-2 text-center font-medium">Req</th>
                      <th className="py-1 text-right font-medium" aria-label="Actions" />
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800/60">
                    {draft.variableSpecs.map((spec, index) => (
                      <tr id={`${id}-param-${index}`} key={`${index}-${spec.name}`}>
                        <td className="py-1.5 pr-2">
                          <input
                            id={`${id}-param-${index}-name`}
                            type="text"
                            className={cn(inputClassName, "h-6 px-1.5 py-0.5 font-mono text-[11px]")}
                            placeholder="varName"
                            value={spec.name}
                            disabled={busy}
                            onChange={(event) => updateVariableSpec(index, { name: event.target.value })}
                          />
                        </td>
                        <td className="py-1.5 pr-2">
                          <input
                            id={`${id}-param-${index}-label`}
                            type="text"
                            className={cn(inputClassName, "h-6 px-1.5 py-0.5 text-[11px]")}
                            placeholder="Label"
                            value={spec.label}
                            disabled={busy}
                            onChange={(event) => updateVariableSpec(index, { label: event.target.value })}
                          />
                        </td>
                        <td className="py-1.5 pr-2">
                          <select
                            id={`${id}-param-${index}-kind`}
                            aria-label={`Kind for ${spec.name || `parameter ${index + 1}`}`}
                            className="h-6 rounded border border-zinc-700 bg-zinc-950 px-1.5 text-[11px] text-zinc-200 outline-none focus:border-sky-500"
                            value={spec.kind}
                            disabled={busy}
                            onChange={(event) => updateVariableSpec(index, { kind: event.target.value as VariableSpec["kind"] })}
                          >
                            {VARIABLE_KINDS.map((kind) => (
                              <option key={kind} value={kind}>
                                {kind}
                              </option>
                            ))}
                          </select>
                        </td>
                        <td className="py-1.5 pr-2">
                          <input
                            id={`${id}-param-${index}-default`}
                            type={
                              spec.kind === "secret"
                                ? "password"
                                : spec.kind === "number"
                                  ? "number"
                                  : spec.kind === "date"
                                    ? "date"
                                    : spec.kind === "url"
                                      ? "url"
                                      : "text"
                            }
                            className={cn(inputClassName, "h-6 px-1.5 py-0.5 text-[11px]")}
                            placeholder="Value…"
                            value={spec.defaultValue}
                            disabled={busy}
                            onChange={(event) => updateVariableSpec(index, { defaultValue: event.target.value })}
                          />
                        </td>
                        <td className="py-1.5 pr-2 text-center">
                          <input
                            id={`${id}-param-${index}-required`}
                            type="checkbox"
                            aria-label={`Require ${spec.name || `parameter ${index + 1}`}`}
                            className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                            checked={spec.required}
                            disabled={busy}
                            onChange={(event) => updateVariableSpec(index, { required: event.target.checked })}
                          />
                        </td>
                        <td className="py-1.5 text-right">
                          <IconButton
                            id={`${id}-param-${index}-delete`}
                            label="Remove parameter"
                            className="size-6 text-zinc-500 hover:text-red-400"
                            disabled={busy}
                            onClick={() => removeVariableSpec(index)}
                          >
                            <Trash2 className="size-3" aria-hidden />
                          </IconButton>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p id={`${id}-params-empty`} className="text-[11px] text-zinc-500">
                No {"{{var}}"} parameters detected in step inputs.
              </p>
            )}
          </section>

          <div id={`${id}-assertions-preview`} className="flex flex-col gap-1 rounded-md bg-zinc-900/50 px-3 py-2 text-xs ring-1 ring-zinc-800">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 font-medium text-zinc-200">
                <ShieldCheck className="size-3.5 text-sky-400" aria-hidden />
                Assertions attached
              </span>
              <span className="rounded-full bg-zinc-800 px-2 py-0.5 text-[11px] tabular-nums text-sky-300">
                {draft.assertions.length} {draft.assertions.length === 1 ? "assertion" : "assertions"}
              </span>
            </div>
            {draft.assertions.length > 0 ? (
              <div className="flex flex-wrap gap-1 pt-0.5">
                {draft.assertions.map((assertion) => (
                  <span
                    key={assertion.id}
                    className="inline-flex items-center gap-1 rounded bg-zinc-950 px-1.5 py-0.5 text-[10px] text-zinc-300 ring-1 ring-zinc-800"
                  >
                    <span className="text-sky-400">{assertion.kind}</span>
                    <span>{assertion.label || assertion.pattern || assertion.text || assertion.selector || "check"}</span>
                    {assertion.soft ? <span className="text-amber-300">(soft)</span> : null}
                  </span>
                ))}
              </div>
            ) : (
              <span className="text-[11px] text-zinc-500">No assertions attached to this run.</span>
            )}
          </div>
        </>
      ) : null}

      <div id={`${id}-footer`} className="flex flex-wrap items-center justify-end gap-2 border-t border-zinc-800 pt-3">
        <Button id={`${id}-cancel`} size="sm" variant="ghost" disabled={saving !== null} onClick={onClose}>
          Cancel
        </Button>
        <Button
          id={`${id}-save`}
          size="sm"
          variant="secondary"
          disabled={!draft || busy || includedCount === 0}
          onClick={() => void handleSave(false)}
        >
          {saving === "save" ? <Loader2 className="size-3.5 animate-spin" aria-hidden /> : <Save className="size-3.5" aria-hidden />}
          Save Playbook
        </Button>
        <Button
          id={`${id}-save-run`}
          size="sm"
          variant="primary"
          disabled={!draft || busy || includedCount === 0}
          onClick={() => void handleSave(true)}
        >
          {saving === "run" ? <Loader2 className="size-3.5 animate-spin" aria-hidden /> : <Play className="size-3.5" aria-hidden />}
          Save &amp; Run with Params
        </Button>
      </div>
    </Dialog>
  );
}
