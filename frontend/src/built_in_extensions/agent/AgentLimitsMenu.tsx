import { useCallback, useEffect, useRef, useState } from "react";
import { AI_INPUT_TOKENS, AI_OUTPUT_TOKENS, clampTokenLimit } from "@/lib/ai/token-limits";
import { cn } from "@/lib/cn";
import { useDismiss } from "@/lib/use-dismiss";

type Props = {
  id: string;
  inputTokens: number;
  outputTokens: number;
  onInputTokens: (value: number) => void;
  onOutputTokens: (value: number) => void;
  maxSteps?: number;
  tokenBudget?: number;
  maxCostUsd?: number;
  hardStop?: boolean;
  onMaxSteps?: (value: number) => void;
  onTokenBudget?: (value: number) => void;
  onMaxCostUsd?: (value: number) => void;
  onHardStop?: (value: boolean) => void;
};

function capSummary(maxSteps?: number, tokenBudget?: number, maxCostUsd?: number, hardStop?: boolean) {
  const parts: string[] = [];
  if (maxSteps && maxSteps > 0) {
    parts.push(`${maxSteps}s`);
  }
  if (tokenBudget && tokenBudget > 0) {
    parts.push(tokenBudget >= 1000 ? `${Math.round(tokenBudget / 1000)}k` : `${tokenBudget}`);
  }
  if (maxCostUsd && maxCostUsd > 0) {
    parts.push(`$${maxCostUsd.toFixed(2)}`);
  }
  if (hardStop) {
    parts.push("hard");
  }
  return parts.join(" · ");
}

