import { useId, type ReactNode } from "react";
import { ImageOff } from "lucide-react";
import type { Step, StepAnnotation } from "@type/browser";
import { cn } from "@/lib/cn";
import { useStepImage } from "@/lib/steps-format";

type StepPictureProps = {
  id: string;
  sessionId: string;
  step: Step;
  /** `thumb` for lists, `image` for the full screenshot. */
  size: "thumb" | "image";
  color: string;
  highlight?: boolean;
  /** Shown in a badge next to the click. */
  number?: number;
  /** Overrides the saved annotations, for a drawing in progress. */
  annotations?: StepAnnotation[];
  selected?: string;
  /** Pixel width. The picture fills its parent's width without it. */
  width?: number;
  className?: string;
  children?: ReactNode;
};

const FALLBACK = { width: 1600, height: 900 };

export function StepPicture({
  id,
  sessionId,
  step,
  size,
  color,
  highlight = true,
  number,
  annotations,
  selected,
  width,
  className,
  children,
}: StepPictureProps) {
  const file = size === "thumb" ? step.thumb || step.image : step.image;
  const url = useStepImage(sessionId, file);
  const w = step.width || FALLBACK.width;
  const h = step.height || FALLBACK.height;
  const shapes = annotations ?? step.annotations;

  return (
    <div
      id={id}
      className={cn("relative overflow-hidden bg-zinc-950 select-none", width === undefined && "w-full", className)}
      style={{ aspectRatio: `${w} / ${h}`, width }}
    >
      {url ? (
        <img id={`${id}-image`} src={url} alt="" draggable={false} className="absolute inset-0 size-full object-fill" />
      ) : (
        <div id={`${id}-loading`} className="absolute inset-0 flex items-center justify-center text-zinc-600">
          {file ? (
            <span id={`${id}-loading-pulse`} className="size-full animate-pulse bg-zinc-900" />
          ) : (
            <ImageOff id={`${id}-loading-icon`} className="size-5" aria-hidden />
          )}
        </div>
      )}
      {shapes
        .filter((shape) => shape.kind === "blur")
        .map((shape) => (
          <div
            id={`${id}-blur-${shape.id}`}
            key={shape.id}
            className="absolute"
            style={{
              ...boxStyle(shape),
              backdropFilter: `blur(${size === "thumb" ? 4 : 10}px)`,
              background: "rgba(24, 24, 27, 0.25)",
            }}
          />
        ))}
      <Overlay
        id={id}
        step={step}
        width={w}
        height={h}
        color={color}
        highlight={highlight}
        number={number}
        annotations={shapes}
        selected={selected}
      />
      {children}
    </div>
  );
}

function boxStyle(shape: StepAnnotation) {
  const left = Math.min(shape.x1, shape.x2);
  const top = Math.min(shape.y1, shape.y2);
  return {
    left: `${left * 100}%`,
    top: `${top * 100}%`,
    width: `${Math.abs(shape.x2 - shape.x1) * 100}%`,
    height: `${Math.abs(shape.y2 - shape.y1) * 100}%`,
  };
}

type OverlayProps = {
  id: string;
  step: Step;
  width: number;
  height: number;
  color: string;
  highlight: boolean;
  number?: number;
  annotations: StepAnnotation[];
  selected?: string;
};

