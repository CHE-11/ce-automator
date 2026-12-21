import { Eye, Sparkles } from "lucide-react";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

export type AgentChatMode = "ask" | "agent";

const MODES: { id: AgentChatMode; label: string; hint: string; icon: typeof Eye }[] = [
  {
    id: "ask",
    label: "Ask",
    hint: "View this page and answer. No clicks, typing, or navigation.",
    icon: Eye,
  },
  {
    id: "agent",
    label: "Agent",
    hint: "Take actions using the permissions you set.",
    icon: Sparkles,
  },
];

type Props = {
  id: string;
  value: AgentChatMode;
  onChange: (mode: AgentChatMode) => void;
  className?: string;
};

/** Ask looks. Agent acts, within the permissions. */
export function AgentModePicker({ id, value, onChange, className }: Props) {
  return (
    <div id={id} role="radiogroup" aria-label="Chat mode" className={cn("flex shrink-0 rounded-md bg-zinc-900 p-0.5 ring-1 ring-zinc-800", className)}>
      {MODES.map((mode) => {
        const selected = mode.id === value;
        const Icon = mode.icon;
        return (
          <button
            id={`${id}-${mode.id}`}
            key={mode.id}
            type="button"
            role="radio"
            aria-checked={selected}
            title={mode.hint}
            className={cn(
              "flex h-6 items-center gap-1 rounded px-2 text-[11px] font-medium text-zinc-400 transition-colors hover:text-zinc-100",
              focusRing,
              selected && (mode.id === "ask" ? "bg-zinc-700 text-zinc-50" : "bg-sky-700 text-white"),
            )}
            onClick={() => onChange(mode.id)}
          >
            <Icon id={`${id}-${mode.id}-icon`} className="size-3" aria-hidden />
            {mode.label}
          </button>
        );
      })}
    </div>
  );
}
