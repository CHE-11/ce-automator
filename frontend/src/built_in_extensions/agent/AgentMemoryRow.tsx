import { useState } from "react";
import { Check, Pencil, Pin, PinOff, Trash2, X } from "lucide-react";
import type { AgentMemoryCategory, AgentMemoryItem } from "@type/browser";
import { IconButton } from "@/components/IconButton";
import { Toggle } from "@/components/Toggle";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";

const CATEGORIES: { value: AgentMemoryCategory; label: string }[] = [
  { value: "", label: "General" },
  { value: "preference", label: "Preference" },
  { value: "procedure", label: "Procedure" },
  { value: "fact", label: "Fact" },
  { value: "correction", label: "Correction" },
  { value: "skill", label: "Skill" },
];

const CATEGORY_BADGE: Record<AgentMemoryCategory, string> = {
  "": "bg-zinc-800 text-zinc-300 ring-zinc-700",
  preference: "bg-violet-500/10 text-violet-300 ring-violet-500/30",
  procedure: "bg-sky-500/10 text-sky-300 ring-sky-500/30",
  fact: "bg-zinc-800 text-zinc-300 ring-zinc-700",
  correction: "bg-amber-500/10 text-amber-300 ring-amber-500/30",
  skill: "bg-emerald-500/10 text-emerald-300 ring-emerald-500/30",
};

type Props = {
  item: AgentMemoryItem;
  onSave: (item: AgentMemoryItem) => Promise<boolean>;
  onPin: () => void;
  onToggleDisabled?: () => void;
  onDelete: () => void;
};

function categoryLabel(category: string) {
  return CATEGORIES.find((item) => item.value === category)?.label ?? "General";
}

