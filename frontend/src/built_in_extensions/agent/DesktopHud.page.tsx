import { useLayoutEffect } from "react";
import { agentStopDesktop } from "@/lib/browser-client";

/** The bar at the bottom of the screen while desktop use is running. */
export function DesktopHudPage() {
  useLayoutEffect(() => {
    document.title = "Desktop use";
    document.documentElement.style.fontSize = "16px";
    document.documentElement.dataset.desktopHud = "true";
  }, []);

  return (
    <div
      id="desktop-hud"
      className="relative flex h-full select-none items-center gap-3 overflow-hidden bg-[#07080c] px-4 shadow-[inset_0_1px_0_rgba(255,255,255,0.16),inset_0_0_0_1px_rgba(255,255,255,0.06)]"
    >
      <div
        id="desktop-hud-wash"
        className="pointer-events-none absolute inset-y-0 left-0 w-32 bg-gradient-to-r from-[#fbbf24]/20 to-transparent"
      />
      <div
        id="desktop-hud-glow"
        className="pointer-events-none absolute inset-x-10 top-0 h-px bg-gradient-to-r from-transparent via-[#fde68a] to-transparent"
      />
      <div
        id="desktop-hud-scan"
        className="pointer-events-none absolute inset-y-0 left-0 w-24 bg-gradient-to-r from-transparent via-white/10 to-transparent"
      />
      <span id="desktop-hud-beacon" className="relative z-10 flex size-2.5 shrink-0">
        <span id="desktop-hud-beacon-ping" className="absolute inline-flex size-full animate-ping rounded-full bg-[#fbbf24]/70" />
        <span
          id="desktop-hud-beacon-dot"
          className="relative size-2.5 rounded-full bg-[#fbbf24] shadow-[0_0_12px_rgba(251,191,36,0.95)]"
        />
      </span>
      <p id="desktop-hud-label" className="relative z-10 text-[11px] font-semibold tracking-[0.32em] text-white">
        IN PROGRESS
      </p>
      <button
        id="desktop-hud-stop"
        type="button"
        aria-keyshortcuts="Control+Shift+S"
        title="Stop (Ctrl+Shift+S)"
        className="relative z-10 ml-auto inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border border-[#f87171]/45 bg-[#ef4444]/15 px-3 text-[12px] font-medium text-[#fecaca] shadow-[inset_0_1px_0_rgba(255,255,255,0.12)] transition-colors hover:bg-[#ef4444]/30"
        onClick={() => void agentStopDesktop()}
      >
        <span id="desktop-hud-stop-icon" className="size-2.5 rounded-[2px] bg-current" />
        <span id="desktop-hud-stop-label">Stop</span>
        <kbd
          id="desktop-hud-stop-ctrl"
          className="rounded-md border border-[#fecaca]/30 bg-black/45 px-1.5 py-0.5 font-sans text-[10px] leading-none tracking-normal text-[#fecaca]"
        >
          Ctrl
        </kbd>
        <kbd
          id="desktop-hud-stop-shift"
          className="rounded-md border border-[#fecaca]/30 bg-black/45 px-1.5 py-0.5 font-sans text-[10px] leading-none tracking-normal text-[#fecaca]"
        >
          Shift
        </kbd>
        <kbd
          id="desktop-hud-stop-key"
          className="rounded-md border border-[#fecaca]/30 bg-black/45 px-1.5 py-0.5 font-sans text-[10px] leading-none tracking-normal text-[#fecaca]"
        >
          S
        </kbd>
      </button>
    </div>
  );
}
