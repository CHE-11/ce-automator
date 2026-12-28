import { useState } from "react";
import { MessageSquarePlus, ThumbsDown, ThumbsUp } from "lucide-react";
import type { StepFeedback } from "@type/browser";
import { Button } from "@/components/Button";
import { ContextMenuItem, ContextMenuSeparator } from "@/components/ContextMenu";
import { Dialog } from "@/components/Dialog";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";

type Props = {
  id: string;
  feedback?: StepFeedback | null;
  onRate: (rating: number, note: string, saveCorrection: boolean) => void;
  onClose: () => void;
};

export function AgentStepFeedback({
  id, feedback, onRate, onClose, onCorrect,
}: Props & { onCorrect: (rating: 1 | -1) => void }) {
  const rating = feedback?.rating ?? 0;
  const note = feedback?.note ?? "";

  const vote = (value: 1 | -1) => {
    const next = rating === value ? 0 : value;
    onRate(next, note, false);
    if (next === -1 && !note.trim()) {
      onCorrect(-1);
    } else {
      onClose();
    }
  };

  return (
    <>
      <ContextMenuSeparator id={`${id}-separator`} />
      <ContextMenuItem
        id={`${id}-up`}
        icon={<ThumbsUp />}
        label={rating === 1 ? "Remove thumbs up" : "Thumbs up"}
        labelClassName={rating === 1 ? "text-emerald-400" : undefined}
        onClick={() => vote(1)}
      />
      <ContextMenuItem
        id={`${id}-down`}
        icon={<ThumbsDown />}
        label={rating === -1 ? "Remove thumbs down" : "Thumbs down"}
        labelClassName={rating === -1 ? "text-red-400" : undefined}
        onClick={() => vote(-1)}
      />
      <ContextMenuItem
        id={`${id}-correct`}
        icon={<MessageSquarePlus />}
        label={note.trim() ? "Edit correction…" : "Correct…"}
        onClick={() => onCorrect(rating === 1 ? 1 : -1)}
      />
    </>
  );
}

export function AgentStepCorrection({
  id, feedback, rating, onRate, onClose,
}: Props & { rating: 1 | -1 }) {
  const [note, setNote] = useState(feedback?.note ?? "");
  const [saveCorrection, setSaveCorrection] = useState(false);

  const submit = () => {
    if (!note.trim()) return;
    onRate(rating, note.trim(), saveCorrection);
    onClose();
  };

  return (
    <Dialog id={id} title="Correct this step" open onClose={onClose} panelClassName="max-w-sm">
      <div id={`${id}-form`} data-agent-popover className="flex flex-col gap-3">
        <textarea
          id={`${id}-note`}
          rows={3}
          autoFocus
          aria-label="Correction note"
          className={cn(inputClassName, "min-h-12 resize-none text-xs")}
          placeholder="What should the agent do instead?"
          value={note}
          onChange={(event) => setNote(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              submit();
            }
          }}
        />
        <label id={`${id}-skill`} className="flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-300">
          <input
            id={`${id}-skill-input`}
            type="checkbox"
            className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
            checked={saveCorrection}
            onChange={(event) => setSaveCorrection(event.target.checked)}
          />
          Also save as site correction skill
        </label>
        <div id={`${id}-actions`} className="flex justify-end gap-1">
          <Button id={`${id}-cancel`} size="xs" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id={`${id}-save`} size="xs" variant="primary" disabled={!note.trim()} onClick={submit}>
            Save
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
