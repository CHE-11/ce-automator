import { useEffect, useRef, useState } from "react";
import { Camera, ChevronDown, ChevronUp, Eye, EyeOff, MessageSquarePlus, Pause, Play, Square } from "lucide-react";
import type { StepsControlsMode, StepsStatus } from "@type/browser";
import { cn } from "@/lib/cn";
import {
  onStepsStatus,
  stepsAddComment,
  stepsAddScreenshot,
  stepsPause,
  stepsResume,
  stepsSetControlsMode,
  stepsSetMask,
  stepsStatus,
  stepsStop,
} from "@/lib/browser-client";
import { clock } from "@/lib/steps-format";

const EMPTY: StepsStatus = {
  phase: "recording",
  sessionId: "",
  steps: 0,
  elapsedMs: 0,
  masked: false,
  last: "",
  maxSteps: 0,
};

const ROUND = "inline-flex size-7 shrink-0 items-center justify-center rounded-full hover:bg-zinc-800 disabled:opacity-40";

export function StepsControls() {
  const stamp = useRef({ elapsed: 0, at: performance.now() });
  const seen = useRef(0);
  const [status, setStatus] = useState<StepsStatus>(EMPTY);
  const [tick, setTick] = useState(() => performance.now());
  const [mode, setMode] = useState<StepsControlsMode>("pill");
  const [comment, setComment] = useState("");
  const [flash, setFlash] = useState(false);

  const apply = (next: StepsStatus) => {
    stamp.current = { elapsed: next.elapsedMs, at: performance.now() };
    if (next.steps > seen.current) {
      setFlash(true);
      window.setTimeout(() => setFlash(false), 450);
    }
    seen.current = next.steps;
    setStatus(next);
  };

  useEffect(() => {
    document.title = "Recording steps";
    let stop = false;
    const pull = () => {
      void stepsStatus()
        .then((next) => {
          if (!stop) apply(next);
        })
        .catch(() => undefined);
    };
    pull();
    const poll = window.setInterval(pull, 1000);
    const clockTick = window.setInterval(() => setTick(performance.now()), 250);
    const listening = onStepsStatus((next) => {
      if (!stop) apply(next);
    });
    return () => {
      stop = true;
      window.clearInterval(poll);
      window.clearInterval(clockTick);
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    void stepsSetControlsMode(mode).catch(() => undefined);
  }, [mode]);

  const paused = status.phase === "paused";
  const stopping = status.phase === "stopping";
  const recording = status.phase === "recording";
  const shownMs = recording ? stamp.current.elapsed + Math.max(0, tick - stamp.current.at) : status.elapsedMs;
  const nearLimit = status.maxSteps > 0 && status.steps >= status.maxSteps * 0.9;

  const act = (action: () => Promise<StepsStatus | void>) => {
    void action()
      .then((next) => {
        if (next) apply(next);
      })
      .catch(() => undefined);
  };

  const sendComment = () => {
    const text = comment.trim();
    if (!text || !recording) return;
    act(() => stepsAddComment(text));
    setComment("");
    setMode("pill");
  };

  const counter = (
    <span id="steps-controls-counter" className="flex shrink-0 items-center gap-1.5">
      <span
        id="steps-controls-dot"
        className={cn("size-2.5 rounded-full", paused ? "bg-amber-400" : "bg-rose-500", recording && "animate-pulse", flash && "scale-150 transition-transform")}
      />
      <span id="steps-controls-count" className={cn("text-xs font-semibold tabular-nums", nearLimit ? "text-amber-300" : "text-zinc-100")}>
        {status.steps}
        {nearLimit ? `/${status.maxSteps}` : ""}
      </span>
      <span id="steps-controls-time" className="text-xs text-zinc-400 tabular-nums">
        {clock(shownMs)}
      </span>
    </span>
  );

  const stopButton = (
    <button
      id="steps-controls-stop"
      type="button"
      aria-label="Stop and save"
      title="Stop and save"
      disabled={stopping}
      className="inline-flex size-7 shrink-0 items-center justify-center rounded-full bg-rose-600 hover:bg-rose-500 disabled:opacity-50"
      onClick={() => void stepsStop().catch(() => undefined)}
    >
      <Square id="steps-controls-stop-icon" className="size-3 fill-current" aria-hidden />
    </button>
  );

  if (mode === "hidden") {
    return (
      <div id="steps-controls" className="flex h-full items-start justify-center bg-transparent p-1">
        <div id="steps-controls-mini" className="flex w-max items-center gap-1.5 rounded-full bg-zinc-950/95 py-1 pr-1 pl-3 text-zinc-100 shadow-lg ring-1 ring-white/10">
          {counter}
          {stopButton}
          <button id="steps-controls-expand" type="button" aria-label="Show controls" className={ROUND} onClick={() => setMode("pill")}>
            <ChevronDown id="steps-controls-expand-icon" className="size-3.5" aria-hidden />
          </button>
        </div>
      </div>
    );
  }

  return (
    <div id="steps-controls" className="flex h-full flex-col items-center bg-transparent p-1">
      <div id="steps-controls-panel" className="flex w-full flex-col gap-1.5 rounded-3xl bg-zinc-950/95 px-2 py-1 text-zinc-100 shadow-lg ring-1 ring-white/10">
        <div id="steps-controls-row" className="flex h-10 items-center gap-1.5">
          <span id="steps-controls-counter-wrap" className="pl-1.5">
            {counter}
          </span>
          <span id="steps-controls-last" className="min-w-0 flex-1 truncate text-[11px] text-zinc-400" title={status.last}>
            {stopping ? "Saving…" : paused ? "Paused. Nothing is recorded." : status.last || "Click, type, or open something."}
          </span>
          <button
            id="steps-controls-pause"
            type="button"
            className={ROUND}
            aria-label={paused ? "Resume" : "Pause"}
            title={paused ? "Resume" : "Pause"}
            disabled={stopping}
            onClick={() => act(paused ? stepsResume : stepsPause)}
          >
            {paused ? <Play id="steps-controls-pause-icon" className="size-3.5" aria-hidden /> : <Pause id="steps-controls-pause-icon" className="size-3.5" aria-hidden />}
          </button>
          <button
            id="steps-controls-comment"
            type="button"
            className={cn(ROUND, mode === "comment" && "bg-zinc-800 text-sky-300")}
            aria-label="Add a comment"
            title="Add a comment"
            aria-pressed={mode === "comment"}
            disabled={!recording}
            onClick={() => setMode(mode === "comment" ? "pill" : "comment")}
          >
            <MessageSquarePlus id="steps-controls-comment-icon" className="size-3.5" aria-hidden />
          </button>
          <button
            id="steps-controls-shot"
            type="button"
            className={ROUND}
            aria-label="Add a screenshot"
            title="Add a screenshot of the screen as it is now"
            disabled={!recording}
            onClick={() => act(stepsAddScreenshot)}
          >
            <Camera id="steps-controls-shot-icon" className="size-3.5" aria-hidden />
          </button>
          <button
            id="steps-controls-mask"
            type="button"
            className={cn(ROUND, status.masked && "text-amber-300")}
            aria-label={status.masked ? "Record what is typed" : "Hide what is typed"}
            title={status.masked ? "Typing is hidden. Click to record what is typed." : "Hide what is typed"}
            aria-pressed={status.masked}
            onClick={() => act(() => stepsSetMask(!status.masked))}
          >
            {status.masked ? <EyeOff id="steps-controls-mask-icon" className="size-3.5" aria-hidden /> : <Eye id="steps-controls-mask-icon" className="size-3.5" aria-hidden />}
          </button>
          {stopButton}
          <button id="steps-controls-hide" type="button" aria-label="Make the controls smaller" title="Make the controls smaller" className={ROUND} onClick={() => setMode("hidden")}>
            <ChevronUp id="steps-controls-hide-icon" className="size-3.5" aria-hidden />
          </button>
        </div>
        {mode === "comment" ? (
          <div id="steps-controls-comment-box" className="flex flex-col gap-1.5 px-1 pb-1.5">
            <textarea
              id="steps-controls-comment-input"
              autoFocus
              rows={2}
              value={comment}
              placeholder="What should someone know at this point? Enter adds it."
              aria-label="Comment"
              className="w-full resize-none rounded-xl border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-sky-500 focus:outline-none"
              onChange={(event) => setComment(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.shiftKey) {
                  event.preventDefault();
                  sendComment();
                } else if (event.key === "Escape") {
                  setComment("");
                  setMode("pill");
                }
              }}
            />
            <div id="steps-controls-comment-actions" className="flex justify-end gap-1.5">
              <button
                id="steps-controls-comment-cancel"
                type="button"
                className="h-6 rounded-full px-2.5 text-xs text-zinc-300 hover:bg-zinc-800"
                onClick={() => {
                  setComment("");
                  setMode("pill");
                }}
              >
                Cancel
              </button>
              <button
                id="steps-controls-comment-add"
                type="button"
                disabled={!recording || !comment.trim()}
                className="h-6 rounded-full bg-sky-600 px-3 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-40"
                onClick={sendComment}
              >
                Add comment
              </button>
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
