import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Pause, Play, X } from "lucide-react";
import type { Step } from "@type/browser";
import { cn } from "@/lib/cn";
import { Button } from "@/components/Button";
import { SETTING_SELECT } from "./StepsFields";
import { StepPicture } from "./StepPicture";
import { KIND_ICONS } from "@/lib/steps-format";

const SPEEDS = [3, 5, 8, 12];

type StepsSlideshowProps = {
  sessionId: string;
  title: string;
  steps: Step[];
  color: string;
  start: number;
  onClose: () => void;
};

export function StepsSlideshow({ sessionId, title, steps, color, start, onClose }: StepsSlideshowProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const [index, setIndex] = useState(Math.min(start, Math.max(0, steps.length - 1)));
  const [playing, setPlaying] = useState(true);
  const [seconds, setSeconds] = useState(5);
  const [fit, setFit] = useState({ width: 0, height: 0 });
  const step = steps[index];
  const last = steps.length - 1;

  useEffect(() => {
    const previous = document.title;
    document.title = `${title} - Slideshow`;
    return () => {
      document.title = previous;
    };
  }, [title]);

  useLayoutEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const measure = () => setFit({ width: stage.clientWidth - 48, height: stage.clientHeight - 24 });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!playing) return;
    const timer = window.setTimeout(() => {
      if (index >= last) setPlaying(false);
      else setIndex(index + 1);
    }, seconds * 1000);
    return () => window.clearTimeout(timer);
  }, [index, last, playing, seconds]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "ArrowRight" || event.key === "PageDown") setIndex((current) => Math.min(last, current + 1));
      else if (event.key === "ArrowLeft" || event.key === "PageUp") setIndex((current) => Math.max(0, current - 1));
      else if (event.key === "Home") setIndex(0);
      else if (event.key === "End") setIndex(last);
      else if (event.key === " ") {
        event.preventDefault();
        setPlaying((current) => !current);
      } else if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [last, onClose]);

  if (!step) return null;
  const ratio = (step.width || 16) / (step.height || 9);
  const width = Math.max(0, Math.min(fit.width, fit.height * ratio));
  const Icon = KIND_ICONS[step.kind] ?? KIND_ICONS.comment;

  return (
    <div id="steps-slideshow" role="dialog" aria-modal="true" aria-label="Slideshow" className="fixed inset-0 z-50 flex flex-col bg-black">
      <div id="steps-slideshow-stage" ref={stageRef} className="relative flex min-h-0 flex-1 items-center justify-center px-6 pt-6">
        {step.image ? (
          width > 0 ? (
            <StepPicture id="steps-slideshow-picture" sessionId={sessionId} step={step} size="image" color={color} number={index + 1} width={width} className="rounded-md" />
          ) : null
        ) : (
          <blockquote id="steps-slideshow-comment" className="max-w-3xl rounded-xl border border-zinc-800 bg-zinc-900 px-8 py-6 text-2xl whitespace-pre-wrap text-zinc-100">
            {step.text || step.description}
          </blockquote>
        )}
        <button
          id="steps-slideshow-previous-zone"
          type="button"
          aria-label="Previous step"
          className="absolute inset-y-0 left-0 w-1/6 cursor-w-resize opacity-0"
          onClick={() => setIndex(Math.max(0, index - 1))}
        />
        <button
          id="steps-slideshow-next-zone"
          type="button"
          aria-label="Next step"
          className="absolute inset-y-0 right-0 w-1/6 cursor-e-resize opacity-0"
          onClick={() => setIndex(Math.min(last, index + 1))}
        />
      </div>
      <div id="steps-slideshow-caption" className="flex items-start gap-3 px-6 pt-4 pb-2">
        <span id="steps-slideshow-number" className="inline-flex h-8 min-w-8 shrink-0 items-center justify-center rounded-full px-2 text-sm font-bold text-white" style={{ background: color }}>
          {index + 1}
        </span>
        <div id="steps-slideshow-text" className="min-w-0 flex-1">
          <p id="steps-slideshow-description" className="flex items-center gap-2 text-lg text-zinc-50">
            <Icon id="steps-slideshow-kind-icon" className="size-4 shrink-0 text-zinc-400" aria-hidden />
            <span id="steps-slideshow-description-text" className="min-w-0">
              {step.description}
            </span>
          </p>
          {step.note ? (
            <p id="steps-slideshow-note" className="mt-1 text-sm whitespace-pre-wrap text-zinc-400">
              {step.note}
            </p>
          ) : null}
        </div>
      </div>
      <div id="steps-slideshow-progress" className="mx-6 flex h-1 gap-0.5" aria-hidden>
        {steps.map((item, position) => (
          <button
            id={`steps-slideshow-progress-${item.id}`}
            key={item.id}
            type="button"
            tabIndex={-1}
            className={cn("h-full flex-1 rounded-full", position <= index ? "" : "bg-zinc-800")}
            style={position <= index ? { background: color } : undefined}
            onClick={() => setIndex(position)}
          />
        ))}
      </div>
      <footer id="steps-slideshow-controls" className="flex items-center gap-2 px-6 py-3">
        <Button id="steps-slideshow-previous" variant="ghost" size="sm" aria-label="Previous step" disabled={index === 0} onClick={() => setIndex(index - 1)}>
          <ChevronLeft id="steps-slideshow-previous-icon" className="size-4" aria-hidden />
        </Button>
        <Button id="steps-slideshow-play" variant="secondary" size="sm" onClick={() => setPlaying(!playing)}>
          {playing ? <Pause id="steps-slideshow-play-icon" className="size-3.5" aria-hidden /> : <Play id="steps-slideshow-play-icon" className="size-3.5" aria-hidden />}
          {playing ? "Pause" : "Play"}
        </Button>
        <Button id="steps-slideshow-next" variant="ghost" size="sm" aria-label="Next step" disabled={index >= last} onClick={() => setIndex(index + 1)}>
          <ChevronRight id="steps-slideshow-next-icon" className="size-4" aria-hidden />
        </Button>
        <select
          id="steps-slideshow-speed"
          aria-label="Seconds per step"
          className={SETTING_SELECT}
          value={seconds}
          onChange={(event) => setSeconds(Number(event.target.value))}
        >
          {SPEEDS.map((value) => (
            <option id={`steps-slideshow-speed-${value}`} key={value} value={value}>
              {value} s per step
            </option>
          ))}
        </select>
        <span id="steps-slideshow-position" className="ml-2 text-sm text-zinc-400 tabular-nums">
          {index + 1} / {steps.length}
        </span>
        <span id="steps-slideshow-title" className="ml-auto truncate text-sm text-zinc-500">
          {title}
        </span>
        <Button id="steps-slideshow-close" variant="ghost" size="sm" aria-label="Close slideshow" onClick={onClose}>
          <X id="steps-slideshow-close-icon" className="size-4" aria-hidden />
        </Button>
      </footer>
    </div>
  );
}
