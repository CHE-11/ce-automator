import { useState } from "react";
import { Check, ChevronDown, ChevronRight, Circle, GraduationCap, Square, X } from "lucide-react";
import type { AgentDemoState, DemoDistillOptions } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { removeRecordedStep } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { stepKindLabel, stepSummary } from "../automation/flow-model";

type Props = {
  id?: string;
  demo: AgentDemoState;
  onStop: (options: DemoDistillOptions) => Promise<void>;
  onCancel: () => Promise<void>;
};

/** Compact docked banner shown while the user records a Teach-by-Demonstration workflow. */
export function AgentTeachBanner({ id = "agent-teach-banner", demo, onStop, onCancel }: Props) {
  const [stepsOpen, setStepsOpen] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [saveSkill, setSaveSkill] = useState(true);
  const [saveGoldTrajectory, setSaveGoldTrajectory] = useState(true);
  const [saveFlow, setSaveFlow] = useState(false);
  const [busy, setBusy] = useState<"stop" | "cancel" | null>(null);
  const [removingIndex, setRemovingIndex] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  const stepCount = demo.steps.length;

  const handleRemoveStep = async (index: number) => {
    setError(null);
    setRemovingIndex(index);
    try {
      await removeRecordedStep(index);
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setRemovingIndex(null);
    }
  };

  const handleCancel = async () => {
    setError(null);
    setBusy("cancel");
    try {
      await onCancel();
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  };

  const handleConfirmStop = async () => {
    setError(null);
    setBusy("stop");
    try {
      await onStop({ saveSkill, saveGoldTrajectory, saveFlow });
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section
      id={id}
      aria-label="Teach-by-demonstration recording"
      className="flex flex-col gap-2 rounded-lg border border-rose-500/40 bg-rose-950/20 p-2.5 text-xs ring-1 ring-rose-500/15"
    >
      <div id={`${id}-header`} className="flex items-start justify-between gap-2">
        <div id={`${id}-status`} className="flex min-w-0 flex-1 items-start gap-2">
          <Circle
            id={`${id}-dot`}
            className="mt-0.5 size-2.5 shrink-0 animate-pulse fill-rose-500 text-rose-500"
            aria-hidden
          />
          <div id={`${id}-meta`} className="min-w-0 flex-1">
            <div id={`${id}-title-row`} className="flex flex-wrap items-center gap-1.5">
              <span id={`${id}-badge`} className="inline-flex items-center gap-1 text-[11px] font-semibold text-rose-300">
                <GraduationCap id={`${id}-badge-icon`} className="size-3" aria-hidden />
                Teaching
              </span>
              {demo.site ? (
                <span id={`${id}-site`} className="truncate rounded bg-zinc-900/90 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-800">
                  {demo.site}
                </span>
              ) : null}
              <button
                id={`${id}-steps-toggle`}
                type="button"
                aria-expanded={stepsOpen}
                className="inline-flex items-center gap-1 rounded bg-zinc-900/90 px-1.5 py-0.5 text-[10px] font-medium tabular-nums text-zinc-300 ring-1 ring-zinc-700/80 transition-colors hover:bg-zinc-800"
                onClick={() => setStepsOpen((open) => !open)}
              >
                {stepsOpen ? (
                  <ChevronDown id={`${id}-steps-toggle-icon`} className="size-3 text-zinc-400" aria-hidden />
                ) : (
                  <ChevronRight id={`${id}-steps-toggle-icon`} className="size-3 text-zinc-400" aria-hidden />
                )}
                {stepCount} {stepCount === 1 ? "step" : "steps"}
              </button>
            </div>
            <p id={`${id}-goal`} className="mt-0.5 truncate text-[11px] font-medium text-zinc-100" title={demo.goal}>
              {demo.goal || "Perform actions in the browser to teach the agent"}
            </p>
          </div>
        </div>

        <div id={`${id}-actions`} className="flex shrink-0 items-center gap-1.5">
          <Button
            id={`${id}-cancel`}
            size="xs"
            variant="ghost"
            disabled={busy !== null}
            onClick={() => void handleCancel()}
          >
            Cancel
          </Button>
          <Button
            id={`${id}-finish`}
            size="xs"
            variant="primary"
            disabled={busy !== null}
            onClick={() => setConfirmOpen((open) => !open)}
          >
            <Square id={`${id}-finish-icon`} className="size-2.5" aria-hidden />
            Finish &amp; Distill
          </Button>
        </div>
      </div>

      {error ? (
        <p id={`${id}-error`} role="alert" className="rounded bg-red-950/60 px-2 py-1 text-[11px] text-red-300 ring-1 ring-red-900/60">
          {error}
        </p>
      ) : null}

      {stepsOpen ? (
        <div id={`${id}-steps-wrap`} className="rounded-md bg-zinc-950/80 p-1.5 ring-1 ring-zinc-800">
          {stepCount === 0 ? (
            <p id={`${id}-steps-empty`} className="px-1.5 py-1 text-[11px] text-zinc-500">
              No actions recorded yet. Click, type, or navigate in the target tab.
            </p>
          ) : (
            <ol id={`${id}-steps-list`} className="flex max-h-40 flex-col gap-1 overflow-y-auto">
              {demo.steps.map((step, index) => (
                <li
                  id={`${id}-step-${index}`}
                  key={step.id || `${index}-${step.kind}`}
                  className="flex items-center gap-2 rounded bg-zinc-900/80 px-2 py-1 text-[11px] ring-1 ring-zinc-800/80"
                >
                  <span className="inline-flex size-4 shrink-0 items-center justify-center rounded-full bg-zinc-800 text-[10px] tabular-nums text-zinc-300">
                    {index + 1}
                  </span>
                  <span className="shrink-0 text-[10px] font-medium text-zinc-400">
                    {stepKindLabel(step.kind)}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-zinc-200" title={stepSummary(step)}>
                    {stepSummary(step)}
                  </span>
                  <IconButton
                    id={`${id}-step-${index}-remove`}
                    label={`Remove step ${index + 1}`}
                    className="size-5 shrink-0 text-zinc-500 hover:bg-red-950/60 hover:text-red-400"
                    disabled={busy !== null || removingIndex === index}
                    onClick={() => void handleRemoveStep(index)}
                  >
                    <X className="size-3" aria-hidden />
                  </IconButton>
                </li>
              ))}
            </ol>
          )}
        </div>
      ) : null}

      {confirmOpen ? (
        <div id={`${id}-distill-confirm`} className="flex flex-col gap-2 rounded-md bg-zinc-950/90 p-2.5 ring-1 ring-zinc-800">
          <p id={`${id}-distill-heading`} className="text-[11px] font-semibold text-zinc-200">
            Save demonstration artifacts
          </p>
          <div id={`${id}-distill-options`} className="flex flex-col gap-1.5 text-[11px] text-zinc-300">
            <label htmlFor={`${id}-opt-skill`} className="flex cursor-pointer items-center gap-2">
              <input
                id={`${id}-opt-skill`}
                type="checkbox"
                checked={saveSkill}
                onChange={(event) => setSaveSkill(event.target.checked)}
                className="size-3.5 rounded border-zinc-700 bg-zinc-900 text-sky-500 focus:ring-sky-500"
              />
              <span>Save reusable Skill to Memory</span>
            </label>
            <label htmlFor={`${id}-opt-gold`} className="flex cursor-pointer items-center gap-2">
              <input
                id={`${id}-opt-gold`}
                type="checkbox"
                checked={saveGoldTrajectory}
                onChange={(event) => setSaveGoldTrajectory(event.target.checked)}
                className="size-3.5 rounded border-zinc-700 bg-zinc-900 text-sky-500 focus:ring-sky-500"
              />
              <span>Save Gold Trajectory for fine-tuning</span>
            </label>
            <label htmlFor={`${id}-opt-flow`} className="flex cursor-pointer items-center gap-2">
              <input
                id={`${id}-opt-flow`}
                type="checkbox"
                checked={saveFlow}
                onChange={(event) => setSaveFlow(event.target.checked)}
                className="size-3.5 rounded border-zinc-700 bg-zinc-900 text-sky-500 focus:ring-sky-500"
              />
              <span>Save deterministic Flow</span>
            </label>
          </div>
          <div id={`${id}-distill-actions`} className="flex items-center justify-end gap-1.5 pt-1">
            <Button
              id={`${id}-distill-back`}
              size="xs"
              variant="ghost"
              disabled={busy !== null}
              onClick={() => setConfirmOpen(false)}
            >
              Keep recording
            </Button>
            <Button
              id={`${id}-distill-submit`}
              size="xs"
              variant="primary"
              disabled={busy !== null || (!saveSkill && !saveGoldTrajectory && !saveFlow)}
              className={cn(busy === "stop" && "opacity-75")}
              onClick={() => void handleConfirmStop()}
            >
              <Check id={`${id}-distill-submit-icon`} className="size-3" aria-hidden />
              {busy === "stop" ? "Distilling…" : "Distill & Save"}
            </Button>
          </div>
        </div>
      ) : null}
    </section>
  );
}
