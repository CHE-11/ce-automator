import { AppWindow, Brain, Columns2, ExternalLink, GitCompareArrows, GraduationCap, History, MessageSquare, PanelRight, Settings, Users, Wrench, type LucideIcon } from "lucide-react";
import type { TabInfo } from "@type/browser";
import { activateTab, createTab, navigate } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

const AI_SETTINGS_URL = "ce://agent-ai-settings";
const AGENT_PAGE_URL = "ce://agent";

export type AgentPanelView = "run" | "runs" | "memory" | "tools" | "training" | "diff" | "swarm" | "arena" | "inspector";

/** Opens the AI/Agent settings section, reusing a settings tab in this window. */
export function openAiSettings(tabs: TabInfo[]) {
  const open = tabs.find((tab) => tab.url.split("?")[0] === AI_SETTINGS_URL);
  if (!open) {
    void createTab(AI_SETTINGS_URL);
    return;
  }
  void activateTab(open.id).then(() => navigate(open.id, AI_SETTINGS_URL));
}

/** Opens the full agent chat page on the current chat, reusing an agent tab when possible. */
function openAgentPage(tabs: TabInfo[], runId: number | null) {
  const url = runId != null ? `${AGENT_PAGE_URL}?run=${runId}` : AGENT_PAGE_URL;
  const open = tabs.find((tab) => tab.url === AGENT_PAGE_URL || tab.url.startsWith("ce://agent?") || tab.url.startsWith(`${AGENT_PAGE_URL}?`));
  if (!open) {
    void createTab(url);
    return;
  }
  void activateTab(open.id).then(() => navigate(open.id, url));
}

type Props = {
  tabs: TabInfo[];
  onOpenWindow: () => void;
  view: AgentPanelView;
  runCount: number;
  onView: (view: AgentPanelView) => void;
  /** Hide the history button when the page already shows a task list. */
  hideHistory?: boolean;
  /** Hide the open-page button when already on `ce://agent`. */
  hideOpenPage?: boolean;
  /** Full `ce://agent` page; adds top padding. The side panel keeps padding at 0. */
  page?: boolean;
  /** Opens `ce://agent` on this chat. Null opens a blank composer. */
  runId?: number | null;
  /** Whether the Mission Inspector workbench is currently shown. */
  inspectorOpen?: boolean;
  /** Toggles the Mission Inspector workbench. */
  onToggleInspector?: () => void;
  /** Number of helper runs spawned by the run on show; shows a badge on the Swarm button. */
  helperCount?: number;
};