/** One note, with pin, enable/disable, edit and forget. */
export function AgentMemoryRow({ item, onSave, onPin, onToggleDisabled, onDelete }: Props) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(item.text);
  const [site, setSite] = useState(item.site);
  const [category, setCategory] = useState<AgentMemoryCategory>(item.category ?? "");
  const [trigger, setTrigger] = useState(item.trigger ?? "");
  const id = `agent-memory-item-${item.id}`;
  const expired = item.expires > 0 && item.expires <= Date.now();
  const successCount = item.successCount ?? 0;
  const failCount = item.failCount ?? 0;
  const totalOutcomes = successCount + failCount;
  const winRate = totalOutcomes > 0 ? Math.round((successCount / totalOutcomes) * 100) : null;

  if (editing) {
    return (
      <li id={id} className="flex flex-col gap-1.5 rounded-md bg-zinc-900 p-2 ring-1 ring-sky-800">
        <textarea id={`${id}-text`} className={cn(inputClassName, "min-h-14 resize-none text-xs")} value={text} autoFocus onChange={(event) => setText(event.target.value)} />
        <input
          id={`${id}-trigger`}
          className={cn(inputClassName, "h-7 py-1 text-xs")}
          placeholder="Trigger keywords (comma-separated, optional)"
          value={trigger}
          onChange={(event) => setTrigger(event.target.value)}
        />
        <div id={`${id}-edit-row`} className="flex flex-wrap gap-1.5">
          <input id={`${id}-site`} className={cn(inputClassName, "h-7 min-w-[8rem] flex-1 py-1 text-xs")} placeholder="Site, or blank for everywhere" value={site} onChange={(event) => setSite(event.target.value)} />
          <select
            id={`${id}-category`}
            className={cn(inputClassName, "h-7 w-28 py-1 text-xs")}
            value={category}
            onChange={(event) => setCategory(event.target.value as AgentMemoryCategory)}
          >
            {CATEGORIES.map((choice) => (
              <option id={`${id}-category-${choice.value || "general"}`} key={choice.value || "general"} value={choice.value}>
                {choice.label}
              </option>
            ))}
          </select>
          <IconButton id={`${id}-cancel`} label="Cancel" className="size-7" onClick={() => setEditing(false)}>
            <X id={`${id}-cancel-icon`} aria-hidden />
          </IconButton>
          <IconButton
            id={`${id}-save`}
            label="Save"
            className="size-7"
            disabled={!text.trim()}
            onClick={() =>
              void onSave({ ...item, text, site, category, trigger: trigger.trim() }).then((saved) => saved && setEditing(false))
            }
          >
            <Check id={`${id}-save-icon`} aria-hidden />
          </IconButton>
        </div>
      </li>
    );
  }

  return (
    <li id={id} className={cn("group flex items-start gap-1.5 rounded-md bg-zinc-900/70 p-2 ring-1 ring-zinc-800", (expired || item.disabled) && "opacity-55")}>
      <div id={`${id}-body`} className="min-w-0 flex-1">
        <div id={`${id}-badges`} className="mb-1 flex flex-wrap items-center gap-1">
          <span
            id={`${id}-category-badge`}
            className={cn("inline-flex items-center rounded px-1.5 py-0.5 text-[10px] font-medium ring-1", CATEGORY_BADGE[item.category ?? ""])}
          >
            {categoryLabel(item.category ?? "")}
          </span>
          {item.source ? (
            <span id={`${id}-source-badge`} className="inline-flex items-center rounded bg-zinc-800/80 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-700/80">
              {item.source}
            </span>
          ) : null}
          {winRate !== null ? (
            <span
              id={`${id}-winrate-badge`}
              title={`${successCount} succeeded / ${failCount} failed`}
              className={cn(
                "inline-flex items-center rounded px-1.5 py-0.5 text-[10px] tabular-nums ring-1",
                winRate >= 70
                  ? "bg-emerald-500/10 text-emerald-300 ring-emerald-500/30"
                  : winRate >= 40
                    ? "bg-amber-500/10 text-amber-300 ring-amber-500/30"
                    : "bg-red-500/10 text-red-300 ring-red-500/30",
              )}
            >
              {winRate}% win ({successCount}/{totalOutcomes})
            </span>
          ) : null}
          {item.disabled ? (
            <span id={`${id}-disabled-badge`} className="inline-flex items-center rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-500 ring-1 ring-zinc-700">
              Disabled
            </span>
          ) : null}
        </div>
        <p id={`${id}-text`} className="whitespace-pre-wrap break-words text-xs text-zinc-100">
          {item.text}
        </p>
        {item.trigger ? (
          <p id={`${id}-trigger-line`} className="mt-0.5 truncate text-[10px] text-sky-400/80">
            Triggers: {item.trigger}
          </p>
        ) : null}
        <p id={`${id}-meta`} className="mt-0.5 text-[10px] text-zinc-500">
          {[
            item.site || "Everywhere",
            item.pinned ? "Pinned" : null,
            item.used > 0 ? `Used ${item.used}×` : null,
            expired ? "Expired" : item.expires > 0 ? "Expires" : null,
            new Date(item.created).toLocaleDateString(),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
        {item.sourceUrl ? (
          <p id={`${id}-source`} className="mt-0.5 truncate text-[10px] text-zinc-600" title={item.sourceUrl}>
            From {item.sourceUrl}
          </p>
        ) : null}
      </div>
      <div id={`${id}-actions`} className="flex shrink-0 items-center gap-1 opacity-75 group-hover:opacity-100">
        <Toggle
          id={`${id}-enabled-toggle`}
          size="sm"
          checked={!item.disabled}
          aria-label={item.disabled ? "Enable note" : "Disable note"}
          title={item.disabled ? "Enable note" : "Disable note"}
          onChange={() => {
            if (onToggleDisabled) {
              onToggleDisabled();
            } else {
              void onSave({ ...item, disabled: !item.disabled });
            }
          }}
        />
        <IconButton id={`${id}-pin`} label={item.pinned ? "Unpin" : "Pin: show in every run"} className="size-6" active={item.pinned} onClick={onPin}>
          {item.pinned ? <PinOff id={`${id}-pin-icon`} aria-hidden /> : <Pin id={`${id}-pin-icon`} aria-hidden />}
        </IconButton>
        <IconButton
          id={`${id}-edit`}
          label="Edit"
          className="size-6"
          onClick={() => {
            setText(item.text);
            setSite(item.site);
            setCategory(item.category ?? "");
            setTrigger(item.trigger ?? "");
            setEditing(true);
          }}
        >
          <Pencil id={`${id}-edit-icon`} aria-hidden />
        </IconButton>
        <IconButton id={`${id}-delete`} label="Forget" className="size-6" onClick={onDelete}>
          <Trash2 id={`${id}-delete-icon`} aria-hidden />
        </IconButton>
      </div>
    </li>
  );
}
