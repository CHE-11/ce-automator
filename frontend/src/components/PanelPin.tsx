import { Pin } from "lucide-react";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

type PanelPinProps = {
  id: string;
  pinned: boolean;
  onChange: (pinned: boolean) => void;
};

/** Keeps a docked panel open on every tab in the window. Unpinned, it stays on the current tab. */
export function PanelPin({ id, pinned, onChange }: PanelPinProps) {
  const label = pinned ? "Only this tab" : "Keep open on all tabs";
  return (
    <button
      id={id}
      type="button"
      aria-pressed={pinned}
      aria-label={label}
      title={label}
      className={cn(
        "flex size-6 shrink-0 items-center justify-center rounded text-zinc-400 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100",
        focusRing,
        pinned && "bg-zinc-700 text-zinc-100 hover:bg-zinc-600",
      )}
      onClick={() => onChange(!pinned)}
    >
      <Pin id={`${id}-icon`} className={cn("size-3.5", pinned && "fill-current")} aria-hidden />
    </button>
  );
}
