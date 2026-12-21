import { useRef, type DragEvent, type MouseEvent, type MouseEventHandler } from "react";
import type { BrowserSettings, TabInfo } from "@type/browser";
import { ToolbarIcon } from "@/built_in_extensions";
import { builtinTool } from "@/built_in_extensions/builtin";
import { cn } from "@/lib/cn";
import { openToolbarPinMenu } from "@/lib/toolbar-pin";
import { ToolbarEntryClickContext } from "@/components/IconButton";

function activateToolbarEntry(event: MouseEvent<HTMLElement>, run: MouseEventHandler<HTMLElement> | null) {
  const button = event.currentTarget.querySelector<HTMLButtonElement>("button.chrome-toolbar-button");
  if (!button || button.disabled || !run) {
    return;
  }
  const hit = event.target instanceof Element ? event.target.closest("button") : null;
  if (hit && hit !== button) {
    return;
  }
  run(event);
}

type ToolbarEntryProps = {
  id: string;
  idPrefix: string;
  activeTab: TabInfo | undefined;
  settings: BrowserSettings | null;
  /** Gap this icon shows while the list is being rearranged. */
  drop?: "before" | "after" | null;
  dragging?: boolean;
  toolbarIndex: number;
  onDragStart?: (event: DragEvent<HTMLElement>) => void;
  onDragEnd?: () => void;
};

export function ToolbarEntry({
  id,
  idPrefix,
  activeTab,
  settings,
  drop = null,
  dragging = false,
  toolbarIndex,
  onDragStart,
  onDragEnd,
}: ToolbarEntryProps) {
  const toolbarClick = useRef<MouseEventHandler<HTMLElement> | null>(null);
  const domId = `${idPrefix}-tool-${id}`;
  const caption = builtinTool(id)?.name ?? "";
  return (
    <ToolbarEntryClickContext.Provider value={toolbarClick}>
      <span
        id={domId}
        title={caption || undefined}
        data-toolbar-index={toolbarIndex}
        className={cn(
          "relative has-[.chrome-toolbar-button:not(:disabled)]:cursor-pointer",
          "inline-flex hover:[&_.chrome-toolbar-button:not(:disabled)]:bg-zinc-800 hover:[&_.chrome-toolbar-button:not(:disabled)]:text-zinc-100",
          dragging && "opacity-40",
        )}
        draggable
        onDragStart={onDragStart}
        onDragEnd={onDragEnd}
        onClick={(event) => activateToolbarEntry(event, toolbarClick.current)}
        onContextMenu={(event) => openToolbarPinMenu(event, id)}
      >
        {drop === "before" ? (
          <span
            id={`${domId}-drop-before`}
            className={cn(
              "pointer-events-none absolute z-10 rounded-full bg-sky-400 shadow-[0_0_6px_rgb(56_189_248)]",
              "inset-y-1.5 -left-px w-0.5",
            )}
          />
        ) : null}
        {drop === "after" ? (
          <span
            id={`${domId}-drop-after`}
            className={cn(
              "pointer-events-none absolute z-10 rounded-full bg-sky-400 shadow-[0_0_6px_rgb(56_189_248)]",
              "inset-y-1.5 -right-px w-0.5",
            )}
          />
        ) : null}
        <ToolbarIcon id={id} activeTab={activeTab} settings={settings} />
      </span>
    </ToolbarEntryClickContext.Provider>
  );
}