/** Options bar for the docked panel: view and settings icons. Permissions sit under the composer. */
export function AgentHeader({
  tabs,
  onOpenWindow,
  view,
  runCount,
  onView,
  hideHistory = false,
  hideOpenPage = false,
  page = false,
  runId = null,
  inspectorOpen = false,
  onToggleInspector,
  helperCount = 0,
}: Props) {
  const pick = (next: AgentPanelView) => onView(view === next ? "run" : next);

  return (
    <div id="agent-header" className={cn("shrink-0 border-b border-zinc-800", page ? "pt-5" : "pt-0")}>
      <div id="agent-panel-options" className="@container/panel-tools grid grid-cols-[1fr_auto_1fr] items-center gap-2 px-3 py-1.5">
        <div id="agent-panel-options-start" className="flex items-center gap-1">
          <ToolButton id="agent-panel-open-window" label="New window" icon={AppWindow} iconOnly title="Open Agent in new window" onClick={onOpenWindow} />
          {hideHistory ? null : (
            <ToolButton
              id="agent-panel-history"
              label="History"
              icon={History}
              iconOnly
              active={view === "runs"}
              disabled={runCount === 0}
              title={`Tasks (${runCount})`}
              onClick={() => onView(view === "runs" ? "run" : "runs")}
            />
          )}
        </div>
        <div id="agent-panel-options-center" className="flex min-w-0 flex-wrap items-center justify-center gap-1">
          <ToolButton id="agent-panel-chat" label="Chat" icon={MessageSquare} active={view === "run"} title="Current chat" onClick={() => onView("run")} />
          <ToolButton id="agent-panel-memory" label="Memory and Skills" compactLabel icon={Brain} active={view === "memory"} title="Memory and Skills" onClick={() => pick("memory")} />
          <ToolButton id="agent-panel-tools" label="Tools" icon={Wrench} active={view === "tools"} title="Custom tools" onClick={() => pick("tools")} />
          <ToolButton id="agent-panel-training" label="Training" icon={GraduationCap} active={view === "training"} title="Training Studio" onClick={() => pick("training")} />
          <ToolButton
            id="agent-panel-diff"
            label="Compare"
            icon={GitCompareArrows}
            active={view === "diff"}
            disabled={runCount < 2}
            title={runCount >= 2 ? "Compare runs" : "Compare runs (need at least 2)"}
            onClick={() => {
              if (runCount >= 2) {
                pick("diff");
              }
            }}
          />
          <ToolButton
            id="agent-panel-swarm"
            label="Swarm"
            icon={Users}
            active={view === "swarm"}
            badge={helperCount}
            title={helperCount > 0 ? `Swarm command (${helperCount} helper${helperCount === 1 ? "" : "s"})` : "Swarm command"}
            onClick={() => pick("swarm")}
          />
          <ToolButton id="agent-panel-arena" label="Arena" icon={Columns2} active={view === "arena"} title="Multi-model arena" onClick={() => pick("arena")} />
        </div>
        <div id="agent-panel-options-end" className="flex items-center justify-end gap-1">
          {onToggleInspector ? (
            <ToolButton
              id="agent-panel-inspector"
              label="Workbench"
              icon={PanelRight}
              iconOnly
              active={inspectorOpen || view === "inspector"}
              title="Mission inspector"
              onClick={onToggleInspector}
            />
          ) : null}
          <ToolButton id="agent-panel-settings" label="Settings" icon={Settings} iconOnly title="AI/Agent settings" onClick={() => openAiSettings(tabs)} />
          {hideOpenPage ? null : (
            <ToolButton
              id="agent-panel-open-page"
              label="Open page"
              icon={ExternalLink}
              iconOnly
              title={runId != null ? "Open this chat full page" : "Open agent page"}
              onClick={() => openAgentPage(tabs, runId)}
            />
          )}
        </div>
      </div>
    </div>
  );
}

export function ToolButton({
  id,
  label,
  icon: Icon,
  active = false,
  disabled = false,
  badge = 0,
  iconOnly = false,
  compactLabel = false,
  title,
  onClick,
}: {
  id: string;
  label: string;
  icon: LucideIcon;
  active?: boolean;
  disabled?: boolean;
  badge?: number;
  iconOnly?: boolean;
  /** Keep this label visible when only one fits beside the navigation icons. */
  compactLabel?: boolean;
  title: string;
  onClick: () => void;
}) {
  return (
    <button
      id={id}
      type="button"
      title={title}
      aria-label={title}
      disabled={disabled}
      aria-pressed={active}
      className={cn(
        "inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md text-[11px] font-medium ring-1 transition-colors disabled:cursor-not-allowed disabled:opacity-40",
        iconOnly ? "w-7 px-0" : "px-2",
        focusRing,
        active ? "bg-sky-500/15 text-sky-300 ring-sky-700/70" : "bg-zinc-900 text-zinc-300 ring-zinc-800 hover:bg-zinc-800 hover:text-zinc-100",
      )}
      onClick={onClick}
    >
      <Icon id={`${id}-icon`} className="size-3.5 shrink-0" aria-hidden />
      {!iconOnly && (
        <span
          id={`${id}-label`}
          className={cn(
            "whitespace-nowrap",
            compactLabel
              ? "@max-[440px]/page-tools:hidden @max-[504px]/panel-tools:hidden"
              : "@max-[620px]/page-tools:hidden @max-[684px]/panel-tools:hidden",
          )}
        >
          {label}
        </span>
      )}
      {badge > 0 ? (
        <span id={`${id}-badge`} className="rounded-full bg-sky-600 px-1.5 text-[10px] font-semibold tabular-nums text-white">
          {badge > 99 ? "99+" : badge}
        </span>
      ) : null}
    </button>
  );
}
