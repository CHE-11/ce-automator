import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { ChevronsLeft, ChevronsRight, GripVertical, LoaderCircle, Pin, X } from "lucide-react";
import type { SidePanelInfo } from "@type/browser";
import { PanelPin } from "@/components/PanelPin";
import { PANEL_RAIL } from "@/features/DevTools/page-column";
import {
  closeSidePanel,
  collapseSidePanel,
  notifyPanelReady,
  nudgeSidePanel,
  pinSidePanel,
  reorderSidePanel,
  resizeSidePanel,
  setSidePanelEdge,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useAppearanceState, useTabs } from "@/lib/use-browser";

/** Short wait before showing the centered spinner so fast panel loads settle without a flash. */
const LOADING_DETAIL_DELAY_MS = 140;
/** Safety bound so a built-in panel still reveals if an initial IPC call takes longer than usual. */
const PANEL_SURFACE_FALLBACK_MS = 180;

/** Built-in panels that may move between the left and right edges. */
const SIDE_MOVABLE_PANELS = new Set(["agent"]);

function canChangeSide(panel: SidePanelInfo) {
  return SIDE_MOVABLE_PANELS.has(panel.id);
}

function domId(id: string) {
  return id.replace(/[^a-zA-Z0-9_-]/g, "-");
}

type PanelDockProps = {
  panels: SidePanelInfo[];
};

/** Chrome for every docked panel. Content webviews sit under the header and beside the resize seam. */
export function PanelDock({ panels }: PanelDockProps) {
  const left = panels.filter((panel) => panel.edge === "left");
  const right = panels.filter((panel) => panel.edge !== "left");
  if (left.length === 0 && right.length === 0) {
    return null;
  }
  return (
    <>
      {left.length > 0 ? (
        <div id="panel-dock-left" className="pointer-events-none absolute inset-y-0 left-0 z-20 flex">
          {[...left].reverse().map((panel) => (
            <PanelColumn key={panel.id} panel={panel} />
          ))}
        </div>
      ) : null}
      {right.length > 0 ? (
        <div id="panel-dock-right" className="pointer-events-none absolute inset-y-0 right-0 z-20 flex justify-end">
          {right.map((panel) => (
            <PanelColumn key={panel.id} panel={panel} />
          ))}
        </div>
      ) : null}
    </>
  );
}

