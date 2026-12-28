import { useCallback, useEffect, useState } from "react";
import { Brain, ChevronDown, ChevronRight, Eye, Pin, Plus, RefreshCw, X } from "lucide-react";
import type { AgentMemoryCategory, PromptMemorySelection } from "@type/browser";
import { Button } from "@/components/Button";
import { EmptyState } from "@/components/EmptyState";
import { IconButton } from "@/components/IconButton";
import { agentPreviewPromptContext } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useAgentMemory } from "@/lib/use-agent-memory";
import { AgentError } from "./AgentError";
import { AgentMemoryRow } from "./AgentMemoryRow";
import { inputClassName } from "./agent-styles";

type CategoryFilter = "all" | AgentMemoryCategory;

const FILTER_PILLS: { value: CategoryFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "skill", label: "Skills" },
  { value: "correction", label: "Correction" },
  { value: "procedure", label: "Procedure" },
  { value: "preference", label: "Preference" },
  { value: "fact", label: "Fact" },
  { value: "", label: "General" },
];

type Props = {
  enabled: boolean;
  activeUrl?: string;
  draftGoal?: string;
  onClose: () => void;
};

/** Notes, skills, and corrections the agent keeps across runs, plus Prompt Context Inspector. */
export function AgentMemoryView({ enabled, activeUrl = "", draftGoal = "", onClose }: Props) {
  const memory = useAgentMemory();
  const [query, setQuery] = useState("");
  const [categoryFilter, setCategoryFilter] = useState<CategoryFilter>("all");
  const [text, setText] = useState("");
  const [site, setSite] = useState("");
  const [trigger, setTrigger] = useState("");
  const [pinned, setPinned] = useState(false);
  const [category, setCategory] = useState<AgentMemoryCategory>("");

  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [inspectUrl, setInspectUrl] = useState(activeUrl);
  const [inspectGoal, setInspectGoal] = useState(draftGoal);
  const [preview, setPreview] = useState<PromptMemorySelection | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [showRawPrompt, setShowRawPrompt] = useState(false);

  useEffect(() => {
    setInspectUrl(activeUrl);
  }, [activeUrl]);

  useEffect(() => {
    setInspectGoal(draftGoal);
  }, [draftGoal]);

  const runPreview = useCallback(async (url: string, goal: string) => {
    setPreviewLoading(true);
    setPreviewError(null);
    try {
      const result = await agentPreviewPromptContext(url, goal);
      setPreview(result);
    } catch (reason: unknown) {
      setPreviewError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setPreviewLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!inspectorOpen) {
      return;
    }
    void runPreview(inspectUrl, inspectGoal);
  }, [inspectorOpen, inspectUrl, inspectGoal, memory.items, runPreview]);

  const needle = query.trim().toLowerCase();
  const items = memory.items.filter((item) => {
    const itemCat = item.category ?? "";
    if (categoryFilter !== "all" && itemCat !== categoryFilter) {
      return false;
    }
    if (!needle) {
      return true;
    }
    return (
      item.text.toLowerCase().includes(needle) ||
      item.site.toLowerCase().includes(needle) ||
      itemCat.toLowerCase().includes(needle) ||
      (item.trigger ?? "").toLowerCase().includes(needle)
    );
  });

  const add = () => {
    if (!text.trim()) {
      return;
    }
    void memory
      .add(text.trim(), site.trim(), pinned, category, { trigger: trigger.trim(), source: "user" })
      .then((saved) => {
        if (saved) {
          setText("");
          setSite("");
          setTrigger("");
          setPinned(false);
          setCategory("");
        }
      });
  };

  return (
    <section id="agent-memory" aria-labelledby="agent-memory-title" className="flex min-h-0 flex-1 flex-col">
      <div id="agent-memory-toolbar" className="flex shrink-0 items-center gap-2 px-3 py-2">
        <Brain id="agent-memory-icon" className="size-4 text-sky-400" aria-hidden />
        <h2 id="agent-memory-title" className="text-xs font-semibold">
          Memory and Skills
        </h2>
        <span id="agent-memory-count" className="text-[11px] text-zinc-500">
          {memory.items.length}
        </span>
        <div id="agent-memory-spacer" className="flex-1" />
        <IconButton id="agent-memory-close" label="Back to the task" className="size-7" onClick={onClose}>
          <X id="agent-memory-close-icon" aria-hidden />
        </IconButton>
      </div>
      {!enabled ? (
        <p id="agent-memory-off" className="mx-3 mb-2 rounded-md bg-amber-950/40 px-2 py-1.5 text-[11px] text-amber-200 ring-1 ring-amber-900/60">
          Memory is off in Settings, so runs don't read or add notes.
        </p>
      ) : null}
      <div id="agent-memory-add" className="mx-3 mb-2 flex flex-col gap-1.5 rounded-md bg-zinc-900/70 p-2 ring-1 ring-zinc-800">
        <textarea
          id="agent-memory-add-text"
          className={cn(inputClassName, "min-h-12 resize-none text-xs")}
          placeholder="Something the agent should know, like “I prefer window seats”"
          value={text}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey) {
              event.preventDefault();
              add();
            }
          }}
        />
        <input
          id="agent-memory-add-trigger"
          className={cn(inputClassName, "h-7 py-1 text-xs")}
          placeholder="Trigger keywords (comma-separated, optional)"
          value={trigger}
          onChange={(event) => setTrigger(event.target.value)}
        />
        <div id="agent-memory-add-row" className="flex flex-wrap items-center gap-1.5">
          <input id="agent-memory-add-site" className={cn(inputClassName, "h-7 min-w-[7rem] flex-1 py-1 text-xs")} placeholder="Site (optional)" value={site} onChange={(event) => setSite(event.target.value)} />
          <select
            id="agent-memory-add-category"
            className={cn(inputClassName, "h-7 w-28 py-1 text-xs")}
            value={category}
            onChange={(event) => setCategory(event.target.value as AgentMemoryCategory)}
          >
            <option id="agent-memory-add-category-general" value="">
              General
            </option>
            <option id="agent-memory-add-category-preference" value="preference">
              Preference
            </option>
            <option id="agent-memory-add-category-procedure" value="procedure">
              Procedure
            </option>
            <option id="agent-memory-add-category-fact" value="fact">
              Fact
            </option>
            <option id="agent-memory-add-category-correction" value="correction">
              Correction
            </option>
            <option id="agent-memory-add-category-skill" value="skill">
              Skill
            </option>
          </select>
          <IconButton id="agent-memory-add-pin" label={pinned ? "Pinned: shown in every run" : "Pin: show in every run"} className="size-7" active={pinned} onClick={() => setPinned((value) => !value)}>
            <Pin id="agent-memory-add-pin-icon" aria-hidden />
          </IconButton>
          <Button id="agent-memory-add-save" size="sm" variant="primary" disabled={!text.trim()} onClick={add}>
            <Plus id="agent-memory-add-save-icon" className="size-3.5" aria-hidden />
            Add
          </Button>
        </div>
      </div>
      <div id="agent-memory-inspector" className="mx-3 mb-2 rounded-md bg-zinc-900/60 ring-1 ring-zinc-800">
        <button
          id="agent-memory-inspector-toggle"
          type="button"
          aria-expanded={inspectorOpen}
          className="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left text-xs font-medium text-zinc-200 hover:bg-zinc-900"
          onClick={() => setInspectorOpen((open) => !open)}
        >
          <span className="flex items-center gap-1.5">
            <Eye className="size-3.5 text-sky-400" aria-hidden />
            Prompt Context Inspector
          </span>
          {inspectorOpen ? <ChevronDown className="size-3.5 text-zinc-400" aria-hidden /> : <ChevronRight className="size-3.5 text-zinc-400" aria-hidden />}
        </button>
        {inspectorOpen ? (
          <div id="agent-memory-inspector-body" className="flex flex-col gap-2 border-t border-zinc-800 p-2">
            <div className="flex flex-col gap-1.5 sm:flex-row">
              <input
                id="agent-memory-inspector-url"
                className={cn(inputClassName, "h-7 flex-1 py-1 text-xs")}
                placeholder="Page URL (e.g. https://github.com/...)"
                value={inspectUrl}
                onChange={(event) => setInspectUrl(event.target.value)}
              />
              <input
                id="agent-memory-inspector-goal"
                className={cn(inputClassName, "h-7 flex-1 py-1 text-xs")}
                placeholder="Draft goal to match skills against"
                value={inspectGoal}
                onChange={(event) => setInspectGoal(event.target.value)}
              />
              <Button
                id="agent-memory-inspector-refresh"
                size="xs"
                variant="secondary"
                disabled={previewLoading}
                onClick={() => void runPreview(inspectUrl, inspectGoal)}
              >
                <RefreshCw className={cn("size-3", previewLoading && "animate-spin")} aria-hidden />
                Preview
              </Button>
            </div>
            {previewError ? <AgentError id="agent-memory-inspector-error" text={previewError} /> : null}
            {preview ? (
              <div id="agent-memory-inspector-result" className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between text-[10px] text-zinc-400">
                  <span>
                    {preview.items.length} {preview.items.length === 1 ? "item" : "items"} selected
                  </span>
                  <span className="tabular-nums">
                    {preview.budgetUsed}/{preview.budgetMax} chars
                  </span>
                </div>
                {preview.items.length > 0 ? (
                  <ul id="agent-memory-inspector-items" className="flex max-h-40 flex-col gap-1 overflow-y-auto">
                    {preview.items.map((ref) => (
                      <li key={ref.id} className="rounded bg-zinc-950/70 px-2 py-1 text-[11px] ring-1 ring-zinc-800">
                        <div className="flex items-center justify-between gap-2 text-[10px] text-zinc-400">
                          <span className="truncate font-medium text-sky-300">
                            {ref.category || "general"} · {ref.site || "everywhere"}
                          </span>
                          <span className="shrink-0 tabular-nums text-zinc-500">
                            {ref.reason} ({ref.score.toFixed(1)})
                          </span>
                        </div>
                        <p className="mt-0.5 line-clamp-2 text-zinc-200">{ref.text}</p>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="text-[11px] text-zinc-500">No memories matched this URL and goal.</p>
                )}
                {preview.formatted ? (
                  <div>
                    <button
                      id="agent-memory-inspector-raw-toggle"
                      type="button"
                      className="text-[10px] text-sky-400 hover:underline"
                      onClick={() => setShowRawPrompt((show) => !show)}
                    >
                      {showRawPrompt ? "Hide raw prompt block" : "Show raw prompt block"}
                    </button>
                    {showRawPrompt ? (
                      <pre
                        id="agent-memory-inspector-raw"
                        className="mt-1 max-h-36 overflow-auto whitespace-pre-wrap rounded bg-zinc-950 p-2 font-mono text-[10px] text-zinc-300 ring-1 ring-zinc-800"
                      >
                        {preview.formatted}
                      </pre>
                    ) : null}
                  </div>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : null}
      </div>
      {memory.error ? (
        <div id="agent-memory-error-wrap" className="mx-3 mb-2">
          <AgentError id="agent-memory-error" text={memory.error} alert />
        </div>
      ) : null}
      <div id="agent-memory-filters" role="tablist" aria-label="Filter memory categories" className="mx-3 mb-2 flex flex-wrap items-center gap-1">
        {FILTER_PILLS.map((pill) => {
          const count =
            pill.value === "all"
              ? memory.items.length
              : memory.items.filter((item) => (item.category ?? "") === pill.value).length;
          const active = categoryFilter === pill.value;
          return (
            <button
              id={`agent-memory-filter-${pill.value || "general"}`}
              key={pill.value || "general"}
              type="button"
              role="tab"
              aria-selected={active}
              className={cn(
                "rounded-full px-2 py-0.5 text-[10px] ring-1 transition-colors",
                active ? "bg-zinc-800 text-sky-300 ring-zinc-600" : "text-zinc-400 ring-zinc-800 hover:text-zinc-200",
              )}
              onClick={() => setCategoryFilter(pill.value)}
            >
              {pill.label} ({count})
            </button>
          );
        })}
      </div>
      {memory.items.length > 4 ? (
        <div id="agent-memory-search" className="mx-3 mb-2">
          <input id="agent-memory-search-input" className={cn(inputClassName, "h-7 py-1 text-xs")} placeholder="Search notes, sites, triggers…" value={query} onChange={(event) => setQuery(event.target.value)} />
        </div>
      ) : null}
      <div id="agent-memory-scroll" className="min-h-0 flex-1 overflow-y-auto px-3 pb-3">
        {memory.loaded && memory.items.length === 0 ? (
          <EmptyState id="agent-memory-empty" icon={Brain} title="Nothing remembered yet" hint="The agent keeps notes here when it learns something lasting, and reads them in later runs." />
        ) : items.length === 0 ? (
          <p id="agent-memory-no-matches" className="rounded-md bg-zinc-900/50 px-3 py-2 text-xs text-zinc-500 ring-1 ring-zinc-800/70">
            No matching memories.
          </p>
        ) : (
          <ul id="agent-memory-list" className="flex flex-col gap-1.5">
            {items.map((item) => (
              <AgentMemoryRow
                key={item.id}
                item={item}
                onSave={memory.update}
                onPin={() => void memory.togglePin(item)}
                onToggleDisabled={() => void memory.toggleDisabled(item)}
                onDelete={() => void memory.remove(item.id)}
              />
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
