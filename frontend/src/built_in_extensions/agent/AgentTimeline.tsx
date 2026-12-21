import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import {
  AlertTriangle,
  Brain,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  Copy,
  Database,
  Download,
  Eye,
  EyeOff,
  GitFork,
  MessagesSquare,
  MousePointerClick,
  Pencil,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldAlert,
  ShieldCheck,
  SkipForward,
  Star,
  Table2,
  User,
  Workflow,
  Wrench,
  X,
} from "lucide-react";
import type { AgentRun, AgentStep, AgentStepKind, ForkOptions } from "@type/browser";
import { Button } from "@/components/Button";
import { ContextMenu, ContextMenuItem, ContextMenuSeparator } from "@/components/ContextMenu";
import { Markdown } from "@/components/Markdown";
import { AgentScriptActions } from "./AgentScriptActions";
import { chooseSavePath, copyText, writeTextFile } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useModelCatalog } from "@/lib/use-model-prices";
import { chatFileName, formatWholeChat } from "./agent-chat-export";
import { AGENT_TIMELINE_FILTERS, type AgentTimelineFilter } from "./agent-timeline-filter";
import { formatClock, inputClassName } from "./agent-styles";
import { AgentArtifactCard, extractInlineArtifact } from "./AgentArtifactCard";
import { LongMessage } from "./AgentError";
import { AgentStepFeedback } from "./AgentStepFeedback";

const ICONS: Record<AgentStepKind, typeof Brain> = {
  think: Brain,
  action: MousePointerClick,
  tool: Wrench,
  approved: ShieldCheck,
  blocked: ShieldAlert,
  error: AlertTriangle,
  user: User,
  answer: CheckCircle2,
};

const TONES: Record<AgentStepKind, string> = {
  think: "text-zinc-400",
  action: "text-sky-400",
  tool: "text-teal-400",
  approved: "text-fuchsia-300",
  blocked: "text-amber-400",
  error: "text-red-400",
  user: "text-violet-300",
  answer: "text-emerald-400",
};

/** Action lists open by default, counted from the newest. Messages stay shown until the user hides them. */
const OPEN_GROUPS = 4;

type Indexed = { step: AgentStep; index: number };
type Group = { head: Indexed | null; items: Indexed[] };
type MenuState = { x: number; y: number; index: number; text: string };

function groupSteps(steps: AgentStep[]) {
  const groups: Group[] = [];
  steps.forEach((step, index) => {
    const entry = { step, index };
    if (step.kind === "think" || step.kind === "user" || step.kind === "answer" || groups.length === 0) {
      const head = step.kind === "think" || step.kind === "user" || step.kind === "answer" ? entry : null;
      groups.push({ head, items: head ? [] : [entry] });
      return;
    }
    groups[groups.length - 1].items.push(entry);
  });
  return groups;
}

function matches(filter: AgentTimelineFilter, kind: AgentStepKind) {
  if (filter === "chat") {
    return kind === "user" || kind === "think" || kind === "answer";
  }
  if (filter === "actions") {
    return kind === "action" || kind === "tool" || kind === "approved";
  }
  if (filter === "problems") {
    return kind === "error" || kind === "blocked";
  }
  return true;
}

function errorOf(reason: unknown) {
  return typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Something went wrong.";
}

/** Short messages stay fully visible; only longer ones get a collapse control. */
function isLongMessage(text: string) {
  const value = text.trim();
  return value.length > 220 || value.split("\n").length > 4;
}

type FoldAll = { open: boolean; key: number };
type ForkTabMode = NonNullable<ForkOptions["tabMode"]>;
type ForkDraft = { index: number; promptOverride: string; model: string; tabMode: ForkTabMode };

type Props = {
  id: string;
  run: AgentRun;
  steps: AgentStep[];
  filter?: AgentTimelineFilter;
  /** Bumps when Expand all / Collapse all is pressed. */
  foldAll?: FoldAll | null;
  /** What the model is writing now, while the run works. */
  streaming?: { text: string; thinking: string } | null;
  /** Recovery actions for failed or blocked steps. */
  onCockpit?: (action: "retry" | "skip") => void;
  onSaveFlow?: () => void;
  onNotice?: (text: string) => void;
  /** Replaces this user message and drops the chat after it. Index is into `steps`. */
  onEdit?: (index: number, text: string) => void;
  onFilter?: (filter: AgentTimelineFilter) => void;
  onRerun?: (goal: string) => void;
  onRateStep?: (stepIndex: number, rating: number, note: string, saveCorrection: boolean) => void;
  onToggleGold?: (gold: boolean) => void;
  onPromotePlaybook?: (stepIndices?: number[]) => void;
  onForkStep?: (stepIndex: number, options: ForkOptions) => void;
  onOpenTraining?: () => void;
};

