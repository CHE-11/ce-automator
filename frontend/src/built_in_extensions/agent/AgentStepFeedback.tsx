import { useCallback, useEffect, useRef, useState } from "react";
import { MessageSquarePlus, ThumbsDown, ThumbsUp } from "lucide-react";
import type { StepFeedback } from "@type/browser";
import { Button } from "@/components/Button";
import { cn } from "@/lib/cn";
import { useDismiss } from "@/lib/use-dismiss";
import { inputClassName } from "./agent-styles";

type Props = {
  id: string;
  feedback?: StepFeedback | null;
  canSaveCorrection?: boolean;
  onRate: (rating: number, note: string, saveCorrection: boolean) => void;
};

/** Compact per-step rating and inline correction popover. */
export function AgentStepFeedback({ id, feedback, canSaveCorrection = true, onRate }: Props) {
  const root = useRef<HTMLDivElement | null>(null);
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState(feedback?.note ?? "");
  const [saveCorrection, setSaveCorrection] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(root, open, close);

  useEffect(() => {
    setNote(feedback?.note ?? "");
  }, [feedback?.note]);

  const rating = feedback?.rating ?? 0;
  const hasNote = !!feedback?.note.trim();

  const submitCorrection = () => {
    const trimmed = note.trim();
    if (!trimmed) {
      return;
    }
    onRate(rating === 1 ? 1 : -1, trimmed, canSaveCorrection && saveCorrection);
    setOpen(false);
  };

  return (
    <div id={id} ref={root} className="relative inline-flex items-center gap-1">
      <button
        id={`${id}-up`}
        type="button"
        aria-pressed={rating === 1}
        title={rating === 1 ? "Remove thumbs up" : "Good step"}
        className={cn(
          "inline-flex size-5 items-center justify-center rounded transition-colors",
          rating === 1
            ? "bg-emerald-950/60 text-emerald-400 ring-1 ring-emerald-700/60"
            : "text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200",
        )}
        onClick={() => onRate(rating === 1 ? 0 : 1, feedback?.note ?? "", false)}
      >
        <ThumbsUp id={`${id}-up-icon`} className="size-3" aria-hidden />
      </button>
      <button
        id={`${id}-down`}
        type="button"
        aria-pressed={rating === -1}
        title={rating === -1 ? "Remove thumbs down" : "Bad step"}
        className={cn(
          "inline-flex size-5 items-center justify-center rounded transition-colors",
          rating === -1
            ? "bg-red-950/60 text-red-400 ring-1 ring-red-800/60"
            : "text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200",
        )}
        onClick={() => {
          const next = rating === -1 ? 0 : -1;
          onRate(next, feedback?.note ?? "", false);
          if (next === -1 && !hasNote) {
            setOpen(true);
          }
        }}
      >
        <ThumbsDown id={`${id}-down-icon`} className="size-3" aria-hidden />
      </button>
      <button
        id={`${id}-correct`}
        type="button"
        aria-expanded={open}
        title={hasNote ? `Correction: ${feedback?.note}` : "Add correction note"}
        className={cn(
          "inline-flex h-5 items-center gap-1 rounded px-1.5 text-[10px] transition-colors",
          hasNote || open
            ? "bg-sky-950/50 text-sky-300 ring-1 ring-sky-700/60"
            : "text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200",
        )}
        onClick={() => {
          setNote(feedback?.note ?? "");
          setOpen((value) => !value);
        }}
      >
        <MessageSquarePlus id={`${id}-correct-icon`} className="size-3 shrink-0" aria-hidden />
        <span>{hasNote ? "Note" : "Correct"}</span>
      </button>
      {open ? (
        <div
          id={`${id}-popover`}
          role="dialog"
          aria-label="Step correction"
          data-agent-popover
          className="absolute bottom-full left-0 z-40 mb-1.5 flex w-64 max-w-[calc(100vw-2rem)] flex-col gap-2 rounded-lg bg-zinc-900 p-2.5 shadow-2xl ring-1 ring-zinc-700"
        >
          <div id={`${id}-popover-title`} className="text-[11px] font-semibold text-zinc-100">
            Correct this step
          </div>
          <textarea
            id={`${id}-popover-note`}
            rows={2}
            autoFocus
            className={cn(inputClassName, "min-h-12 resize-none text-xs")}
            placeholder="What should the agent do instead?"
            value={note}
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                setOpen(false);
                return;
              }
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                submitCorrection();
              }
            }}
          />
          {canSaveCorrection ? (
            <label id={`${id}-popover-skill`} className="flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-300">
              <input
                id={`${id}-popover-skill-input`}
                type="checkbox"
                className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                checked={saveCorrection}
                onChange={(event) => setSaveCorrection(event.target.checked)}
              />
              <span>Also save as site correction skill</span>
            </label>
          ) : null}
          <div id={`${id}-popover-actions`} className="flex justify-end gap-1">
            <Button id={`${id}-popover-cancel`} size="xs" variant="ghost" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button id={`${id}-popover-save`} size="xs" variant="primary" disabled={!note.trim()} onClick={submitCorrection}>
              Save
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