function Overlay({ id, step, width, height, color, highlight, number, annotations, selected }: OverlayProps) {
  const markerBase = useId().replace(/:/g, "");
  const long = Math.max(width, height);
  const ring = Math.max(10, long * 0.016);
  const click = step.click;
  const drag = step.dragTo;
  const target = step.target;
  const shownColors = [...new Set([color, ...annotations.filter((shape) => shape.kind === "arrow").map((shape) => shape.color)])];

  return (
    <svg
      id={`${id}-overlay`}
      className="pointer-events-none absolute inset-0 size-full"
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio="none"
      aria-hidden
    >
      <defs id={`${id}-defs`}>
        {shownColors.map((value) => (
          <marker
            id={`${markerBase}-${value.slice(1)}`}
            key={value}
            viewBox="0 0 10 10"
            refX="7"
            refY="5"
            markerWidth="4"
            markerHeight="4"
            orient="auto-start-reverse"
          >
            <path id={`${id}-marker-${value.slice(1)}-path`} d="M 0 0 L 10 5 L 0 10 z" fill={value} />
          </marker>
        ))}
      </defs>
      {highlight && target ? (
        <rect
          id={`${id}-target`}
          x={target.x * width}
          y={target.y * height}
          width={target.width * width}
          height={target.height * height}
          rx={long * 0.003}
          fill={color}
          fillOpacity={0.08}
          stroke={color}
          strokeWidth={Math.max(2, long * 0.0028)}
        />
      ) : null}
      {highlight && click && drag ? (
        <line
          id={`${id}-drag`}
          x1={click.x * width}
          y1={click.y * height}
          x2={drag.x * width}
          y2={drag.y * height}
          stroke={color}
          strokeWidth={Math.max(2, long * 0.004)}
          strokeLinecap="round"
          markerEnd={`url(#${markerBase}-${color.slice(1)})`}
        />
      ) : null}
      {highlight && click ? (
        <g id={`${id}-click`}>
          <circle
            id={`${id}-click-ring`}
            cx={click.x * width}
            cy={click.y * height}
            r={ring}
            fill={color}
            fillOpacity={0.28}
            stroke={color}
            strokeWidth={Math.max(2, long * 0.0035)}
          />
          <circle id={`${id}-click-dot`} cx={click.x * width} cy={click.y * height} r={Math.max(2, ring * 0.25)} fill={color} />
          {number !== undefined ? (
            <g id={`${id}-badge`}>
              <circle
                id={`${id}-badge-circle`}
                cx={click.x * width + ring * 1.7}
                cy={click.y * height - ring * 1.7}
                r={ring * 0.95}
                fill={color}
                stroke="white"
                strokeWidth={Math.max(1.5, long * 0.0018)}
              />
              <text
                id={`${id}-badge-text`}
                x={click.x * width + ring * 1.7}
                y={click.y * height - ring * 1.7}
                fill="white"
                fontSize={ring * (number > 99 ? 0.75 : 1)}
                fontWeight={700}
                textAnchor="middle"
                dominantBaseline="central"
                fontFamily="Segoe UI, system-ui, sans-serif"
              >
                {number}
              </text>
            </g>
          ) : null}
        </g>
      ) : null}
      {annotations.map((shape) => {
        const x1 = shape.x1 * width;
        const y1 = shape.y1 * height;
        const x2 = shape.x2 * width;
        const y2 = shape.y2 * height;
        const stroke = Math.max(2, long * 0.0045);
        const isSelected = shape.id === selected;
        if (shape.kind === "arrow") {
          return (
            <g id={`${id}-shape-${shape.id}`} key={shape.id}>
              {isSelected ? (
                <line id={`${id}-shape-${shape.id}-glow`} x1={x1} y1={y1} x2={x2} y2={y2} stroke="white" strokeOpacity={0.6} strokeWidth={stroke * 2.6} strokeLinecap="round" />
              ) : null}
              <line
                id={`${id}-shape-${shape.id}-line`}
                x1={x1}
                y1={y1}
                x2={x2}
                y2={y2}
                stroke={shape.color}
                strokeWidth={stroke}
                strokeLinecap="round"
                markerEnd={`url(#${markerBase}-${shape.color.slice(1)})`}
              />
            </g>
          );
        }
        if (shape.kind === "box" || shape.kind === "blur") {
          return (
            <rect
              id={`${id}-shape-${shape.id}`}
              key={shape.id}
              x={Math.min(x1, x2)}
              y={Math.min(y1, y2)}
              width={Math.abs(x2 - x1)}
              height={Math.abs(y2 - y1)}
              rx={long * 0.002}
              fill="none"
              stroke={shape.kind === "blur" ? (isSelected ? "white" : "transparent") : shape.color}
              strokeDasharray={shape.kind === "blur" || isSelected ? `${stroke * 2} ${stroke * 1.5}` : undefined}
              strokeWidth={shape.kind === "blur" ? Math.max(1.5, stroke * 0.6) : stroke}
            />
          );
        }
        const fontSize = Math.max(12, long * 0.02);
        return (
          <text
            id={`${id}-shape-${shape.id}`}
            key={shape.id}
            x={x1}
            y={y1}
            fill={shape.color}
            stroke="rgba(9, 9, 11, 0.85)"
            strokeWidth={fontSize * 0.22}
            paintOrder="stroke"
            strokeLinejoin="round"
            fontSize={fontSize}
            fontWeight={600}
            fontFamily="Segoe UI, system-ui, sans-serif"
            dominantBaseline="hanging"
            textDecoration={isSelected ? "underline" : undefined}
          >
            {shape.text || "Text"}
          </text>
        );
      })}
    </svg>
  );
}
