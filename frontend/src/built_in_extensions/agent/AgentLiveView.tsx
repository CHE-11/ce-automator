import { useState } from "react";
import { Download, ExternalLink, Hand, Maximize2, Monitor, MonitorPlay, Play, ShieldCheck, X } from "lucide-react";
import type { AgentRun } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { cn } from "@/lib/cn";
import { isActiveRun } from "@/lib/use-agent-run";

type Props = {
  run: AgentRun;
  onShowTab: () => void;
  screen: boolean;
  onVerify?: () => void;
  onTakeOver?: () => void;
  onResume?: () => void;
};

function formatCoord(step: NonNullable<AgentRun["steps"][number]>) {
  if (step.px == null || step.py == null) {
    return "";
  }
  const x1 = Math.round(step.px * 100);
  const y1 = Math.round(step.py * 100);
  if (step.px2 != null && step.py2 != null) {
    return `${x1}%,${y1}% → ${Math.round(step.px2 * 100)}%,${Math.round(step.py2 * 100)}%`;
  }
  return `${x1}%, ${y1}%`;
}

/** The newest picture of the page, or the desktop, with the last pointer marked. */
export function AgentLiveView({ run, onShowTab, screen, onVerify, onTakeOver, onResume }: Props) {
  const [mode, setMode] = useState<"page" | "screen">("page");
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const step = [...run.steps].reverse().find((item) => item.px != null && item.py != null);
  const thumb = mode === "screen" && run.screen ? run.screen : [...run.steps].reverse().find((item) => item.thumb)?.thumb;
  const showingScreen = mode === "screen" && !!run.screen;
  const active = isActiveRun(run);
  const coordLabel = !showingScreen && step ? formatCoord(step) : "";

  if (!thumb && !screen) {
    return null;
  }

  const downloadImage = () => {
    if (!thumb) {
      return;
    }
    const link = document.createElement("a");
    link.href = thumb;
    link.download = `agent-${run.id}-${showingScreen ? "screen" : "page"}.jpg`;
    link.click();
  };

  const pointerOverlay =
    !showingScreen && step?.px != null && step.py != null ? (
      <>
        {step.px2 != null && step.py2 != null ? (
          <svg id="agent-live-drag" className="pointer-events-none absolute inset-0 h-full w-full" aria-hidden>
            <line id="agent-live-drag-line" x1={`${step.px * 100}%`} y1={`${step.py * 100}%`} x2={`${step.px2 * 100}%`} y2={`${step.py2 * 100}%`} stroke="#38bdf8" strokeWidth="2" />
          </svg>
        ) : null}
        <span
          id="agent-live-marker"
          className="pointer-events-none absolute size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-sky-500 shadow"
          style={{ left: `${(step.px2 ?? step.px) * 100}%`, top: `${(step.py2 ?? step.py) * 100}%` }}
        />
      </>
    ) : null;

  return (
    <div id="agent-live-wrap" className="flex flex-col gap-1.5">
      {screen ? (
        <div id="agent-live-switch" className="flex gap-1" role="tablist" aria-label="What the live view shows">
          <button
            id="agent-live-page"
            type="button"
            role="tab"
            aria-selected={mode === "page"}
            className={cn("rounded px-2 py-0.5 text-[10px] ring-1 ring-zinc-800", mode === "page" ? "bg-zinc-800 text-zinc-100" : "text-zinc-500")}
            onClick={() => setMode("page")}
          >
            Page
          </button>
          <button
            id="agent-live-screen"
            type="button"
            role="tab"
            aria-selected={mode === "screen"}
            className={cn("rounded px-2 py-0.5 text-[10px] ring-1 ring-zinc-800", mode === "screen" ? "bg-zinc-800 text-zinc-100" : "text-zinc-500")}
            onClick={() => setMode("screen")}
          >
            Screen
          </button>
        </div>
      ) : null}
      {thumb ? (
        <div id="agent-live-frame" className="group relative overflow-hidden rounded-lg ring-1 ring-zinc-800 hover:ring-sky-700">
          <button
            id="agent-live"
            type="button"
            title="Click to zoom"
            className="relative block w-full cursor-zoom-in text-left"
            onClick={() => setLightboxOpen(true)}
          >
            <img id="agent-live-image" src={thumb} alt={showingScreen ? "The desktop" : "What the agent sees now"} className="block w-full" />
            {pointerOverlay}
          </button>
          <span id="agent-live-badge" className="pointer-events-none absolute left-2 top-2 inline-flex max-w-[70%] items-center gap-1 rounded bg-zinc-950/85 px-1.5 py-0.5 text-[10px] font-medium text-sky-300 ring-1 ring-zinc-800">
            {showingScreen ? <Monitor id="agent-live-badge-icon" className="size-3 shrink-0" aria-hidden /> : <MonitorPlay id="agent-live-badge-icon" className="size-3 shrink-0" aria-hidden />}
            <span id="agent-live-badge-label" className="truncate">
              {showingScreen ? run.screenLabel || "Screen" : "Live"}
            </span>
          </span>
          <div id="agent-live-actions" className="absolute right-2 top-2 z-10 flex items-center gap-1">
            {onVerify ? (
              <button
                id="agent-live-verify"
                type="button"
                className="inline-flex items-center gap-1 rounded-full bg-zinc-950/85 px-2 py-0.5 text-[10px] font-medium text-zinc-200 ring-1 ring-zinc-700/80 backdrop-blur-sm transition-colors hover:bg-zinc-800 hover:text-sky-300"
                onClick={onVerify}
              >
                <ShieldCheck className="size-3 text-sky-400" aria-hidden />
                Verify
              </button>
            ) : null}
            {active && run.status === "paused" && onResume ? (
              <button
                id="agent-live-resume"
                type="button"
                className="inline-flex items-center gap-1 rounded-full bg-sky-600/90 px-2 py-0.5 text-[10px] font-medium text-white ring-1 ring-sky-400/50 backdrop-blur-sm transition-colors hover:bg-sky-500"
                onClick={onResume}
              >
                <Play className="size-3" aria-hidden />
                Resume
              </button>
            ) : active && run.source === "agent" && onTakeOver ? (
              <button
                id="agent-live-take-over"
                type="button"
                className="inline-flex items-center gap-1 rounded-full bg-zinc-950/85 px-2 py-0.5 text-[10px] font-medium text-zinc-200 ring-1 ring-zinc-700/80 backdrop-blur-sm transition-colors hover:bg-zinc-800 hover:text-amber-300"
                onClick={onTakeOver}
              >
                <Hand className="size-3 text-amber-400" aria-hidden />
                Take over
              </button>
            ) : null}
            <button
              id="agent-live-zoom"
              type="button"
              aria-label="Zoom live view"
              title="Zoom"
              className="inline-flex items-center justify-center rounded-full bg-zinc-950/85 p-1 text-zinc-300 opacity-0 ring-1 ring-zinc-700/80 backdrop-blur-sm transition-opacity hover:bg-zinc-800 hover:text-zinc-100 group-hover:opacity-100 focus-visible:opacity-100"
              onClick={() => setLightboxOpen(true)}
            >
              <Maximize2 className="size-3" aria-hidden />
            </button>
          </div>
          {coordLabel ? (
            <span
              id="agent-live-coords"
              className="pointer-events-none absolute bottom-2 left-2 rounded bg-zinc-950/85 px-1.5 py-0.5 font-mono text-[10px] tabular-nums text-sky-300 ring-1 ring-zinc-800"
            >
              {coordLabel}
            </span>
          ) : null}
          {!showingScreen ? (
            <button
              id="agent-live-jump"
              type="button"
              className="absolute bottom-2 right-2 inline-flex items-center gap-1 rounded-full bg-zinc-950/85 px-2 py-0.5 text-[10px] font-medium text-zinc-300 opacity-0 ring-1 ring-zinc-700/80 backdrop-blur-sm transition-opacity hover:bg-zinc-800 hover:text-zinc-100 group-hover:opacity-100 focus-visible:opacity-100"
              onClick={onShowTab}
            >
              <ExternalLink className="size-2.5" aria-hidden />
              Show tab
            </button>
          ) : null}
        </div>
      ) : (
        <p id="agent-live-empty" className="text-xs text-zinc-500">
          {mode === "screen" ? "No desktop screenshot yet." : "No picture of the page yet."}
        </p>
      )}

      <Dialog
        id="agent-live-lightbox"
        title={showingScreen ? "Desktop Live View" : "Page Live View"}
        open={lightboxOpen && !!thumb}
        onClose={() => setLightboxOpen(false)}
        panelClassName="max-w-4xl max-h-[90vh]"
        bodyClassName="flex flex-col gap-3"
      >
        <div data-agent-popover="" className="flex flex-col gap-3">
          <div id="agent-live-lightbox-stage" className="relative overflow-hidden rounded-lg bg-zinc-950 ring-1 ring-zinc-800">
            {thumb ? <img id="agent-live-lightbox-image" src={thumb} alt={showingScreen ? "The desktop" : "What the agent sees now"} className="block max-h-[68vh] w-full object-contain" /> : null}
            {pointerOverlay}
            {coordLabel ? (
              <span
                id="agent-live-lightbox-coords"
                className="pointer-events-none absolute bottom-2 left-2 rounded bg-zinc-950/90 px-2 py-0.5 font-mono text-[11px] tabular-nums text-sky-300 ring-1 ring-zinc-800"
              >
                Pointer: {coordLabel}
              </span>
            ) : null}
          </div>
          <div id="agent-live-lightbox-footer" className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs text-zinc-400">Press Esc to close</span>
            <div className="flex flex-wrap items-center gap-1.5">
              {!showingScreen ? (
                <Button
                  id="agent-live-lightbox-jump"
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    onShowTab();
                    setLightboxOpen(false);
                  }}
                >
                  <ExternalLink className="size-3.5" aria-hidden />
                  Jump to tab
                </Button>
              ) : null}
              <Button id="agent-live-lightbox-download" size="sm" variant="secondary" onClick={downloadImage}>
                <Download className="size-3.5" aria-hidden />
                Download
              </Button>
              <Button id="agent-live-lightbox-close" size="sm" variant="ghost" onClick={() => setLightboxOpen(false)}>
                <X className="size-3.5" aria-hidden />
                Close
              </Button>
            </div>
          </div>
        </div>
      </Dialog>
    </div>
  );
}
