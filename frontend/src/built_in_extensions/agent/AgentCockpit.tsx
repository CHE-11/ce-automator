import { ListRestart, RefreshCw, RotateCcw, ShieldCheck, SkipForward, Workflow } from "lucide-react";
import { Button } from "@/components/Button";

type Action = "retry" | "skip" | "replan" | "verify";

type Props = {
  id: string;
  continuesRun: boolean;
  onAction?: (action: Action) => void;
  onPromote?: () => void;
  onRerun?: () => void;
};

const ACTIONS: { value: Action; label: string; Icon: typeof RefreshCw; title: string }[] = [
  { value: "retry", label: "Retry", Icon: RefreshCw, title: "Retry the last failed or blocked action" },
  { value: "skip", label: "Skip", Icon: SkipForward, title: "Skip the current step and continue" },
  { value: "replan", label: "Replan", Icon: ListRestart, title: "Rewrite the plan from the current page" },
  { value: "verify", label: "Verify", Icon: ShieldCheck, title: "Check that the last action succeeded" },
];

export function AgentCockpit({ id, continuesRun, onAction, onPromote, onRerun }: Props) {
  return (
    <div id={id} className="flex flex-wrap gap-1.5">
      {onAction && continuesRun && (
        <p id={`${id}-resume`} className="w-full text-[11px] text-zinc-400">Retry, Skip, Replan and Verify resume this task.</p>
      )}
      {onAction && ACTIONS.map(({ value, label, Icon, title }) => (
        <Button id={`${id}-${value}`} key={value} size="xs" variant="outline" title={title} onClick={() => onAction(value)}>
          <Icon id={`${id}-${value}-icon`} className="size-3" aria-hidden />
          {label}
        </Button>
      ))}
      {onPromote && (
        <Button id={`${id}-promote`} size="xs" variant="outline" title="Promote run to reusable playbook" onClick={onPromote}>
          <Workflow id={`${id}-promote-icon`} className="size-3" aria-hidden />
          Promote…
        </Button>
      )}
      <Button id={`${id}-rerun`} size="xs" variant="outline" disabled={!onRerun} onClick={onRerun}>
        <RotateCcw id={`${id}-rerun-icon`} className="size-3" aria-hidden />
        Re-run
      </Button>
    </div>
  );
}