function PanelColumn({ panel }: { panel: SidePanelInfo }) {
  const id = domId(panel.id);
  const busy = useRef(false);
  const width = panel.collapsed ? PANEL_RAIL : panel.width;
  const enterClass =
    panel.edge === "left"
      ? "motion-safe:animate-[panel-dock-in-left_180ms_cubic-bezier(0.2,0,0,1)]"
      : "motion-safe:animate-[panel-dock-in-right_180ms_cubic-bezier(0.2,0,0,1)]";
  const movable = canChangeSide(panel);
  const gripLabel = movable
    ? `Drag to reorder ${panel.title} or move it to the other side`
    : `Reorder ${panel.title}`;
  const run = (action: () => Promise<unknown>) => {
    if (busy.current) {
      return;
    }
    busy.current = true;
    void action().finally(() => {
      busy.current = false;
    });
  };
  const onGrip = (event: PointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    run(() => reorderSidePanel(panel.id));
  };
  const onResize = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    run(() => resizeSidePanel(panel.id));
  };
  const onResizeKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? 64 : 16;
    const grow = panel.edge === "left" ? "ArrowRight" : "ArrowLeft";
    const shrink = panel.edge === "left" ? "ArrowLeft" : "ArrowRight";
    if (event.key === grow) {
      event.preventDefault();
      void nudgeSidePanel(panel.id, step);
    } else if (event.key === shrink) {
      event.preventDefault();
      void nudgeSidePanel(panel.id, -step);
    }
  };
  return (
    <section
      id={`panel-dock-${id}`}
      style={{ width }}
      className={cn(
        "pointer-events-auto relative flex h-full shrink-0 flex-col overflow-hidden bg-zinc-950 text-zinc-100",
        panel.edge === "left" ? "border-r border-zinc-800" : "border-l border-zinc-800",
      )}
    >
      {panel.collapsed ? (
        <div
          id={`panel-dock-${id}-rail`}
          className={cn("flex h-full w-full flex-col items-center gap-2 py-2", enterClass)}
        >
          <div id={`panel-dock-${id}-grip-expand-wrap`} className="flex flex-col items-center gap-1">
            <GripButton id={`panel-dock-${id}-grip`} label={gripLabel} onPointerDown={onGrip} />
            <button
              id={`panel-dock-${id}-expand`}
              type="button"
              className="flex size-6 items-center justify-center rounded text-zinc-400 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100"
              aria-label={`Expand ${panel.title}`}
              onClick={() => void collapseSidePanel(panel.id, false)}
            >
              {panel.edge === "right" ? (
                <ChevronsLeft id={`panel-dock-${id}-expand-icon`} className="size-3.5" aria-hidden />
              ) : (
                <ChevronsRight id={`panel-dock-${id}-expand-icon`} className="size-3.5" aria-hidden />
              )}
            </button>
            {panel.pinned ? (
              <span
                id={`panel-dock-${id}-pinned`}
                className="flex size-6 items-center justify-center text-zinc-300"
                title="Open on all tabs"
              >
                <Pin id={`panel-dock-${id}-pinned-icon`} className="size-3 fill-current" aria-hidden />
              </span>
            ) : null}
            <button
              id={`panel-dock-${id}-close`}
              type="button"
              className="flex size-6 items-center justify-center rounded text-zinc-400 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100"
              aria-label={`Close ${panel.title}`}
              onClick={() => void closeSidePanel(panel.id)}
            >
              <X id={`panel-dock-${id}-close-icon`} className="size-3.5" aria-hidden />
            </button>
          </div>

          <button
            id={`panel-dock-${id}-expand-title`}
            type="button"
            className="flex min-h-0 w-full flex-1 items-center justify-center text-xs font-medium text-zinc-200 transition-colors duration-150 [writing-mode:vertical-rl] hover:text-zinc-50"
            aria-label={`Expand ${panel.title}`}
            onClick={() => void collapseSidePanel(panel.id, false)}
          >
            <span id={`panel-dock-${id}-name`}>{panel.title}</span>
          </button>
        </div>
      ) : (
        <>
          <header
            id={`panel-dock-${id}-header`}
            className="flex h-[32px] shrink-0 items-center gap-1 px-1"
          >
            <GripButton id={`panel-dock-${id}-grip`} label={gripLabel} onPointerDown={onGrip} />
            <span id={`panel-dock-${id}-title`} className="min-w-0 flex-1 truncate text-sm font-medium">
              {panel.title}
            </span>
            <PanelPin
              id={`panel-dock-${id}-pin`}
              pinned={panel.pinned}
              onChange={(pinned) => run(() => pinSidePanel(panel.id, pinned))}
            />
            {movable ? (
              <div id={`panel-dock-${id}-side-wrap`} className="shrink-0">
                <button
                  id={`panel-dock-${id}-side`}
                  type="button"
                  title="Move panel to the other side"
                  className="rounded px-2 py-1 text-xs hover:bg-zinc-700"
                  onClick={() => run(() => setSidePanelEdge(panel.id, panel.edge === "left" ? "right" : "left"))}
                >
                  {panel.edge === "left" ? "Move right" : "Move left"}
                </button>
              </div>
            ) : null}
            <button
              id={`panel-dock-${id}-collapse`}
              type="button"
              className="flex size-6 items-center justify-center rounded text-zinc-400 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100"
              aria-label={`Collapse ${panel.title}`}
              onClick={() => void collapseSidePanel(panel.id, true)}
            >
              {panel.edge === "left" ? (
                <ChevronsLeft id={`panel-dock-${id}-collapse-icon`} className="size-3.5" aria-hidden />
              ) : (
                <ChevronsRight id={`panel-dock-${id}-collapse-icon`} className="size-3.5" aria-hidden />
              )}
            </button>
            <button
              id={`panel-dock-${id}-close`}
              type="button"
              className="flex size-6 items-center justify-center rounded text-zinc-400 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100"
              aria-label={`Close ${panel.title}`}
              onClick={() => void closeSidePanel(panel.id)}
            >
              <X id={`panel-dock-${id}-close-icon`} className="size-3.5" aria-hidden />
            </button>
          </header>
          {!panel.loaded ? <PanelLoading id={`panel-dock-${id}-loading`} title={panel.title} /> : null}
        </>
      )}
      {!panel.collapsed && panel.resizable ? (
        <div
          id={`panel-dock-${id}-resize`}
          role="separator"
          aria-orientation="vertical"
          aria-label={`Resize ${panel.title}`}
          aria-valuenow={Math.round(panel.width)}
          tabIndex={0}
          className={cn(
            "absolute bottom-0 top-[32px] z-10 w-[6px] cursor-col-resize touch-none transition-colors duration-150 hover:bg-sky-500/40 focus-visible:bg-sky-500/40 focus-visible:outline-none",
            panel.edge === "left" ? "right-0" : "left-0",
          )}
          onPointerDown={onResize}
          onKeyDown={onResizeKey}
        />
      ) : null}
    </section>
  );
}

