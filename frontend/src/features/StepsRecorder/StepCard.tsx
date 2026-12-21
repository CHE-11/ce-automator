import { useEffect, useState, type DragEvent } from "react";
import {
  ArrowDown,
  ArrowUp,
  EyeOff,
  GripVertical,
  Keyboard,
  Maximize2,
  MessageSquarePlus,
  Pencil,
  RotateCcw,
  ShieldCheck,
  StickyNote,
  Trash2,
} from "lucide-react";
import type { Step, StepEdit } from "@type/browser";
import { cn } from "@/lib/cn";
import { Button } from "@/components/Button";
import { StepPicture } from "./StepPicture";
import { KIND_ICONS, KIND_LABELS, clock, hasRedactions } from "@/lib/steps-format";

export type StepLayout = "list" | "grid";

type StepCardProps = {
  sessionId: string;
  step: Step;
  number: number;
  color: string;
  layout: StepLayout;
  first: boolean;
  last: boolean;
  dropTarget: boolean;
  onOpen: () => void;
  onEdit: (patch: Partial<StepEdit>) => void;
  onMove: (delta: number) => void;
  onDelete: () => void;
  onInsertComment: (text: string) => Promise<void>;
  onDragStart: (event: DragEvent) => void;
  onDragOver: (event: DragEvent) => void;
  onDrop: (event: DragEvent) => void;
  onDragEnd: () => void;
};

