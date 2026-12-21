import { useEffect, useState } from "react";
import {
  AppWindow,
  Camera,
  Keyboard,
  MessageSquare,
  Mouse,
  MousePointer2,
  MousePointerClick,
  Move,
  TextCursorInput,
  type LucideIcon,
} from "lucide-react";
import type { Step, StepAnnotation, StepEdit, StepKind } from "@type/browser";
import { stepsImage } from "@/lib/browser-client";

/** `m:ss` from milliseconds, or `h:mm:ss` past an hour. */
export function clock(ms: number) {
  const total = Math.max(0, Math.round(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = (total % 60).toString().padStart(2, "0");
  return hours > 0 ? `${hours}:${minutes.toString().padStart(2, "0")}:${seconds}` : `${minutes}:${seconds}`;
}

/** "45 seconds", "3 minutes 10 seconds", "1 hour 4 minutes". */
export function spoken(ms: number) {
  const total = Math.max(0, Math.round(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const part = (value: number, unit: string) => `${value} ${unit}${value === 1 ? "" : "s"}`;
  if (hours > 0) return minutes > 0 ? `${part(hours, "hour")} ${part(minutes, "minute")}` : part(hours, "hour");
  if (minutes > 0) return seconds > 0 ? `${part(minutes, "minute")} ${part(seconds, "second")}` : part(minutes, "minute");
  return part(seconds, "second");
}

export function dateLabel(ms: number) {
  return new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

export const KIND_LABELS: Record<StepKind, string> = {
  click: "Click",
  doubleClick: "Double-click",
  rightClick: "Right-click",
  middleClick: "Middle-click",
  drag: "Drag",
  scroll: "Scroll",
  type: "Typing",
  keys: "Keys",
  focus: "Window",
  comment: "Comment",
  screenshot: "Screenshot",
};

export const KIND_ICONS: Record<StepKind, LucideIcon> = {
  click: MousePointerClick,
  doubleClick: MousePointerClick,
  rightClick: MousePointer2,
  middleClick: MousePointer2,
  drag: Move,
  scroll: Mouse,
  type: TextCursorInput,
  keys: Keyboard,
  focus: AppWindow,
  comment: MessageSquare,
  screenshot: Camera,
};

/** Filters on the session page. Each one covers one or more step kinds. */
export const KIND_FILTERS: { id: string; label: string; kinds: StepKind[] }[] = [
  { id: "clicks", label: "Clicks", kinds: ["click", "doubleClick", "rightClick", "middleClick", "drag"] },
  { id: "typing", label: "Typing", kinds: ["type", "keys"] },
  { id: "scrolls", label: "Scrolls", kinds: ["scroll"] },
  { id: "windows", label: "Windows", kinds: ["focus"] },
  { id: "comments", label: "Comments", kinds: ["comment", "screenshot"] },
];

export function editOf(step: Step): StepEdit {
  return {
    id: step.id,
    description: step.description,
    edited: step.edited,
    note: step.note,
    annotations: step.annotations,
  };
}

export function annotationId() {
  return `a${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

export function hasRedactions(annotations: StepAnnotation[]) {
  return annotations.some((annotation) => annotation.kind === "blur");
}

export const ANNOTATION_COLORS = ["#ef4444", "#f97316", "#facc15", "#22c55e", "#0ea5e9", "#a855f7", "#f5f5f5", "#171717"];

const THUMB_LIMIT = 400;
const IMAGE_LIMIT = 12;
const thumbs = new Map<string, Promise<string>>();
const images = new Map<string, Promise<string>>();

function loadImage(session: string, file: string) {
  const cache = file.startsWith("thumb-") ? thumbs : images;
  const limit = cache === thumbs ? THUMB_LIMIT : IMAGE_LIMIT;
  const key = `${session}/${file}`;
  const cached = cache.get(key);
  if (cached) {
    cache.delete(key);
    cache.set(key, cached);
    return cached;
  }
  const pending = stepsImage(session, file);
  pending.catch(() => cache.delete(key));
  cache.set(key, pending);
  while (cache.size > limit) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
  return pending;
}

/** Drops cached pictures of a session that was deleted or changed on disk. */
export function forgetImages(session: string) {
  for (const cache of [thumbs, images]) {
    for (const key of [...cache.keys()]) {
      if (key.startsWith(`${session}/`)) cache.delete(key);
    }
  }
}

/** A data URL for one picture in a session folder. Empty while it loads or when there is none. */
export function useStepImage(session: string, file: string) {
  const key = file ? `${session}/${file}` : "";
  const [loaded, setLoaded] = useState<{ key: string; url: string }>({ key: "", url: "" });

  useEffect(() => {
    if (!key) return;
    let live = true;
    loadImage(session, file)
      .then((url) => {
        if (live) setLoaded({ key, url });
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [key, session, file]);

  return loaded.key === key ? loaded.url : "";
}
