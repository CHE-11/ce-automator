import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import {
  ArrowUpRight,
  ChevronLeft,
  ChevronRight,
  Grid3x3,
  MousePointer2,
  Square,
  Trash2,
  Type,
  Undo2,
  X,
  Crosshair,
  Eraser,
  type LucideIcon,
} from "lucide-react";
import type { Step, StepAnnotation, StepAnnotationKind } from "@type/browser";
import { cn } from "@/lib/cn";
import { messageOf } from "@/lib/message";
import { Button } from "@/components/Button";
import { StepPicture } from "./StepPicture";
import { ANNOTATION_COLORS, KIND_ICONS, KIND_LABELS, annotationId, clock } from "@/lib/steps-format";

type Tool = "select" | StepAnnotationKind;

const TOOLS: { id: Tool; label: string; key: string; icon: LucideIcon }[] = [
  { id: "select", label: "Select and move", key: "V", icon: MousePointer2 },
  { id: "arrow", label: "Arrow", key: "A", icon: ArrowUpRight },
  { id: "box", label: "Box", key: "R", icon: Square },
  { id: "text", label: "Text", key: "T", icon: Type },
  { id: "blur", label: "Hide (blur)", key: "B", icon: Grid3x3 },
];

type StepViewerProps = {
  sessionId: string;
  steps: Step[];
  index: number;
  color: string;
  onIndex: (index: number) => void;
  onClose: () => void;
  onSaveAnnotations: (stepId: string, annotations: StepAnnotation[]) => Promise<void>;
};

export function StepViewer({ sessionId, steps, index, color, onIndex, onClose, onSaveAnnotations }: StepViewerProps) {
  const [tool, setTool] = useState<Tool>("select");
  const [paint, setPaint] = useState(ANNOTATION_COLORS[0]);
  const [highlight, setHighlight] = useState(true);
  const step = steps[index];
  const number = index + 1;

  useEffect(() => {
    const previous = document.title;
    document.title = `Step ${number} - Steps Recorder`;
    return () => {
      document.title = previous;
    };
  }, [number]);

  if (!step) return null;
  const Icon = KIND_ICONS[step.kind] ?? KIND_ICONS.comment;

  return (
    <div id="steps-viewer" role="dialog" aria-modal="true" aria-label={`Step ${number}`} className="fixed inset-0 z-50 flex flex-col bg-zinc-950/95 backdrop-blur-sm">
      <header id="steps-viewer-header" className="flex items-center gap-3 border-b border-zinc-800 px-4 py-2">
        <span id="steps-viewer-number" className="inline-flex h-7 min-w-7 items-center justify-center rounded-full px-2 text-sm font-semibold text-white" style={{ background: color }}>
          {number}
        </span>
        <div id="steps-viewer-heading" className="min-w-0 flex-1">
          <p id="steps-viewer-description" className="truncate text-sm font-medium text-zinc-100">
            {step.description}
          </p>
          <p id="steps-viewer-meta" className="flex items-center gap-1.5 truncate text-xs text-zinc-400">
            <Icon id="steps-viewer-kind-icon" className="size-3.5 shrink-0" aria-hidden />
            {KIND_LABELS[step.kind]} · +{clock(step.at)}
            {step.app ? ` · ${step.app}` : ""}
            {step.window && step.window !== step.app ? ` · ${step.window}` : ""}
          </p>
        </div>
        <span id="steps-viewer-position" className="text-xs text-zinc-500 tabular-nums">
          {number} of {steps.length}
        </span>
        <Button id="steps-viewer-previous" variant="ghost" size="sm" aria-label="Previous step" disabled={index === 0} onClick={() => onIndex(index - 1)}>
          <ChevronLeft id="steps-viewer-previous-icon" className="size-4" aria-hidden />
        </Button>
        <Button id="steps-viewer-next" variant="ghost" size="sm" aria-label="Next step" disabled={index >= steps.length - 1} onClick={() => onIndex(index + 1)}>
          <ChevronRight id="steps-viewer-next-icon" className="size-4" aria-hidden />
        </Button>
        <Button id="steps-viewer-close" variant="ghost" size="sm" aria-label="Close" onClick={onClose}>
          <X id="steps-viewer-close-icon" className="size-4" aria-hidden />
        </Button>
      </header>
      {step.image ? (
        <AnnotationStage
          key={step.id}
          sessionId={sessionId}
          step={step}
          number={number}
          color={color}
          tool={tool}
          paint={paint}
          highlight={highlight}
          onTool={setTool}
          onPaint={setPaint}
          onHighlight={setHighlight}
          onPrevious={() => onIndex(Math.max(0, index - 1))}
          onNext={() => onIndex(Math.min(steps.length - 1, index + 1))}
          onClose={onClose}
          onSave={(annotations) => onSaveAnnotations(step.id, annotations)}
        />
      ) : (
        <TextOnly step={step} onPrevious={() => onIndex(Math.max(0, index - 1))} onNext={() => onIndex(Math.min(steps.length - 1, index + 1))} onClose={onClose} />
      )}
    </div>
  );
}

