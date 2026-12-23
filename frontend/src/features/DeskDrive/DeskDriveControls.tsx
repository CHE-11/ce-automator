import { ChevronDown, Play, Square } from "lucide-react";
import type { ComponentProps } from "react";
import { Toggle } from "@/components/Toggle";
import { cn } from "@/lib/cn";
import "./controls.css";

export const field = "min-w-0 w-full rounded-md border border-zinc-700 bg-zinc-950 px-3 py-2 text-[13px] text-zinc-100 shadow-sm transition-colors hover:border-zinc-600 focus:border-[#918bff] focus:outline-none focus:ring-2 focus:ring-[#918bff]/20 disabled:opacity-50";

export function DeskDriveSelect({ id, className, ...props }: ComponentProps<"select"> & { id: string }) {
  return (
    <span id={id + "-wrapper"} className="relative block min-w-0">
      <select id={id} className={cn(field, "cursor-pointer appearance-none truncate pr-9", className)} {...props} />
      <ChevronDown id={id + "-arrow"} aria-hidden className="pointer-events-none absolute right-3 top-1/2 size-4 -translate-y-1/2 text-zinc-400" />
    </span>
  );
}

export function DeskDriveSwitch({ id, label, checked, onChange }: {
  id: string;
  label: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label id={id + "-label"} className="flex min-h-10 cursor-pointer items-center justify-between gap-3 text-[13px] font-medium">
      {label}
      <Toggle id={id} aria-label={label} checked={checked} onChange={onChange}
        className={cn("shadow-inner ring-1 ring-inset ring-white/10", checked ? "bg-[#8178ec] hover:bg-[#918aff]" : "bg-zinc-600 hover:bg-zinc-500")} />
    </label>
  );
}

export function DeskDriveSessionButton({ active, canStart, onCommand }: {
  active: boolean;
  canStart: boolean;
  onCommand: (action: "start" | "stop") => void;
}) {
  const Icon = active ? Square : Play;
  return (
    <button id="desk-drive-toggle" type="button"
      className={cn(
        "flex h-10 w-full items-center justify-center gap-2 rounded-lg text-sm font-semibold text-white shadow-sm transition-colors disabled:cursor-not-allowed disabled:opacity-50",
        active ? "bg-red-600 hover:bg-red-500" : "bg-[#675dcc] hover:bg-[#786ee0]",
      )}
      disabled={!active && !canStart}
      onClick={() => onCommand(active ? "stop" : "start")}
    >
      <Icon id="desk-drive-toggle-icon" size={13} fill="currentColor" aria-hidden />
      {active ? "Stop DeskDrive" : "Launch DeskDrive"}
    </button>
  );
}