/** Shown in the dock column while the panel webview finishes its initial document load off screen. */
function PanelLoading({ id, title }: { id: string; title: string }) {
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), LOADING_DETAIL_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, []);

  return (
    <div
      id={id}
      role="status"
      aria-live="polite"
      aria-label={`Loading ${title}`}
      className="relative flex min-h-0 flex-1 items-center justify-center border-t border-zinc-800/80"
    >
      {visible ? (
        <div id={`${id}-bar`} className="pointer-events-none absolute inset-x-0 top-0 h-[1.5px] overflow-hidden" aria-hidden>
          <div
            id={`${id}-bar-fill`}
            className="h-full w-2/5 rounded-full bg-sky-400/60 motion-safe:animate-[panel-loading-sweep_1.35s_ease-in-out_infinite] motion-reduce:w-full motion-reduce:opacity-30"
          />
        </div>
      ) : null}
      {visible ? (
        <div
          id={`${id}-status`}
          className="flex max-w-[75%] items-center gap-2 text-xs text-zinc-500 opacity-0 motion-safe:animate-[panel-loading-in_200ms_cubic-bezier(0.2,0,0,1)_forwards] motion-reduce:opacity-100"
        >
          <LoaderCircle id={`${id}-icon`} className="size-3.5 shrink-0 animate-spin text-sky-400/80" aria-hidden />
          <span id={`${id}-label`} className="truncate">
            {title}
          </span>
        </div>
      ) : null}
    </div>
  );
}

/**
 * Hydrates appearance and tab state before a built-in side panel reveals itself in the dock, so
 * the column never flashes an unstyled surface or a transient empty-tab placeholder.
 */
function BootShell({ label }: { label?: string }) {
  return (
    <div
      id={label === "Agent" ? "agent-boot" : "panel-boot"}
      role="status"
      aria-live="polite"
      aria-label={label ? `Loading ${label}` : "Loading"}
      className="flex h-full min-h-[100vh] items-center justify-center text-zinc-400"
    >
      <div id={label === "Agent" ? "agent-boot-status" : "panel-boot-status"} className="flex items-center gap-2 text-[13px]">
        <LoaderCircle className="size-3.5 shrink-0 animate-spin text-sky-400/80" aria-hidden />
        {label ? <span>{label}</span> : null}
      </div>
    </div>
  );
}

export function PanelSurface({ children, bootLabel }: { children: ReactNode; bootLabel?: string }) {
  const appearance = useAppearanceState();
  const tabs = useTabs();
  const [timedOut, setTimedOut] = useState(false);
  const reported = useRef(false);
  const ready = (appearance.loaded && tabs.loaded) || timedOut;

  useEffect(() => {
    if (ready) {
      return;
    }
    const timer = window.setTimeout(() => setTimedOut(true), PANEL_SURFACE_FALLBACK_MS);
    return () => window.clearTimeout(timer);
  }, [ready]);

  useEffect(() => {
    if (!ready || reported.current) {
      return;
    }
    let second = 0;
    const first = window.requestAnimationFrame(() => {
      second = window.requestAnimationFrame(() => {
        reported.current = true;
        void notifyPanelReady().catch(() => undefined);
      });
    });
    return () => {
      window.cancelAnimationFrame(first);
      if (second) {
        window.cancelAnimationFrame(second);
      }
    };
  }, [ready]);

  if (!ready) {
    return <BootShell label={bootLabel} />;
  }
  return <>{children}</>;
}

function GripButton({
  id,
  label,
  onPointerDown,
}: {
  id: string;
  label: string;
  onPointerDown: (event: PointerEvent<HTMLButtonElement>) => void;
}) {
  return (
    <button
      id={id}
      type="button"
      aria-label={label}
      title={label}
      className="flex size-6 shrink-0 cursor-grab items-center justify-center rounded text-zinc-500 transition-colors duration-150 hover:bg-zinc-800 hover:text-zinc-100 active:cursor-grabbing"
      onPointerDown={onPointerDown}
      onClick={(event) => event.stopPropagation()}
    >
      <GripVertical id={`${id}-icon`} className="size-3.5" aria-hidden />
    </button>
  );
}