function TextOnly({ step, onPrevious, onNext, onClose }: { step: Step; onPrevious: () => void; onNext: () => void; onClose: () => void }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "ArrowLeft") onPrevious();
      else if (event.key === "ArrowRight") onNext();
      else if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, onNext, onPrevious]);

  return (
    <div id="steps-viewer-text" className="flex flex-1 items-center justify-center p-8">
      <blockquote id="steps-viewer-text-quote" className="max-w-2xl rounded-lg border border-zinc-800 bg-zinc-900 px-6 py-5 text-lg whitespace-pre-wrap text-zinc-100">
        {step.text || step.description}
      </blockquote>
    </div>
  );
}

type Gesture =
  | { mode: "draw"; shape: StepAnnotation }
  | { mode: "move"; id: string; startX: number; startY: number; origin: StepAnnotation };

type StageProps = {
  sessionId: string;
  step: Step;
  number: number;
  color: string;
  tool: Tool;
  paint: string;
  highlight: boolean;
  onTool: (tool: Tool) => void;
  onPaint: (color: string) => void;
  onHighlight: (on: boolean) => void;
  onPrevious: () => void;
  onNext: () => void;
  onClose: () => void;
  onSave: (annotations: StepAnnotation[]) => Promise<void>;
};

function AnnotationStage({
  sessionId,
  step,
  number,
  color,
  tool,
  paint,
  highlight,
  onTool,
  onPaint,
  onHighlight,
  onPrevious,
  onNext,
  onClose,
  onSave,
}: StageProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const surfaceRef = useRef<HTMLDivElement>(null);
  const gesture = useRef<Gesture | null>(null);
  const [fit, setFit] = useState({ width: 0, height: 0 });
  const [shapes, setShapes] = useState<StepAnnotation[]>(step.annotations);
  const [history, setHistory] = useState<StepAnnotation[][]>([]);
  const [draft, setDraft] = useState<StepAnnotation | null>(null);
  const [selected, setSelected] = useState("");
  const [typing, setTyping] = useState<{ id: string; text: string } | null>(null);
  const [saveError, setSaveError] = useState("");

  const ratio = (step.width || 16) / (step.height || 9);
  const pictureWidth = Math.max(0, Math.min(fit.width, fit.height * ratio));

  useLayoutEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const measure = () => setFit({ width: stage.clientWidth - 32, height: stage.clientHeight - 32 });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    return () => observer.disconnect();
  }, []);

  const commit = useCallback(
    (next: StepAnnotation[]) => {
      setHistory((past) => [...past.slice(-49), shapes]);
      setShapes(next);
      setSaveError("");
      void onSave(next).catch((caught: unknown) => setSaveError(messageOf(caught)));
    },
    [onSave, shapes],
  );

  const undo = useCallback(() => {
    const previous = history[history.length - 1];
    if (!previous) return;
    setHistory(history.slice(0, -1));
    setShapes(previous);
    setSelected("");
    void onSave(previous).catch((caught: unknown) => setSaveError(messageOf(caught)));
  }, [history, onSave]);

  const remove = useCallback(
    (id: string) => {
      if (!id) return;
      commit(shapes.filter((shape) => shape.id !== id));
      setSelected("");
    },
    [commit, shapes],
  );

  const finishTyping = useCallback(
    (keep: boolean) => {
      if (!typing) return;
      const text = typing.text.trim();
      const exists = shapes.some((shape) => shape.id === typing.id);
      setTyping(null);
      if (!keep) {
        if (!exists) setDraft(null);
        return;
      }
      if (exists) {
        if (!text) {
          remove(typing.id);
          return;
        }
        commit(shapes.map((shape) => (shape.id === typing.id ? { ...shape, text } : shape)));
        return;
      }
      if (draft && text) {
        commit([...shapes, { ...draft, text }]);
        setSelected(draft.id);
      }
      setDraft(null);
    },
    [commit, draft, remove, shapes, typing],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (typing) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
      const key = event.key.toLowerCase();
      if ((event.ctrlKey || event.metaKey) && key === "z") {
        event.preventDefault();
        undo();
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (event.key === "ArrowLeft") onPrevious();
      else if (event.key === "ArrowRight") onNext();
      else if (event.key === "Escape") {
        if (selected) setSelected("");
        else if (tool !== "select") onTool("select");
        else onClose();
      } else if (event.key === "Delete" || event.key === "Backspace") remove(selected);
      else if (key === "h") onHighlight(!highlight);
      else {
        const picked = TOOLS.find((item) => item.key.toLowerCase() === key);
        if (picked) onTool(picked.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [highlight, onClose, onHighlight, onNext, onPrevious, onTool, remove, selected, tool, typing, undo]);

  const pointOf = (event: ReactPointerEvent) => {
    const box = surfaceRef.current?.getBoundingClientRect();
    if (!box || box.width === 0 || box.height === 0) return { x: 0, y: 0, box: null };
    return {
      x: clamp((event.clientX - box.left) / box.width),
      y: clamp((event.clientY - box.top) / box.height),
      box,
    };
  };

  const hitTest = (x: number, y: number, box: DOMRect) => {
    const px = x * box.width;
    const py = y * box.height;
    const scale = box.width / (step.width || 1600);
    const long = Math.max(step.width || 1600, step.height || 900);
    for (let i = shapes.length - 1; i >= 0; i -= 1) {
      const shape = shapes[i];
      const x1 = shape.x1 * box.width;
      const y1 = shape.y1 * box.height;
      const x2 = shape.x2 * box.width;
      const y2 = shape.y2 * box.height;
      if (shape.kind === "arrow") {
        if (distanceToSegment(px, py, x1, y1, x2, y2) <= 9) return shape;
      } else if (shape.kind === "text") {
        const font = Math.max(12, long * 0.02) * scale;
        const width = Math.max(30, (shape.text.length || 4) * font * 0.56);
        if (px >= x1 - 4 && px <= x1 + width + 4 && py >= y1 - 4 && py <= y1 + font * 1.3) return shape;
      } else if (px >= Math.min(x1, x2) - 6 && px <= Math.max(x1, x2) + 6 && py >= Math.min(y1, y2) - 6 && py <= Math.max(y1, y2) + 6) {
        return shape;
      }
    }
    return null;
  };

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    if (typing) {
      finishTyping(true);
      return;
    }
    const { x, y, box } = pointOf(event);
    if (!box) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    if (tool === "select") {
      const hit = hitTest(x, y, box);
      setSelected(hit?.id ?? "");
      if (hit) gesture.current = { mode: "move", id: hit.id, startX: x, startY: y, origin: hit };
      return;
    }
    const shape: StepAnnotation = { id: annotationId(), kind: tool, x1: x, y1: y, x2: x, y2: y, color: paint, text: "" };
    if (tool === "text") {
      setDraft(shape);
      setTyping({ id: shape.id, text: "" });
      return;
    }
    gesture.current = { mode: "draw", shape };
    setDraft(shape);
  };

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const current = gesture.current;
    if (!current) return;
    const { x, y } = pointOf(event);
    if (current.mode === "draw") {
      const shape = { ...current.shape, x2: x, y2: y };
      current.shape = shape;
      setDraft(shape);
      return;
    }
    const dx = x - current.startX;
    const dy = y - current.startY;
    const origin = current.origin;
    const moved = {
      ...origin,
      x1: clamp(origin.x1 + dx),
      y1: clamp(origin.y1 + dy),
      x2: clamp(origin.x2 + dx),
      y2: clamp(origin.y2 + dy),
    };
    setDraft(moved);
  };

  const onPointerUp = () => {
    const current = gesture.current;
    gesture.current = null;
    if (!current) return;
    if (current.mode === "draw") {
      const shape = current.shape;
      setDraft(null);
      if (Math.abs(shape.x2 - shape.x1) < 0.006 && Math.abs(shape.y2 - shape.y1) < 0.006) return;
      commit([...shapes, shape]);
      setSelected(shape.id);
      return;
    }
    if (draft && draft.id === current.id && (draft.x1 !== current.origin.x1 || draft.y1 !== current.origin.y1)) {
      commit(shapes.map((shape) => (shape.id === current.id ? draft : shape)));
    }
    setDraft(null);
  };

  const onDoubleClick = (event: ReactMouseEvent<HTMLDivElement>) => {
    const box = surfaceRef.current?.getBoundingClientRect();
    if (!box) return;
    const x = clamp((event.clientX - box.left) / box.width);
    const y = clamp((event.clientY - box.top) / box.height);
    const hit = hitTest(x, y, box);
    if (hit?.kind === "text") {
      setSelected(hit.id);
      setTyping({ id: hit.id, text: hit.text });
    }
  };

  const shown = draft
    ? shapes.some((shape) => shape.id === draft.id)
      ? shapes.map((shape) => (shape.id === draft.id ? draft : shape))
      : draft.kind === "text"
        ? shapes
        : [...shapes, draft]
    : shapes;
  const selectedShape = shapes.find((shape) => shape.id === selected);
  const typingShape = typing ? (shapes.find((shape) => shape.id === typing.id) ?? draft) : null;

  return (
    <>
      <div id="steps-viewer-stage" ref={stageRef} className="relative flex min-h-0 flex-1 items-center justify-center p-4">
        {pictureWidth > 0 ? (
          <StepPicture
            id="steps-viewer-picture"
            sessionId={sessionId}
            step={step}
            size="image"
            color={color}
            highlight={highlight}
            number={number}
            annotations={shown}
            selected={selected}
            width={pictureWidth}
            className="rounded-md shadow-2xl ring-1 ring-white/10"
          >
            <div
              id="steps-viewer-surface"
              ref={surfaceRef}
              className={cn("absolute inset-0", tool === "select" ? "cursor-default" : tool === "text" ? "cursor-text" : "cursor-crosshair")}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
              onDoubleClick={onDoubleClick}
            />
            {typing && typingShape ? (
              <input
                id="steps-viewer-text-input"
                autoFocus
                value={typing.text}
                placeholder="Type, then press Enter"
                className="absolute z-10 h-8 min-w-48 rounded border border-sky-400 bg-zinc-950/90 px-2 text-sm text-zinc-100 outline-none"
                style={{ left: `${typingShape.x1 * 100}%`, top: `${typingShape.y1 * 100}%`, color: typingShape.color }}
                onChange={(event) => setTyping({ ...typing, text: event.target.value })}
                onKeyDown={(event) => {
                  if (event.key === "Enter") finishTyping(true);
                  else if (event.key === "Escape") finishTyping(false);
                  event.stopPropagation();
                }}
                onBlur={() => finishTyping(true)}
              />
            ) : null}
          </StepPicture>
        ) : null}
      </div>
      <footer id="steps-viewer-toolbar" className="flex flex-wrap items-center gap-2 border-t border-zinc-800 px-4 py-2">
        <div id="steps-viewer-tools" role="radiogroup" aria-label="Drawing tool" className="inline-flex rounded-md border border-zinc-700 bg-zinc-900 p-0.5">
          {TOOLS.map((item) => {
            const ToolIcon = item.icon;
            return (
              <button
                id={`steps-viewer-tool-${item.id}`}
                key={item.id}
                type="button"
                role="radio"
                aria-checked={tool === item.id}
                title={`${item.label} (${item.key})`}
                aria-label={item.label}
                className={cn("inline-flex size-7 items-center justify-center rounded text-zinc-300", tool === item.id ? "bg-zinc-700 text-white" : "hover:bg-zinc-800")}
                onClick={() => onTool(item.id)}
              >
                <ToolIcon id={`steps-viewer-tool-${item.id}-icon`} className="size-4" aria-hidden />
              </button>
            );
          })}
        </div>
        <div id="steps-viewer-colors" className="flex items-center gap-1" role="radiogroup" aria-label="Color">
          {ANNOTATION_COLORS.map((value) => (
            <button
              id={`steps-viewer-color-${value.slice(1)}`}
              key={value}
              type="button"
              role="radio"
              aria-checked={paint === value}
              aria-label={value}
              className={cn("size-5 rounded-full ring-1 ring-white/25 ring-offset-2 ring-offset-zinc-950", paint === value && "ring-2 ring-sky-300")}
              style={{ background: value }}
              onClick={() => {
                onPaint(value);
                if (selectedShape && selectedShape.kind !== "blur") {
                  commit(shapes.map((shape) => (shape.id === selectedShape.id ? { ...shape, color: value } : shape)));
                }
              }}
            />
          ))}
        </div>
        <span id="steps-viewer-divider" className="mx-1 h-5 w-px bg-zinc-800" />
        <Button id="steps-viewer-highlight" variant={highlight ? "secondary" : "ghost"} size="sm" aria-pressed={highlight} title="Show the click highlight (H)" onClick={() => onHighlight(!highlight)}>
          <Crosshair id="steps-viewer-highlight-icon" className="size-3.5" aria-hidden />
          Highlight
        </Button>
        <Button id="steps-viewer-undo" variant="ghost" size="sm" disabled={history.length === 0} title="Undo (Ctrl+Z)" onClick={undo}>
          <Undo2 id="steps-viewer-undo-icon" className="size-3.5" aria-hidden />
          Undo
        </Button>
        <Button id="steps-viewer-delete-shape" variant="ghost" size="sm" disabled={!selected} title="Delete the selected mark (Delete)" onClick={() => remove(selected)}>
          <Trash2 id="steps-viewer-delete-shape-icon" className="size-3.5" aria-hidden />
          Delete mark
        </Button>
        <Button id="steps-viewer-clear" variant="ghost" size="sm" disabled={shapes.length === 0} onClick={() => commit([])}>
          <Eraser id="steps-viewer-clear-icon" className="size-3.5" aria-hidden />
          Clear all
        </Button>
        <p id="steps-viewer-hint" className="ml-auto text-xs text-zinc-500">
          {saveError ? (
            <span id="steps-viewer-save-error" className="text-amber-300">
              {saveError}
            </span>
          ) : tool === "blur" ? (
            "Drag over anything private. Exports pixelate it for good."
          ) : tool === "text" ? (
            "Click where the text goes. Double-click a label to change it."
          ) : (
            "Marks save as you draw. ← → change steps."
          )}
        </p>
      </footer>
    </>
  );
}

function clamp(value: number) {
  return Math.min(1, Math.max(0, value));
}

function distanceToSegment(px: number, py: number, x1: number, y1: number, x2: number, y2: number) {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const length = dx * dx + dy * dy;
  const t = length === 0 ? 0 : Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / length));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}
