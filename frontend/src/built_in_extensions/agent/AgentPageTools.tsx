import { Brain, Columns2, GitCompareArrows, GraduationCap, History, MessageSquare, Settings, Users } from "lucide-react";
import { ToolButton, type AgentPanelView } from "./AgentHeader";

type Props = {
  view: AgentPanelView;
  runCount: number;
  helperCount: number;
  /** Whether the task list pane is open. The history icon stays either way and toggles it. */
  tasksOpen: boolean;
  onToggleTasks: () => void;
  onView: (view: AgentPanelView) => void;
  onOpenSettings: () => void;
};

/** Chat through Arena centered, history on the left, and settings on the right. */
export function AgentPageTools({ view, runCount, helperCount, tasksOpen, onToggleTasks, onView, onOpenSettings }: Props) {
  const pick = (next: AgentPanelView) => onView(view === next ? "run" : next);

  return (
    <div id="agent-page-tools" className="grid shrink-0 grid-cols-[1fr_auto_1fr] items-center gap-2 border-b border-zinc-800 px-3 py-1.5">
      <div id="agent-page-tools-start" className="flex items-center">
        <ToolButton
          id="agent-page-tools-history"
          label="History"
          icon={History}
          iconOnly
          active={tasksOpen}
          title={tasksOpen ? "Hide tasks" : "Show tasks"}
          onClick={onToggleTasks}
        />
      </div>
      <div id="agent-page-tools-center" className="flex items-center justify-center gap-1">
        <ToolButton id="agent-page-tools-chat" label="Chat" icon={MessageSquare} active={view === "run"} title="Current chat" onClick={() => onView("run")} />
        <ToolButton id="agent-page-tools-memory" label="Memory" icon={Brain} active={view === "memory"} title="What the agent remembers" onClick={() => pick("memory")} />
        <ToolButton id="agent-page-tools-training" label="Training" icon={GraduationCap} active={view === "training"} title="Training Studio" onClick={() => pick("training")} />
        <ToolButton
          id="agent-page-tools-diff"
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
          id="agent-page-tools-swarm"
          label="Swarm"
          icon={Users}
          active={view === "swarm"}
          badge={helperCount}
          title={helperCount > 0 ? `Swarm command (${helperCount} helper${helperCount === 1 ? "" : "s"})` : "Swarm command"}
          onClick={() => pick("swarm")}
        />
        <ToolButton id="agent-page-tools-arena" label="Arena" icon={Columns2} active={view === "arena"} title="Multi-model arena" onClick={() => pick("arena")} />
      </div>
      <div id="agent-page-tools-end" className="flex items-center justify-end">
        <ToolButton id="agent-page-tools-settings" label="Settings" icon={Settings} iconOnly title="AI/Agent settings" onClick={onOpenSettings} />
      </div>
    </div>
  );
}