/** Token limits and run caps for the agent. Opens above the Limits label under the composer. */
export function AgentLimitsMenu({
  id,
  inputTokens,
  outputTokens,
  onInputTokens,
  onOutputTokens,
  maxSteps,
  tokenBudget = 0,
  maxCostUsd = 0,
  hardStop = false,
  onMaxSteps,
  onTokenBudget,
  onMaxCostUsd,
  onHardStop,
}: Props) {
  const root = useRef<HTMLDivElement | null>(null);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(root, open, close);
  const hasRunCaps = !!(onMaxSteps || onTokenBudget || onMaxCostUsd || onHardStop);
  const capsLabel = capSummary(maxSteps, tokenBudget, maxCostUsd, hardStop);

  return (
    <div id={id} ref={root} className="shrink-0">
      <button
        id={`${id}-button`}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        title={capsLabel ? `Token limits & run caps (${capsLabel})` : "Token limits & run caps"}
        className="flex flex-col items-start gap-0 text-left text-[10px] leading-tight text-zinc-500 hover:text-zinc-200"
        onClick={() => setOpen((value) => !value)}
      >
        <span id={`${id}-button-in`}>{`${inputTokens.toLocaleString()} in / ${outputTokens.toLocaleString()} out`}</span>
        {capsLabel ? (
          <span id={`${id}-button-caps`} className={cn("truncate", hardStop ? "text-amber-300/90" : "text-sky-400/90")}>
            {capsLabel}
          </span>
        ) : null}
      </button>
      {open ? (
        <div
          id={`${id}-popover`}
          role="dialog"
          aria-label="Token limits and run caps"
          data-agent-popover
          className="absolute bottom-full left-0 z-40 mb-2 flex w-[min(20rem,100%)] flex-col gap-2 rounded-lg bg-zinc-900 p-2.5 shadow-2xl ring-1 ring-zinc-700"
        >
          <div id={`${id}-title`} className="px-0.5 text-xs font-semibold text-zinc-100">
            Token limits
          </div>
          <div id={`${id}-tokens`} className="grid grid-cols-2 gap-2">
            <TokenField
              id={`${id}-input-tokens`}
              label="Input tokens"
              hint="Prompt size. Older text is shortened to fit."
              value={inputTokens}
              bounds={AI_INPUT_TOKENS}
              onChange={onInputTokens}
            />
            <TokenField
              id={`${id}-output-tokens`}
              label="Output tokens"
              hint="Reply length. On Claude, thinking raises a number under 8192."
              value={outputTokens}
              bounds={AI_OUTPUT_TOKENS}
              onChange={onOutputTokens}
            />
          </div>
          {hasRunCaps ? (
            <div id={`${id}-caps`} className="flex flex-col gap-2 border-t border-zinc-800 pt-2">
              <div id={`${id}-caps-title`} className="px-0.5 text-xs font-semibold text-zinc-100">
                Run caps
              </div>
              <div id={`${id}-caps-grid`} className="grid grid-cols-3 gap-1.5">
                {onMaxSteps ? (
                  <CapNumberField
                    id={`${id}-max-steps`}
                    label="Max steps"
                    hint="Maximum tool actions for the next run."
                    value={maxSteps ?? 0}
                    min={1}
                    max={200}
                    step={1}
                    onChange={onMaxSteps}
                  />
                ) : null}
                {onTokenBudget ? (
                  <CapNumberField
                    id={`${id}-token-budget`}
                    label="Token budget"
                    hint="Stop or ask after this many total tokens (0 = unlimited)."
                    value={tokenBudget}
                    min={0}
                    max={5_000_000}
                    step={1000}
                    onChange={onTokenBudget}
                  />
                ) : null}
                {onMaxCostUsd ? (
                  <CapNumberField
                    id={`${id}-max-cost`}
                    label="Cost cap ($)"
                    hint="Maximum estimated USD spend for the next run (0 = unlimited)."
                    value={maxCostUsd}
                    min={0}
                    max={100}
                    step={0.05}
                    decimals={2}
                    onChange={onMaxCostUsd}
                  />
                ) : null}
              </div>
              {onHardStop ? (
                <label id={`${id}-hard-stop`} className="flex cursor-pointer items-center gap-2 px-0.5 text-[11px] text-zinc-300">
                  <input
                    id={`${id}-hard-stop-input`}
                    type="checkbox"
                    className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                    checked={hardStop}
                    onChange={(event) => onHardStop(event.target.checked)}
                  />
                  <span>Hard stop when cap is reached</span>
                </label>
              ) : null}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function TokenField({
  id,
  label,
  hint,
  value,
  bounds,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  value: number;
  bounds: { min: number; max: number; fallback: number };
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => {
    setDraft(String(value));
  }, [value]);
  const commit = () => {
    const next = clampTokenLimit(Number(draft), bounds);
    setDraft(String(next));
    if (next !== value) {
      onChange(next);
    }
  };
  return (
    <label id={id} className="flex flex-col gap-1" title={hint}>
      <span id={`${id}-label`} className="px-0.5 text-[10px] text-zinc-500">
        {label}
      </span>
      <input
        id={`${id}-input`}
        className={cn("h-7 w-full rounded-md border border-zinc-800 bg-zinc-950 px-1.5 text-right text-[11px] text-zinc-100 outline-none focus:border-sky-500")}
        type="number"
        inputMode="numeric"
        min={bounds.min}
        max={bounds.max}
        step={1}
        aria-label={label}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            event.currentTarget.blur();
          }
        }}
      />
    </label>
  );
}

function CapNumberField({
  id,
  label,
  hint,
  value,
  min,
  max,
  step,
  decimals = 0,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  value: number;
  min: number;
  max: number;
  step: number;
  decimals?: number;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => {
    setDraft(String(value));
  }, [value]);
  const commit = () => {
    const parsed = Number(draft);
    if (!Number.isFinite(parsed)) {
      setDraft(String(value));
      return;
    }
    const clamped = Math.min(max, Math.max(min, parsed));
    const rounded = decimals > 0 ? Number(clamped.toFixed(decimals)) : Math.round(clamped);
    setDraft(String(rounded));
    if (rounded !== value) {
      onChange(rounded);
    }
  };
  return (
    <label id={id} className="flex flex-col gap-1" title={hint}>
      <span id={`${id}-label`} className="truncate px-0.5 text-[10px] text-zinc-500">
        {label}
      </span>
      <input
        id={`${id}-input`}
        className={cn("h-7 w-full rounded-md border border-zinc-800 bg-zinc-950 px-1.5 text-right text-[11px] text-zinc-100 outline-none focus:border-sky-500")}
        type="number"
        inputMode={decimals > 0 ? "decimal" : "numeric"}
        min={min}
        max={max}
        step={step}
        aria-label={label}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            event.currentTarget.blur();
          }
        }}
      />
    </label>
  );
}