export function StepCard({
  sessionId,
  step,
  number,
  color,
  layout,
  first,
  last,
  dropTarget,
  onOpen,
  onEdit,
  onMove,
  onDelete,
  onInsertComment,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
}: StepCardProps) {
  const [editing, setEditing] = useState(false);
  const [description, setDescription] = useState(step.description);
  const [noteOpen, setNoteOpen] = useState(step.note !== "");
  const [note, setNote] = useState(step.note);
  const [commenting, setCommenting] = useState(false);
  const [comment, setComment] = useState("");
  const [confirming, setConfirming] = useState(false);
  const Icon = KIND_ICONS[step.kind] ?? KIND_ICONS.comment;
  const id = `steps-step-${step.id}`;
  const isComment = step.kind === "comment";

  useEffect(() => {
    if (!editing) setDescription(step.description);
  }, [editing, step.description]);

  useEffect(() => {
    setNote(step.note);
  }, [step.note]);

  useEffect(() => {
    if (!confirming) return;
    const timer = window.setTimeout(() => setConfirming(false), 3000);
    return () => window.clearTimeout(timer);
  }, [confirming]);

  const saveDescription = () => {
    setEditing(false);
    const text = description.trim();
    if (!text || text === step.description) return;
    onEdit({ description: text, edited: true });
  };

  const saveNote = () => {
    if (note !== step.note) onEdit({ note });
    if (!note.trim()) setNoteOpen(false);
  };

  const addComment = async () => {
    if (!comment.trim()) return;
    await onInsertComment(comment);
    setComment("");
    setCommenting(false);
  };

  const picture = step.image ? (
    <button id={`${id}-open`} type="button" aria-label={`Open step ${number}`} className="group/picture relative block w-full overflow-hidden rounded-md ring-1 ring-zinc-800 hover:ring-zinc-600" onClick={onOpen}>
      <StepPicture id={`${id}-picture`} sessionId={sessionId} step={step} size="thumb" color={color} />
      <span id={`${id}-open-hint`} className="absolute right-1.5 bottom-1.5 inline-flex size-6 items-center justify-center rounded bg-black/70 text-zinc-100 opacity-0 transition-opacity group-hover/picture:opacity-100">
        <Maximize2 id={`${id}-open-hint-icon`} className="size-3.5" aria-hidden />
      </span>
    </button>
  ) : null;

  return (
    <li
      id={id}
      className={cn(
        "group relative rounded-lg border bg-zinc-900/50 transition-colors",
        dropTarget ? "border-sky-500" : "border-zinc-800 hover:border-zinc-700",
        isComment && "border-l-4",
        layout === "grid" ? "flex flex-col gap-2 p-2" : "flex gap-3 p-3",
      )}
      style={isComment ? { borderLeftColor: color } : undefined}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      <div id={`${id}-side`} className={cn("flex shrink-0", layout === "grid" ? "items-center gap-2" : "w-8 flex-col items-center gap-1")}>
        <span id={`${id}-number`} className="inline-flex h-7 min-w-7 items-center justify-center rounded-full px-1.5 text-xs font-bold text-white" style={{ background: color }}>
          {number}
        </span>
        <span
          id={`${id}-grip`}
          draggable
          role="button"
          tabIndex={-1}
          aria-label="Drag to reorder"
          className="cursor-grab rounded p-0.5 text-zinc-600 hover:bg-zinc-800 hover:text-zinc-300 active:cursor-grabbing"
          onDragStart={onDragStart}
          onDragEnd={onDragEnd}
        >
          <GripVertical id={`${id}-grip-icon`} className="size-4" aria-hidden />
        </span>
        {layout === "grid" ? (
          <span id={`${id}-kind-grid`} className="ml-auto inline-flex items-center gap-1 text-xs text-zinc-500">
            <Icon id={`${id}-kind-grid-icon`} className="size-3.5" aria-hidden />
            +{clock(step.at)}
          </span>
        ) : null}
      </div>
      {layout === "list" && picture ? (
        <div id={`${id}-thumb`} className="w-56 shrink-0">
          {picture}
        </div>
      ) : null}
      {layout === "grid" ? picture : null}
      <div id={`${id}-body`} className="flex min-w-0 flex-1 flex-col gap-1.5">
        {editing ? (
          <div id={`${id}-description-edit`} className="flex flex-col gap-1.5">
            <textarea
              id={`${id}-description-input`}
              autoFocus
              rows={2}
              value={description}
              aria-label="Step description"
              className="w-full resize-y rounded-md border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-sm text-zinc-100"
              onChange={(event) => setDescription(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.shiftKey) {
                  event.preventDefault();
                  saveDescription();
                } else if (event.key === "Escape") {
                  setEditing(false);
                  setDescription(step.description);
                }
              }}
            />
            <div id={`${id}-description-actions`} className="flex gap-1.5">
              <Button id={`${id}-description-save`} variant="primary" size="xs" onClick={saveDescription}>
                Save
              </Button>
              <Button
                id={`${id}-description-cancel`}
                variant="ghost"
                size="xs"
                onClick={() => {
                  setEditing(false);
                  setDescription(step.description);
                }}
              >
                Cancel
              </Button>
            </div>
          </div>
        ) : (
          <p
            id={`${id}-description`}
            className={cn("cursor-text text-sm text-zinc-100", isComment && "whitespace-pre-wrap", layout === "grid" && "line-clamp-3")}
            title="Double-click to edit"
            onDoubleClick={() => setEditing(true)}
          >
            {step.description}
          </p>
        )}
        {layout === "list" ? (
          <p id={`${id}-meta`} className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-zinc-500">
            <Icon id={`${id}-kind-icon`} className="size-3.5" aria-hidden />
            <span id={`${id}-kind`}>{KIND_LABELS[step.kind]}</span>
            <span id={`${id}-at`} className="tabular-nums">
              · +{clock(step.at)}
            </span>
            {step.app ? <span id={`${id}-app`}>· {step.app}</span> : null}
            {step.window && step.window !== step.app ? (
              <span id={`${id}-window`} className="max-w-72 truncate">
                · {step.window}
              </span>
            ) : null}
            {step.edited ? (
              <span id={`${id}-edited`} className="rounded bg-zinc-800 px-1 text-zinc-400">
                edited
              </span>
            ) : null}
          </p>
        ) : null}
        <div id={`${id}-chips`} className="flex flex-wrap gap-1.5">
          {step.kind === "type" && step.masked ? (
            <span id={`${id}-masked`} className="inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.5 text-xs text-amber-300">
              <EyeOff id={`${id}-masked-icon`} className="size-3" aria-hidden />
              {step.element?.password ? "Password hidden" : "Text hidden"}
            </span>
          ) : null}
          {step.kind === "type" && !step.masked && step.text ? (
            <code id={`${id}-typed`} className="max-w-full truncate rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-xs text-zinc-200">
              {step.text}
            </code>
          ) : null}
          {step.keys && step.kind !== "type" ? (
            <span id={`${id}-keys`} className="inline-flex items-center gap-1 rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-xs text-zinc-200">
              <Keyboard id={`${id}-keys-icon`} className="size-3" aria-hidden />
              {step.keys}
              {step.count > 1 ? ` ×${step.count}` : ""}
            </span>
          ) : null}
          {step.element?.controlType && layout === "list" ? (
            <span id={`${id}-control`} className="rounded bg-zinc-800/70 px-1.5 py-0.5 text-xs text-zinc-400">
              {step.element.controlType}
            </span>
          ) : null}
          {hasRedactions(step.annotations) ? (
            <span id={`${id}-redacted`} className="inline-flex items-center gap-1 rounded bg-emerald-500/10 px-1.5 py-0.5 text-xs text-emerald-300">
              <ShieldCheck id={`${id}-redacted-icon`} className="size-3" aria-hidden />
              Redacted
            </span>
          ) : null}
        </div>
        {noteOpen ? (
          <textarea
            id={`${id}-note`}
            rows={2}
            value={note}
            placeholder="A note for this step. It goes into the export."
            aria-label="Note"
            className="w-full resize-y rounded-md border border-zinc-800 bg-zinc-950/60 px-2 py-1.5 text-xs text-zinc-200 placeholder:text-zinc-600"
            onChange={(event) => setNote(event.target.value)}
            onBlur={saveNote}
          />
        ) : null}
        {commenting ? (
          <div id={`${id}-comment`} className="flex flex-col gap-1.5 rounded-md border border-dashed border-zinc-700 p-2">
            <textarea
              id={`${id}-comment-input`}
              autoFocus
              rows={2}
              value={comment}
              placeholder="A comment that goes after this step"
              aria-label="Comment after this step"
              className="w-full resize-y rounded border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-sm text-zinc-100"
              onChange={(event) => setComment(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) void addComment();
                else if (event.key === "Escape") setCommenting(false);
              }}
            />
            <div id={`${id}-comment-actions`} className="flex gap-1.5">
              <Button id={`${id}-comment-add`} variant="primary" size="xs" disabled={!comment.trim()} onClick={() => void addComment()}>
                Add comment
              </Button>
              <Button id={`${id}-comment-cancel`} variant="ghost" size="xs" onClick={() => setCommenting(false)}>
                Cancel
              </Button>
            </div>
          </div>
        ) : null}
        <div
          id={`${id}-actions`}
          className={cn("mt-auto flex flex-wrap items-center gap-0.5 pt-0.5", confirming ? "opacity-100" : "opacity-60 group-hover:opacity-100 focus-within:opacity-100")}
        >
          <Button id={`${id}-edit`} variant="ghost" size="xs" title="Edit the description" onClick={() => setEditing(true)}>
            <Pencil id={`${id}-edit-icon`} className="size-3" aria-hidden />
            {layout === "list" ? "Edit" : null}
          </Button>
          {step.edited && !isComment ? (
            <Button id={`${id}-reset`} variant="ghost" size="xs" title="Go back to the written description" onClick={() => onEdit({ description: "", edited: false })}>
              <RotateCcw id={`${id}-reset-icon`} className="size-3" aria-hidden />
              {layout === "list" ? "Reset" : null}
            </Button>
          ) : null}
          <Button id={`${id}-note-toggle`} variant="ghost" size="xs" title="Add a note" disabled={noteOpen} onClick={() => setNoteOpen(true)}>
            <StickyNote id={`${id}-note-toggle-icon`} className="size-3" aria-hidden />
            {layout === "list" ? "Note" : null}
          </Button>
          <Button id={`${id}-comment-toggle`} variant="ghost" size="xs" title="Add a comment after this step" onClick={() => setCommenting(true)}>
            <MessageSquarePlus id={`${id}-comment-toggle-icon`} className="size-3" aria-hidden />
            {layout === "list" ? "Comment after" : null}
          </Button>
          <span id={`${id}-actions-gap`} className="flex-1" />
          <Button id={`${id}-up`} variant="ghost" size="xs" aria-label="Move up" disabled={first} onClick={() => onMove(-1)}>
            <ArrowUp id={`${id}-up-icon`} className="size-3" aria-hidden />
          </Button>
          <Button id={`${id}-down`} variant="ghost" size="xs" aria-label="Move down" disabled={last} onClick={() => onMove(1)}>
            <ArrowDown id={`${id}-down-icon`} className="size-3" aria-hidden />
          </Button>
          {confirming ? (
            <Button id={`${id}-delete-confirm`} variant="destructive" size="xs" onClick={onDelete}>
              Delete step
            </Button>
          ) : (
            <Button id={`${id}-delete`} variant="ghost" size="xs" aria-label="Delete step" onClick={() => setConfirming(true)}>
              <Trash2 id={`${id}-delete-icon`} className="size-3" aria-hidden />
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}