/** The run's chat: user and agent messages stay visible, and each one can be hidden or shown. Actions under an agent message fold separately. */
export function AgentTimeline({
  id,
  run,
  steps,
  filter = "all",
  foldAll = null,
  streaming,
  onCockpit,
  onSaveFlow,
  onNotice,
  onEdit,
  onFilter,
  onRerun,
  onRateStep,
  onToggleGold,
  onPromotePlaybook,
  onForkStep,
  onOpenTraining,
}: Props) {
  const end = useRef<HTMLDivElement | null>(null);
  const [toggled, setToggled] = useState<Record<number, boolean>>({});
  const [messagesOpen, setMessagesOpen] = useState<Record<number, boolean>>({});
  const [inlineArtifactsOpen, setInlineArtifactsOpen] = useState<Record<number, boolean>>({});
  const [zoomed, setZoomed] = useState<number | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [editing, setEditing] = useState<{ index: number; text: string } | null>(null);
  const [forking, setForking] = useState<ForkDraft | null>(null);
  const [toolbarOpen, setToolbarOpen] = useState(true);
  const [searchQuery, setSearchQuery] = useState("");
  const [localFilter, setLocalFilter] = useState<AgentTimelineFilter>(filter);
  const { models } = useModelCatalog();
  const stepCount = steps.length;

  useEffect(() => {
    setLocalFilter(filter);
  }, [filter]);

  useEffect(() => {
    setSearchQuery("");
    setInlineArtifactsOpen({});
    setForking(null);
  }, [run.id]);

  const activeFilter = onFilter ? filter : localFilter;
  const selectFilter = (next: AgentTimelineFilter) => {
    setLocalFilter(next);
    onFilter?.(next);
  };

  useEffect(() => {
    setEditing(null);
  }, [stepCount]);
  const groups = groupSteps(steps);
  const live = streaming && (streaming.text || streaming.thinking) ? streaming : null;

  useEffect(() => {
    const scroller = end.current?.closest("#agent-panel-body, #agent-page-body");
    if (!scroller) {
      return;
    }
    const nearBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 200;
    if (nearBottom) {
      end.current?.scrollIntoView({ block: "end" });
    }
  }, [steps.length, live?.text, live?.thinking]);

  useEffect(() => {
    if (!foldAll) {
      return;
    }
    const nextMessages: Record<number, boolean> = {};
    const nextActions: Record<number, boolean> = {};
    for (const group of groups) {
      const key = group.head?.index ?? group.items[0]?.index;
      if (key === undefined) {
        continue;
      }
      if (group.head) {
        nextMessages[group.head.index] = foldAll.open;
      }
      nextActions[key] = foldAll.open;
    }
    setMessagesOpen(nextMessages);
    setToggled(nextActions);
  }, [foldAll?.key, foldAll?.open]);

  const openMenu = (event: ReactMouseEvent, index: number, text: string) => {
    if (!text.trim() && !steps[index]?.artifact && !onForkStep) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    setMenu({ x: event.clientX, y: event.clientY, index, text });
  };

  const closeMenu = () => setMenu(null);

  const openForkForm = (index: number) => {
    setForking({
      index,
      promptOverride: "",
      model: "",
      tabMode: "new_tab_at_url",
    });
  };

  const submitFork = () => {
    if (!forking || !onForkStep) {
      return;
    }
    const options: ForkOptions = {
      promptOverride: forking.promptOverride.trim() || null,
      model: forking.model.trim() || null,
      tabMode: forking.tabMode,
    };
    onForkStep(forking.index, options);
    setForking(null);
  };

  const forkForm = (index: number, step: AgentStep) => {
    if (!onForkStep || forking?.index !== index) {
      return null;
    }
    return (
      <form
        id={`${id}-${index}-fork-form`}
        className="mt-1.5 flex w-full flex-col gap-2 rounded-md border border-sky-800/60 bg-zinc-950/90 p-2 text-xs ring-1 ring-sky-900/40"
        onSubmit={(event) => {
          event.preventDefault();
          submitFork();
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setForking(null);
          }
        }}
      >
        <div className="flex items-center justify-between gap-2 text-[11px] font-medium text-sky-300">
          <span className="inline-flex items-center gap-1">
            <GitFork className="size-3 shrink-0" aria-hidden />
            Fork from step #{index}
          </span>
          {step.url ? (
            <span className="max-w-44 truncate text-[10px] font-normal text-zinc-500" title={step.url}>
              {step.url}
            </span>
          ) : null}
        </div>
        <textarea
          id={`${id}-${index}-fork-prompt`}
          rows={2}
          autoFocus
          className={cn(inputClassName, "min-h-12 resize-none text-xs")}
          placeholder="Optional prompt override (leave blank to reuse goal)…"
          aria-label="Prompt override"
          value={forking.promptOverride}
          onChange={(event) =>
            setForking((previous) => (previous ? { ...previous, promptOverride: event.target.value } : previous))
          }
        />
        <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
          <input
            id={`${id}-${index}-fork-model`}
            type="text"
            list={`${id}-fork-models`}
            className={cn(inputClassName, "h-7 py-1 text-xs")}
            placeholder={run.model ? `Model override (${run.model})` : "Optional model override"}
            aria-label="Model override"
            value={forking.model}
            onChange={(event) =>
              setForking((previous) => (previous ? { ...previous, model: event.target.value } : previous))
            }
          />
          <select
            id={`${id}-${index}-fork-tab-mode`}
            className={cn(inputClassName, "h-7 py-1 text-xs")}
            aria-label="Tab mode"
            value={forking.tabMode}
            onChange={(event) =>
              setForking((previous) =>
                previous ? { ...previous, tabMode: event.target.value as ForkTabMode } : previous,
              )
            }
          >
            <option value="new_tab_at_url">New tab at URL</option>
            <option value="replay_prefix">Replay prefix</option>
            <option value="current_tab">Current tab</option>
          </select>
        </div>
        <div className="flex justify-end gap-1">
          <Button id={`${id}-${index}-fork-cancel`} size="xs" variant="ghost" type="button" onClick={() => setForking(null)}>
            Cancel
          </Button>
          <Button id={`${id}-${index}-fork-submit`} size="xs" variant="primary" type="submit">
            <GitFork className="size-3" aria-hidden />
            Fork
          </Button>
        </div>
      </form>
    );
  };

  const submitEdit = () => {
    if (!editing || !onEdit) {
      return;
    }
    const text = editing.text.trim();
    if (!text) {
      return;
    }
    onEdit(editing.index, text);
    setEditing(null);
  };

  const runAction = (label: string, action: () => Promise<unknown>) => {
    closeMenu();
    void action()
      .then((result) => {
        if (result !== false) {
          onNotice?.(label);
        }
      })
      .catch((reason: unknown) => onNotice?.(errorOf(reason)));
  };

  const saveText = async (title: string, body: string) => {
    const path = await chooseSavePath(chatFileName(title), "Markdown", ["md"]);
    if (!path) {
      return false;
    }
    await writeTextFile(path, body.endsWith("\n") ? body : `${body}\n`);
    return true;
  };

  const row = ({ step, index }: Indexed) => {
    const Icon = ICONS[step.kind] ?? Wrench;
    const errorText = step.kind === "error" && step.detail ? `${step.text}\n${step.detail}` : step.text;
    return (
      <li
        id={`${id}-${index}`}
        key={`${step.at}-${index}`}
        className="group flex gap-2 rounded-md bg-zinc-900/70 p-2 ring-1 ring-zinc-800"
        onContextMenu={(event) => openMenu(event, index, errorText)}
      >
        <Icon id={`${id}-${index}-icon`} className={cn("mt-0.5 size-3.5 shrink-0", TONES[step.kind])} aria-hidden />
        <div id={`${id}-${index}-body`} className="min-w-0 flex-1">
          {step.kind === "error" ? (
            <LongMessage id={`${id}-${index}-text`} text={errorText} className="text-xs text-zinc-100" />
          ) : (
            <>
              <div id={`${id}-${index}-text`} className="whitespace-pre-wrap break-words text-xs text-zinc-100">
                {step.text}
              </div>
              {step.detail ? (
                <div id={`${id}-${index}-detail`} className="mt-0.5 line-clamp-3 whitespace-pre-wrap break-words text-[11px] text-zinc-500">
                  {step.detail}
                </div>
              ) : null}
            </>
          )}
          {step.thumb ? (
            <button
              id={`${id}-${index}-thumb`}
              type="button"
              className="mt-1.5 block overflow-hidden rounded ring-1 ring-zinc-700"
              title={zoomed === index ? "Shrink" : "Enlarge"}
              onClick={() => setZoomed(zoomed === index ? null : index)}
            >
              <img id={`${id}-${index}-thumb-image`} src={step.thumb} alt="Page after this step" className={cn("block", zoomed === index ? "w-full" : "w-36")} />
            </button>
          ) : null}
          {step.artifact ? (
            <AgentArtifactCard id={`${id}-${index}-artifact`} artifact={step.artifact} onNotice={onNotice} />
          ) : null}
          {onCockpit && (step.kind === "error" || step.kind === "blocked") ? (
            <div id={`${id}-${index}-cockpit`} className="mt-1.5 flex gap-1">
              <Button id={`${id}-${index}-retry`} size="xs" variant="outline" onClick={() => onCockpit("retry")}>
                <RefreshCw id={`${id}-${index}-retry-icon`} className="size-3" aria-hidden />
                Retry
              </Button>
              <Button id={`${id}-${index}-skip`} size="xs" variant="ghost" onClick={() => onCockpit("skip")}>
                <SkipForward id={`${id}-${index}-skip-icon`} className="size-3" aria-hidden />
                Skip
              </Button>
            </div>
          ) : null}
          {onRateStep && (step.kind === "action" || step.kind === "tool") ? (
            <div id={`${id}-${index}-feedback-row`} className="mt-1.5 flex items-center gap-2">
              <AgentStepFeedback
                id={`${id}-${index}-feedback`}
                feedback={step.feedback}
                onRate={(rating, note, saveCorrection) => onRateStep(index, rating, note, saveCorrection)}
              />
            </div>
          ) : null}
          {forkForm(index, step)}
        </div>
        <div className="flex shrink-0 flex-col items-end gap-1">
          <time id={`${id}-${index}-time`} className="text-[10px] text-zinc-600">
            {formatClock(step.at)}
          </time>
          {onForkStep ? (
            <button
              id={`${id}-${index}-fork-button`}
              type="button"
              title="Fork from here…"
              aria-label="Fork from here"
              className="rounded p-1 text-zinc-500 opacity-0 transition-opacity hover:bg-zinc-800 hover:text-sky-300 group-hover:opacity-100 focus-visible:opacity-100"
              onClick={() => openForkForm(index)}
            >
              <GitFork id={`${id}-${index}-fork-icon`} className="size-3" aria-hidden />
            </button>
          ) : null}
        </div>
      </li>
    );
  };

  const shown = (index: number) => messagesOpen[index] ?? true;
  const toggleMessage = (index: number) => setMessagesOpen((previous) => ({ ...previous, [index]: !(previous[index] ?? true) }));

  const messageToggle = (index: number, open: boolean) => (
    <button
      id={`${id}-${index}-message`}
      type="button"
      className="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded text-zinc-500 hover:text-zinc-200"
      aria-expanded={open}
      aria-label={open ? "Hide message" : "Show message"}
      title={open ? "Hide message" : "Show message"}
      onClick={() => toggleMessage(index)}
    >
      <ChevronRight id={`${id}-${index}-message-icon`} className={cn("size-3.5 transition-transform", open && "rotate-90")} aria-hidden />
    </button>
  );

  const head = ({ step, index }: Indexed, actionsOpen: boolean, count: number, onToggleActions: () => void) => {
    const long = isLongMessage(step.text);
    const open = long ? shown(index) : true;
    const prior = steps[index - 1];
    const repeatsPrior =
      !!step.text.trim() && !!prior && (prior.kind === "think" || prior.kind === "answer") && prior.text.trim() === step.text.trim();
    if (step.kind === "user" && editing?.index === index) {
      return (
        <form
          id={`${id}-${index}-edit`}
          className="flex flex-col gap-1.5"
          data-agent-edit=""
          onSubmit={(event) => {
            event.preventDefault();
            submitEdit();
          }}
        >
          <textarea
            id={`${id}-${index}-edit-input`}
            className={cn(inputClassName, "min-h-16 resize-none text-xs")}
            value={editing.text}
            autoFocus
            rows={Math.min(8, Math.max(2, editing.text.split("\n").length))}
            aria-label="Edit message"
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => setEditing({ index, text: event.target.value })}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                setEditing(null);
                return;
              }
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                submitEdit();
              }
            }}
          />
          <p id={`${id}-${index}-edit-hint`} className="text-[11px] text-zinc-500">
            Sending replaces this message and removes everything after it.
          </p>
          <div id={`${id}-${index}-edit-actions`} className="flex justify-end gap-1">
            <Button id={`${id}-${index}-edit-cancel`} size="xs" variant="ghost" type="button" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button id={`${id}-${index}-edit-send`} size="xs" variant="primary" type="submit" disabled={!editing.text.trim()}>
              Send
            </Button>
          </div>
        </form>
      );
    }
    if (step.kind === "user") {
      return (
        <div id={`${id}-${index}`} className="flex flex-col gap-1">
          <div className="group flex items-start justify-end gap-1">
            {onForkStep ? (
              <button
                id={`${id}-${index}-fork-button`}
                type="button"
                className="mt-1 rounded p-1 text-zinc-500 opacity-0 transition-opacity hover:bg-zinc-800 hover:text-sky-300 group-hover:opacity-100 focus-visible:opacity-100"
                aria-label="Fork from here"
                title="Fork from here…"
                onClick={() => openForkForm(index)}
              >
                <GitFork id={`${id}-${index}-fork-icon`} className="size-3" aria-hidden />
              </button>
            ) : null}
            {onEdit ? (
              <button
                id={`${id}-${index}-edit-button`}
                type="button"
                className="mt-1 rounded p-1 text-violet-300/80 hover:bg-violet-950/60 hover:text-violet-100"
                aria-label="Edit message"
                title="Edit message"
                onClick={() => setEditing({ index, text: step.text })}
              >
                <Pencil id={`${id}-${index}-edit-icon`} className="size-3" aria-hidden />
              </button>
            ) : null}
            {long ? messageToggle(index, open) : null}
            <div
              id={`${id}-${index}-bubble`}
              className="min-w-0 max-w-[85%] rounded-lg rounded-br-sm bg-violet-950/50 px-2.5 py-1.5 text-xs text-violet-100 ring-1 ring-violet-900/60"
              onContextMenu={(event) => openMenu(event, index, step.text)}
            >
              <div id={`${id}-${index}-text`} className={cn("whitespace-pre-wrap break-words", long && !open && "line-clamp-1")}>
                {step.text}
              </div>
              {open && step.detail ? (
                <div id={`${id}-${index}-detail`} className="mt-1 whitespace-pre-wrap break-words text-[11px] text-violet-300/70">
                  {step.detail}
                </div>
              ) : null}
              {open && step.thumb ? (
                <button
                  id={`${id}-${index}-thumb`}
                  type="button"
                  className="mt-1.5 block overflow-hidden rounded ring-1 ring-violet-800/80"
                  title={zoomed === index ? "Shrink" : "Enlarge"}
                  onClick={() => setZoomed(zoomed === index ? null : index)}
                >
                  <img
                    id={`${id}-${index}-thumb-image`}
                    src={step.thumb}
                    alt="Attached image"
                    className={cn("block", zoomed === index ? "w-full" : "w-28")}
                  />
                </button>
              ) : null}
            </div>
          </div>
          {forkForm(index, step)}
        </div>
      );
    }
    if (step.kind === "answer" && (!step.text.trim() || repeatsPrior)) {
      return (
        <div
          id={`${id}-${index}`}
          className="group flex flex-col gap-1.5"
          onContextMenu={(event) => openMenu(event, index, step.text || "Finished")}
        >
          <div className="flex items-center gap-1.5 text-[11px] text-emerald-400">
            <CheckCircle2 id={`${id}-${index}-icon`} className="size-3.5" aria-hidden />
            <span>Finished</span>
            {onRateStep ? (
              <AgentStepFeedback
                id={`${id}-${index}-feedback`}
                feedback={step.feedback}
                onRate={(rating, note, saveCorrection) => onRateStep(index, rating, note, saveCorrection)}
              />
            ) : null}
            <div className="ml-auto flex items-center gap-1">
              {onForkStep ? (
                <button
                  id={`${id}-${index}-fork-button`}
                  type="button"
                  className="rounded p-0.5 text-zinc-500 opacity-0 transition-opacity hover:bg-zinc-800 hover:text-sky-300 group-hover:opacity-100 focus-visible:opacity-100"
                  aria-label="Fork from here"
                  title="Fork from here…"
                  onClick={() => openForkForm(index)}
                >
                  <GitFork id={`${id}-${index}-fork-icon`} className="size-3" aria-hidden />
                </button>
              ) : null}
              <time id={`${id}-${index}-time`} className="text-[10px] text-zinc-600">
                {formatClock(step.at)}
              </time>
            </div>
          </div>
          {step.artifact ? (
            <AgentArtifactCard id={`${id}-${index}-artifact`} artifact={step.artifact} onNotice={onNotice} />
          ) : null}
          {forkForm(index, step)}
        </div>
      );
    }
    const inlineArtifact = !step.artifact && step.kind === "answer" ? extractInlineArtifact(step.text) : null;
    const inlineOpen = !!inlineArtifactsOpen[index];
    return (
      <div id={`${id}-${index}`} className="group flex gap-1.5">
        {long ? messageToggle(index, open) : null}
        <div id={`${id}-${index}-body`} className="min-w-0 flex-1">
          <div className="flex items-start gap-1">
            <div
              id={`${id}-${index}-bubble`}
              className="min-w-0 flex-1 rounded-lg rounded-bl-sm bg-zinc-900/80 px-2.5 py-1.5 ring-1 ring-zinc-800"
              onContextMenu={(event) => openMenu(event, index, step.text)}
            >
              {open ? (
                <Markdown id={`${id}-${index}-text`} text={step.text} javascriptActions={AgentScriptActions} className="text-xs text-zinc-200" />
              ) : (
                <p id={`${id}-${index}-text`} className="line-clamp-1 whitespace-pre-wrap break-words text-xs text-zinc-400">
                  {step.text}
                </p>
              )}
            </div>
            {onForkStep ? (
              <button
                id={`${id}-${index}-fork-button`}
                type="button"
                className="mt-1 shrink-0 rounded p-1 text-zinc-500 opacity-0 transition-opacity hover:bg-zinc-800 hover:text-sky-300 group-hover:opacity-100 focus-visible:opacity-100"
                aria-label="Fork from here"
                title="Fork from here…"
                onClick={() => openForkForm(index)}
              >
                <GitFork id={`${id}-${index}-fork-icon`} className="size-3" aria-hidden />
              </button>
            ) : null}
          </div>
          {open && step.artifact ? (
            <AgentArtifactCard id={`${id}-${index}-artifact`} artifact={step.artifact} onNotice={onNotice} />
          ) : null}
          {open && inlineArtifact ? (
            <div id={`${id}-${index}-inline-artifact-wrap`} className="mt-1">
              <button
                id={`${id}-${index}-inline-artifact-toggle`}
                type="button"
                aria-expanded={inlineOpen}
                className="inline-flex items-center gap-1 rounded-md bg-zinc-900/70 px-2 py-0.5 text-[11px] text-sky-300 ring-1 ring-zinc-800 hover:bg-zinc-800"
                onClick={() => setInlineArtifactsOpen((prev) => ({ ...prev, [index]: !inlineOpen }))}
              >
                <Table2 className="size-3 shrink-0" aria-hidden />
                <span>
                  {inlineOpen
                    ? "Hide interactive table"
                    : `Preview interactive table (${inlineArtifact.totalRows ?? inlineArtifact.rowsPreview?.length ?? 0} rows)`}
                </span>
                <ChevronRight className={cn("size-3 transition-transform", inlineOpen && "rotate-90")} aria-hidden />
              </button>
              {inlineOpen ? (
                <AgentArtifactCard id={`${id}-${index}-inline-artifact`} artifact={inlineArtifact} compact onNotice={onNotice} />
              ) : null}
            </div>
          ) : null}
          {step.kind === "answer" ? (
            <div id={`${id}-${index}-status`} className="mt-1 flex items-center gap-1.5 text-[11px] text-emerald-400">
              <CheckCircle2 id={`${id}-${index}-icon`} className="size-3.5" aria-hidden />
              <span>Finished</span>
              {onRateStep ? (
                <AgentStepFeedback
                  id={`${id}-${index}-feedback`}
                  feedback={step.feedback}
                  onRate={(rating, note, saveCorrection) => onRateStep(index, rating, note, saveCorrection)}
                />
              ) : null}
              <time id={`${id}-${index}-time`} className="ml-auto text-[10px] text-zinc-600">
                {formatClock(step.at)}
              </time>
            </div>
          ) : onRateStep && step.kind === "think" ? (
            <div id={`${id}-${index}-feedback-row`} className="mt-1 flex items-center gap-2">
              <AgentStepFeedback
                id={`${id}-${index}-feedback`}
                feedback={step.feedback}
                onRate={(rating, note, saveCorrection) => onRateStep(index, rating, note, saveCorrection)}
              />
            </div>
          ) : null}
          {open && count > 0 ? (
            <button
              id={`${id}-${index}-toggle`}
              type="button"
              className="mt-1 flex items-center gap-1 text-[10px] text-zinc-500 hover:text-zinc-300"
              aria-expanded={actionsOpen}
              aria-label={actionsOpen ? "Hide actions" : `Show ${count} actions`}
              onClick={onToggleActions}
            >
              <ChevronRight id={`${id}-${index}-toggle-icon`} className={cn("size-3 transition-transform", actionsOpen && "rotate-90")} aria-hidden />
              <span id={`${id}-${index}-folded`}>{actionsOpen ? "Hide actions" : `${count} ${count === 1 ? "action" : "actions"}`}</span>
            </button>
          ) : null}
          {!open && count > 0 ? (
            <div id={`${id}-${index}-folded`} className="mt-0.5 text-[10px] text-zinc-500">
              {count} {count === 1 ? "action" : "actions"}
            </div>
          ) : null}
          {forkForm(index, step)}
        </div>
      </div>
    );
  };

  const menuOpen = menu ? shown(menu.index) : true;
  const menuLong = menu ? isLongMessage(menu.text) : false;
  const scrollParentId = id.startsWith("agent-page") ? "agent-page-body" : "agent-panel-body";
  const needle = searchQuery.trim().toLowerCase();
  const isSearching = needle.length > 0;
  const matchingEntries = isSearching
    ? steps
        .map((step, index) => ({ step, index }))
        .filter(({ step }) => matches(activeFilter, step.kind) && (step.text.toLowerCase().includes(needle) || step.detail.toLowerCase().includes(needle)))
    : [];

  return (
    <div id={id} className="flex flex-col gap-2">
      {steps.length > 0 ? (
        <div id={`${id}-toolbar`} className="flex flex-col gap-1.5 rounded-lg bg-zinc-900/60 px-2 py-1.5 ring-1 ring-zinc-800/80">
          {toolbarOpen ? (
            <>
              <div id={`${id}-toolbar-search-row`} className="flex items-center gap-1.5">
                <div className="relative min-w-0 flex-1">
                  <Search className="pointer-events-none absolute left-2 top-1/2 size-3 -translate-y-1/2 text-zinc-500" aria-hidden />
                  <input
                    id={`${id}-search-input`}
                    type="text"
                    className={cn(inputClassName, "h-6.5 py-0.5 pl-6.5 pr-6 text-xs")}
                    placeholder="Search steps…"
                    aria-label="Search timeline steps"
                    value={searchQuery}
                    onChange={(event) => setSearchQuery(event.target.value)}
                  />
                  {searchQuery ? (
                    <button
                      id={`${id}-search-clear`}
                      type="button"
                      aria-label="Clear search"
                      title="Clear search"
                      className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-zinc-500 hover:text-zinc-200"
                      onClick={() => setSearchQuery("")}
                    >
                      <X className="size-3" aria-hidden />
                    </button>
                  ) : null}
                </div>
                {isSearching ? (
                  <span id={`${id}-search-count`} className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-sky-300">
                    {matchingEntries.length} {matchingEntries.length === 1 ? "match" : "matches"}
                  </span>
                ) : null}
                <button
                  id={`${id}-toolbar-collapse`}
                  type="button"
                  aria-expanded={true}
                  aria-label="Collapse transcript toolbar"
                  title="Collapse toolbar"
                  className="inline-flex size-6 shrink-0 items-center justify-center rounded text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                  onClick={() => setToolbarOpen(false)}
                >
                  <ChevronUp className="size-3.5" aria-hidden />
                </button>
              </div>
              <div id={`${id}-toolbar-actions-row`} className="flex flex-wrap items-center justify-between gap-1.5">
                <div id={`${id}-toolbar-filters`} role="tablist" aria-label="Filter timeline steps" className="flex flex-wrap items-center gap-1">
                  {AGENT_TIMELINE_FILTERS.map((item) => (
                    <button
                      id={`${id}-toolbar-filter-${item.value}`}
                      key={item.value}
                      type="button"
                      role="tab"
                      aria-selected={activeFilter === item.value}
                      className={cn(
                        "rounded-full px-2 py-0.5 text-[10px] ring-1 transition-colors",
                        activeFilter === item.value
                          ? "bg-zinc-800 text-sky-300 ring-zinc-600"
                          : "text-zinc-400 ring-zinc-800 hover:text-zinc-100",
                      )}
                      onClick={() => selectFilter(item.value)}
                    >
                      {item.label}
                    </button>
                  ))}
                </div>
                <div id={`${id}-toolbar-actions`} className="flex flex-wrap items-center gap-1">
                  <Button
                    id={`${id}-copy-report`}
                    size="xs"
                    variant="ghost"
                    onClick={() => runAction("Copied report", () => copyText(formatWholeChat(run, steps)))}
                  >
                    <Copy className="size-3" aria-hidden />
                    Copy report
                  </Button>
                  <Button
                    id={`${id}-export-md`}
                    size="xs"
                    variant="ghost"
                    onClick={() => runAction("Exported .md", () => saveText(run.goal, formatWholeChat(run, steps)))}
                  >
                    <Download className="size-3" aria-hidden />
                    Export .md
                  </Button>
                  {onToggleGold ? (
                    <Button
                      id={`${id}-gold`}
                      size="xs"
                      variant={run.gold ? "secondary" : "ghost"}
                      className={run.gold ? "border-amber-600/60 bg-amber-950/40 text-amber-300 hover:bg-amber-950/60" : undefined}
                      aria-pressed={!!run.gold}
                      title={run.gold ? "Unmark gold example" : "Mark run as gold example"}
                      onClick={() => onToggleGold(!run.gold)}
                    >
                      <Star className={cn("size-3", run.gold && "fill-amber-400 text-amber-400")} aria-hidden />
                      Gold
                    </Button>
                  ) : null}
                  {onPromotePlaybook ? (
                    <Button
                      id={`${id}-promote`}
                      size="xs"
                      variant="outline"
                      disabled={steps.length === 0}
                      title="Promote run to reusable playbook"
                      onClick={() => onPromotePlaybook()}
                    >
                      <Workflow className="size-3" aria-hidden />
                      Promote…
                    </Button>
                  ) : null}
                  {onOpenTraining ? (
                    <Button
                      id={`${id}-training`}
                      size="xs"
                      variant="ghost"
                      title="Open Dataset & Training Studio"
                      onClick={onOpenTraining}
                    >
                      <Database className="size-3" aria-hidden />
                      Dataset / Training
                    </Button>
                  ) : null}
                  {onRerun ? (
                    <Button
                      id={`${id}-rerun`}
                      size="xs"
                      variant="outline"
                      disabled={!run.goal.trim()}
                      onClick={() => onRerun(run.goal)}
                    >
                      <RotateCcw className="size-3" aria-hidden />
                      Re-run
                    </Button>
                  ) : null}
                </div>
              </div>
            </>
          ) : (
            <div id={`${id}-toolbar-collapsed`} className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-[11px] text-zinc-400">
                <Search className="size-3 text-zinc-500" aria-hidden />
                <span>Transcript tools</span>
                {activeFilter !== "all" ? (
                  <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300">
                    {AGENT_TIMELINE_FILTERS.find((item) => item.value === activeFilter)?.label ?? activeFilter}
                  </span>
                ) : null}
                {isSearching ? (
                  <span className="rounded-full bg-sky-950/80 px-1.5 py-0.5 text-[10px] tabular-nums text-sky-300">
                    {matchingEntries.length} {matchingEntries.length === 1 ? "match" : "matches"}
                  </span>
                ) : null}
              </div>
              <button
                id={`${id}-toolbar-expand`}
                type="button"
                aria-expanded={false}
                aria-label="Expand transcript toolbar"
                title="Expand toolbar"
                className="inline-flex size-6 shrink-0 items-center justify-center rounded text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                onClick={() => setToolbarOpen(true)}
              >
                <ChevronDown className="size-3.5" aria-hidden />
              </button>
            </div>
          )}
        </div>
      ) : null}

      {isSearching ? (
        matchingEntries.length > 0 ? (
          <ol id={`${id}-search-results`} className="flex flex-col gap-1.5">
            {matchingEntries.map(({ step, index }) =>
              step.kind === "user" || step.kind === "think" || step.kind === "answer" ? (
                <li id={`${id}-search-item-${index}`} key={`${step.at}-${index}`}>
                  {head({ step, index }, false, 0, () => {})}
                </li>
              ) : (
                row({ step, index })
              ),
            )}
          </ol>
        ) : (
          <p id={`${id}-search-empty`} className="rounded-md bg-zinc-900/50 px-3 py-2 text-xs text-zinc-500 ring-1 ring-zinc-800/70">
            No steps match “{searchQuery.trim()}”.
          </p>
        )
      ) : activeFilter === "all" || activeFilter === "chat" ? (
        <ol id={`${id}-groups`} className="flex flex-col gap-3">
          {groups.map((group, groupIndex) => {
            if (activeFilter === "chat" && (!group.head || !matches("chat", group.head.step.kind))) {
              return null;
            }
            const key = group.head?.index ?? group.items[0]?.index ?? groupIndex;
            const fallbackOpen = groupIndex >= groups.length - OPEN_GROUPS;
            const actionsOpen = activeFilter === "chat" ? false : (toggled[key] ?? fallbackOpen);
            const messageOpen = group.head ? shown(group.head.index) : true;
            const actionCount = activeFilter === "chat" ? 0 : group.items.length;
            return (
              <li id={`${id}-group-${key}`} key={key} className="flex flex-col gap-1.5">
                {group.head
                  ? head(group.head, actionsOpen, actionCount, () => setToggled((previous) => ({ ...previous, [key]: !actionsOpen })))
                  : null}
                {activeFilter !== "chat" && group.items.length > 0 && messageOpen && (actionsOpen || !group.head) ? (
                  <ol id={`${id}-group-${key}-items`} className={cn("flex flex-col gap-1.5", group.head?.step.kind === "think" && "ml-5")}>
                    {group.items.map(row)}
                  </ol>
                ) : null}
              </li>
            );
          })}
        </ol>
      ) : (
        <ol id={`${id}-filtered`} className="flex flex-col gap-1.5">
          {steps
            .map((step, index) => ({ step, index }))
            .filter(({ step }) => matches(activeFilter, step.kind))
            .map(row)}
        </ol>
      )}
      {live ? (
        <div id={`${id}-live`} aria-live="polite" className="flex gap-1.5 rounded-md border border-dashed border-zinc-800 p-2">
          <Brain id={`${id}-live-icon`} className="mt-0.5 size-3.5 shrink-0 animate-pulse text-sky-400" aria-hidden />
          <div id={`${id}-live-body`} className="min-w-0 flex-1">
            {live.thinking ? (
              <p id={`${id}-live-thinking`} className="line-clamp-4 whitespace-pre-wrap break-words text-[11px] italic text-zinc-500">
                {live.thinking.slice(-600)}
              </p>
            ) : null}
            {live.text ? <Markdown id={`${id}-live-text`} text={live.text} className="text-xs text-zinc-200" /> : null}
          </div>
        </div>
      ) : null}
      <div id={`${id}-end`} ref={end} aria-hidden className="h-px" />
      {onForkStep ? (
        <datalist id={`${id}-fork-models`}>
          {models.map((model) => (
            <option key={model} value={model} />
          ))}
        </datalist>
      ) : null}

      {menu ? (
        <ContextMenu id={`${id}-menu`} label="Message" x={menu.x} y={menu.y} onClose={closeMenu} scrollParentId={scrollParentId}>
          {onEdit && steps[menu.index]?.kind === "user" ? (
            <ContextMenuItem
              id={`${id}-menu-edit`}
              icon={<Pencil />}
              label="Edit"
              onClick={() => {
                setEditing({ index: menu.index, text: menu.text });
                closeMenu();
              }}
            />
          ) : null}
          <ContextMenuItem
            id={`${id}-menu-copy`}
            icon={<Copy />}
            label="Copy"
            onClick={() => runAction("Copied", () => copyText(menu.text.trim()))}
          />
          <ContextMenuItem
            id={`${id}-menu-save`}
            icon={<Download />}
            label="Save…"
            onClick={() => runAction("Saved", () => saveText(menu.text.slice(0, 40) || run.goal, `${menu.text.trim()}\n`))}
          />
          <ContextMenuItem
            id={`${id}-menu-copy-chat`}
            icon={<MessagesSquare />}
            label="Copy whole chat"
            onClick={() => runAction("Copied chat", () => copyText(formatWholeChat(run, steps)))}
          />
          <ContextMenuItem
            id={`${id}-menu-save-chat`}
            icon={<Download />}
            label="Save whole chat…"
            onClick={() => runAction("Saved chat", () => saveText(run.goal, formatWholeChat(run, steps)))}
          />
          <ContextMenuSeparator id={`${id}-menu-sep-run`} />
          {run.flowSteps > 0 && onSaveFlow ? (
            <ContextMenuItem
              id={`${id}-menu-flow`}
              icon={<Workflow />}
              label={`Save as flow (${run.flowSteps})`}
              onClick={() => {
                closeMenu();
                onSaveFlow();
                onNotice?.("Saved as flow");
              }}
            />
          ) : null}
          {onPromotePlaybook ? (
            <ContextMenuItem
              id={`${id}-menu-promote`}
              icon={<Workflow />}
              label="Promote from here…"
              onClick={() => {
                const fromIndex = menu.index;
                closeMenu();
                onPromotePlaybook(Array.from({ length: Math.max(0, steps.length - fromIndex) }, (_, offset) => fromIndex + offset));
              }}
            />
          ) : null}
          {onForkStep ? (
            <ContextMenuItem
              id={`${id}-menu-fork`}
              icon={<GitFork />}
              label="Fork from here…"
              onClick={() => {
                const targetIndex = menu.index;
                closeMenu();
                openForkForm(targetIndex);
              }}
            />
          ) : null}
          {menuLong ? (
            <>
              <ContextMenuSeparator id={`${id}-menu-sep-view`} />
              <ContextMenuItem
                id={`${id}-menu-toggle`}
                icon={menuOpen ? <EyeOff /> : <Eye />}
                label={menuOpen ? "Hide message" : "Show message"}
                onClick={() => {
                  toggleMessage(menu.index);
                  closeMenu();
                }}
              />
            </>
          ) : null}
        </ContextMenu>
      ) : null}
    </div>
  );
}
