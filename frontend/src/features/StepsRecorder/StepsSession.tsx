import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  ClipboardCopy,
  Download,
  FolderOpen,
  LayoutGrid,
  List,
  Monitor,
  PlayCircle,
  Search,
  Trash2,
  X,
} from "lucide-react";
import type { Step, StepAnnotation, StepEdit, StepsExportFormat, StepsSessionView } from "@type/browser";
import { showSavedFile as revealPath } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { messageOf } from "@/lib/message";
import {
  chooseStepsExportPath,
  stepsCopyText,
  stepsDelete,
  stepsExport,
  stepsInsertComment,
  stepsRename,
  stepsSession,
  stepsUpdateSession,
} from "@/lib/browser-client";
import { Button } from "@/components/Button";
import { Switch } from "./StepsFields";
import { StepCard, type StepLayout } from "./StepCard";
import { StepsSlideshow } from "./StepsSlideshow";
import { StepViewer } from "./StepViewer";
import { KIND_FILTERS, clock, dateLabel, editOf, forgetImages, spoken } from "@/lib/steps-format";

const LAYOUT_KEY = "ce-automator.steps-layout";

const FORMATS: { id: StepsExportFormat; label: string; description: string }[] = [
  { id: "html", label: "Web page", description: "One .html file with the screenshots inside. Opens in any browser and prints well." },
  { id: "markdown", label: "Markdown", description: "A .md file with a folder of screenshots next to it." },
  { id: "text", label: "Text", description: "Only the written steps, for a ticket or an email." },
  { id: "pdfView", label: "PDF view", description: "One long page of the web page, with the screenshots and steps." },
  { id: "pdfPrint", label: "PDF print", description: "The web page on US Letter sheets, ready to print." },
  { id: "video", label: "Video", description: "An MP4 of the whole recording, with the highlights and annotations drawn on." },
];

const ZIP_FORMAT: { id: StepsExportFormat; label: string; description: string } = {
  id: "zip",
  label: "ZIP",
  description: "A web page, Markdown, text, and every screenshot as a file.",
};

const EXPORT_OPTIONS: { id: "highlight" | "notes" | "systemInfo"; switchId: string; label: string }[] = [
  { id: "highlight", switchId: "highlight", label: "Highlight clicks" },
  { id: "notes", switchId: "notes", label: "Include notes" },
  { id: "systemInfo", switchId: "system", label: "Windows version and screens" },
];

const FORMAT_CARD = "flex w-full shrink-0 flex-col items-start gap-0.5 rounded-md border px-3 py-2 text-left sm:w-[calc(50%-0.25rem)] xl:w-[calc(25%-0.375rem)]";

type StepsSessionProps = {
  sessionId: string;
  /** Changes while this session is still being recorded, so the steps reload. */
  liveTick: number;
  live: boolean;
  onChanged: () => void;
  onDeleted: () => void;
};

export function StepsSession({ sessionId, liveTick, live, onChanged, onDeleted }: StepsSessionProps) {
  const [view, setView] = useState<StepsSessionView | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState<{ text: string; path?: string } | null>(null);
  const [title, setTitle] = useState("");
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("all");
  const [layout, setLayout] = useState<StepLayout>(() => (localStorage.getItem(LAYOUT_KEY) === "grid" ? "grid" : "list"));
  const [summaryOpen, setSummaryOpen] = useState(true);
  const [exportOpen, setExportOpen] = useState(false);
  const [format, setFormat] = useState<StepsExportFormat>("html");
  const [exportOptions, setExportOptions] = useState({ highlight: true, notes: true, systemInfo: true });
  const [exporting, setExporting] = useState(false);
  const [viewer, setViewer] = useState<number | null>(null);
  const [slideshow, setSlideshow] = useState<number | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [dragId, setDragId] = useState("");
  const [overId, setOverId] = useState("");
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const latest = useRef(0);

  const load = useCallback(() => {
    void stepsSession(sessionId)
      .then((next) => {
        setView(next);
        setTitle(next.session.title);
      })
      .catch((caught: unknown) => setError(messageOf(caught)));
  }, [sessionId]);

  useEffect(() => {
    load();
  }, [load, liveTick]);

  useEffect(() => {
    localStorage.setItem(LAYOUT_KEY, layout);
  }, [layout]);

  useEffect(() => {
    if (!confirmDelete) return;
    const timer = window.setTimeout(() => setConfirmDelete(false), 3000);
    return () => window.clearTimeout(timer);
  }, [confirmDelete]);

  const steps = useMemo(() => view?.session.steps ?? [], [view]);
  const color = view?.session.highlightColor || "#f97316";

  const saveSteps = useCallback(
    (next: Step[]) => {
      setView((current) => (current ? { ...current, session: { ...current.session, steps: next } } : current));
      const token = ++latest.current;
      const edits = next.map(editOf);
      queue.current = queue.current
        .catch(() => undefined)
        .then(() => stepsUpdateSession({ id: sessionId, steps: edits }))
        .then((saved) => {
          if (token === latest.current) setView(saved);
          onChanged();
        })
        .catch((caught: unknown) => {
          setError(messageOf(caught));
          load();
        });
      return queue.current.then(() => undefined);
    },
    [load, onChanged, sessionId],
  );

  const editStep = (stepId: string, patch: Partial<StepEdit>) => {
    void saveSteps(
      steps.map((step) => {
        if (step.id !== stepId) return step;
        const next = { ...step, ...patch };
        if (patch.edited === false) next.description = step.description;
        return next;
      }),
    );
  };

  const saveAnnotations = (stepId: string, annotations: StepAnnotation[]) =>
    saveSteps(steps.map((step) => (step.id === stepId ? { ...step, annotations } : step)));

  const moveStep = (stepId: string, delta: number) => {
    const index = steps.findIndex((step) => step.id === stepId);
    const target = index + delta;
    if (index < 0 || target < 0 || target >= steps.length) return;
    const next = [...steps];
    const [moved] = next.splice(index, 1);
    next.splice(target, 0, moved);
    void saveSteps(next);
  };

  const dropOn = (targetId: string) => {
    if (!dragId || dragId === targetId) return;
    const next = steps.filter((step) => step.id !== dragId);
    const moved = steps.find((step) => step.id === dragId);
    const target = next.findIndex((step) => step.id === targetId);
    if (!moved || target < 0) return;
    const from = steps.findIndex((step) => step.id === dragId);
    const to = steps.findIndex((step) => step.id === targetId);
    next.splice(from < to ? target + 1 : target, 0, moved);
    void saveSteps(next);
  };

  const deleteStep = (stepId: string) => {
    forgetImages(sessionId);
    void saveSteps(steps.filter((step) => step.id !== stepId));
  };

  const insertComment = async (afterId: string, text: string) => {
    const index = steps.findIndex((step) => step.id === afterId);
    try {
      const next = await stepsInsertComment(sessionId, index + 1, text);
      setView(next);
      onChanged();
    } catch (caught) {
      setError(messageOf(caught));
    }
  };

  const rename = () => {
    if (!view || title === view.session.title) return;
    void stepsRename(sessionId, title)
      .then((next) => {
        setView(next);
        setTitle(next.session.title);
        onChanged();
      })
      .catch((caught: unknown) => setError(messageOf(caught)));
  };

  const runExport = async () => {
    if (!view) return;
    const path = await chooseStepsExportPath(view.session.title, format);
    if (!path) return;
    setExporting(true);
    setError("");
    setNotice({ text: "Exporting…" });
    try {
      const saved = await stepsExport({ id: sessionId, format, path, ...exportOptions });
      setNotice({ text: `Saved to ${saved}`, path: saved });
      setExportOpen(false);
    } catch (caught) {
      setNotice(null);
      setError(messageOf(caught));
    } finally {
      setExporting(false);
    }
  };

  const copyText = () => {
    void stepsCopyText(sessionId)
      .then(() => setNotice({ text: "The written steps are on the clipboard." }))
      .catch((caught: unknown) => setError(messageOf(caught)));
  };

  const removeSession = () => {
    void stepsDelete(sessionId)
      .then(() => {
        forgetImages(sessionId);
        onDeleted();
      })
      .catch((caught: unknown) => setError(messageOf(caught)));
  };

  const needle = query.trim().toLowerCase();
  const kinds = KIND_FILTERS.find((item) => item.id === filter)?.kinds;
  const visible = steps
    .map((step, index) => ({ step, index }))
    .filter(({ step }) => !kinds || kinds.includes(step.kind))
    .filter(
      ({ step }) =>
        !needle ||
        [step.description, step.note, step.masked ? "" : step.text, step.app, step.window, step.keys].some((value) => value.toLowerCase().includes(needle)),
    );

  const jumpTo = (number: number) => {
    const step = steps[number - 1];
    if (!step) return;
    setFilter("all");
    setQuery("");
    window.requestAnimationFrame(() => document.getElementById(`steps-step-${step.id}`)?.scrollIntoView({ behavior: "smooth", block: "center" }));
  };

  if (!view) {
    return (
      <div id="steps-session-loading" className="flex flex-1 items-center justify-center text-sm text-zinc-500">
        {error || "Loading…"}
      </div>
    );
  }

  const { session, summary } = view;
  const stats: { id: string; label: string; value: string | number }[] = [
    { id: "steps", label: "Steps", value: summary.stepCount },
    { id: "duration", label: "Time", value: clock(summary.durationMs) },
    { id: "clicks", label: "Clicks", value: summary.counts.clicks },
    { id: "typing", label: "Typed", value: summary.counts.typing },
    { id: "keys", label: "Shortcuts", value: summary.counts.keys },
    { id: "scrolls", label: "Scrolls", value: summary.counts.scrolls },
    { id: "switches", label: "Window changes", value: summary.counts.switches },
    { id: "comments", label: "Comments", value: summary.counts.comments + summary.counts.screenshots },
  ];

  return (
    <div id="steps-session" className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div id="steps-session-toolbar" className="flex flex-wrap items-center gap-2 border-b border-zinc-800 px-4 py-2.5">
        <input
          id="steps-session-title"
          className="h-8 min-w-48 flex-1 rounded-md border border-transparent bg-transparent px-2 text-sm font-medium text-zinc-100 hover:border-zinc-700 focus:border-zinc-600 focus:bg-zinc-950"
          value={title}
          aria-label="Session title"
          placeholder={summary.title}
          onChange={(event) => setTitle(event.target.value)}
          onBlur={rename}
          onKeyDown={(event) => {
            if (event.key === "Enter") event.currentTarget.blur();
            if (event.key === "Escape") setTitle(session.title);
          }}
        />
        <Button id="steps-session-play" variant="outline" size="sm" disabled={steps.length === 0} onClick={() => setSlideshow(0)}>
          <PlayCircle id="steps-session-play-icon" className="size-3.5" aria-hidden />
          Slideshow
        </Button>
        <Button id="steps-session-copy" variant="outline" size="sm" onClick={copyText}>
          <ClipboardCopy id="steps-session-copy-icon" className="size-3.5" aria-hidden />
          Copy steps
        </Button>
        <Button id="steps-session-export" variant={exportOpen ? "secondary" : "primary"} size="sm" disabled={live} onClick={() => setExportOpen((open) => !open)}>
          <Download id="steps-session-export-icon" className="size-3.5" aria-hidden />
          Export
        </Button>
        <Button id="steps-session-folder" variant="ghost" size="sm" aria-label="Show the folder" title="Show the folder" onClick={() => void revealPath(view.folder).catch((caught: unknown) => setError(messageOf(caught)))}>
          <FolderOpen id="steps-session-folder-icon" className="size-3.5" aria-hidden />
        </Button>
        {confirmDelete ? (
          <Button id="steps-session-delete-confirm" variant="destructive" size="sm" onClick={removeSession}>
            Delete session
          </Button>
        ) : (
          <Button id="steps-session-delete" variant="ghost" size="sm" aria-label="Delete session" title="Delete session" disabled={live} onClick={() => setConfirmDelete(true)}>
            <Trash2 id="steps-session-delete-icon" className="size-3.5" aria-hidden />
          </Button>
        )}
      </div>
      {exportOpen ? (
        <div id="steps-export" className="flex flex-col gap-3 border-b border-zinc-800 bg-zinc-900/60 px-4 py-3">
          <div id="steps-export-formats" role="radiogroup" aria-label="Export format" className="flex flex-wrap gap-2">
            {[...FORMATS, ZIP_FORMAT].map((item) => (
              <button
                id={`steps-export-format-${item.id}`}
                key={item.id}
                type="button"
                role="radio"
                aria-checked={format === item.id}
                className={cn(
                  FORMAT_CARD,
                  item.id === "zip" && "ml-auto",
                  format === item.id ? "border-sky-500 bg-sky-500/10" : "border-zinc-800 hover:border-zinc-600",
                )}
                onClick={() => setFormat(item.id)}
              >
                <span id={`steps-export-format-${item.id}-label`} className="text-sm font-medium text-zinc-100">
                  {item.label}
                </span>
                <span id={`steps-export-format-${item.id}-description`} className="text-xs text-zinc-400">
                  {item.description}
                </span>
              </button>
            ))}
          </div>
          <div id="steps-export-options" className="flex flex-wrap items-end justify-between gap-4">
            <div id="steps-export-switches" className="flex flex-wrap gap-x-8 gap-y-3">
              {EXPORT_OPTIONS.map((option) => (
                <div id={`steps-export-${option.switchId}`} key={option.id} className="flex flex-col items-center gap-1.5">
                  <Switch
                    id={`steps-export-${option.switchId}-switch`}
                    label={option.label}
                    checked={exportOptions[option.id]}
                    onChange={(checked) => setExportOptions({ ...exportOptions, [option.id]: checked })}
                  />
                  <span id={`steps-export-${option.switchId}-label`} className="max-w-36 text-center text-xs text-zinc-300">
                    {option.label}
                  </span>
                </div>
              ))}
            </div>
            <div id="steps-export-actions" className="flex gap-2">
              <Button id="steps-export-cancel" variant="ghost" size="sm" onClick={() => setExportOpen(false)}>
                Cancel
              </Button>
              <Button id="steps-export-run" variant="primary" size="sm" disabled={exporting} onClick={() => void runExport()}>
                {exporting ? "Exporting…" : "Choose where to save…"}
              </Button>
            </div>
          </div>
          {format !== "text" ? (
            <p id="steps-export-redaction-note" className="text-xs text-zinc-500">
              Hidden areas are pixelated in the exported screenshots. The originals in the session folder stay as they were.
            </p>
          ) : null}
        </div>
      ) : null}
      {error ? (
        <p id="steps-session-error" className="flex items-center gap-2 border-b border-zinc-800 px-4 py-2 text-sm text-amber-300">
          <span id="steps-session-error-text" className="flex-1">
            {error}
          </span>
          <button id="steps-session-error-close" type="button" aria-label="Dismiss" className="text-zinc-500 hover:text-zinc-300" onClick={() => setError("")}>
            <X id="steps-session-error-close-icon" className="size-4" aria-hidden />
          </button>
        </p>
      ) : null}
      {notice ? (
        <p id="steps-session-notice" className="flex items-center gap-2 border-b border-zinc-800 px-4 py-2 text-sm text-zinc-300">
          <span id="steps-session-notice-text" className="min-w-0 flex-1 truncate">
            {notice.text}
          </span>
          {notice.path ? (
            <Button id="steps-session-notice-show" variant="link" size="xs" onClick={() => void revealPath(notice.path ?? "").catch((caught: unknown) => setError(messageOf(caught)))}>
              Show
            </Button>
          ) : null}
          <button id="steps-session-notice-close" type="button" aria-label="Dismiss" className="text-zinc-500 hover:text-zinc-300" onClick={() => setNotice(null)}>
            <X id="steps-session-notice-close-icon" className="size-4" aria-hidden />
          </button>
        </p>
      ) : null}
      <div id="steps-session-scroll" className="min-h-0 flex-1 overflow-y-auto">
        <section id="steps-summary" className="border-b border-zinc-800 px-4 py-3">
          <button id="steps-summary-toggle" type="button" className="flex w-full items-center gap-1.5 text-left text-sm font-medium text-zinc-100" aria-expanded={summaryOpen} onClick={() => setSummaryOpen(!summaryOpen)}>
            {summaryOpen ? <ChevronDown id="steps-summary-toggle-icon" className="size-4" aria-hidden /> : <ChevronRight id="steps-summary-toggle-icon" className="size-4" aria-hidden />}
            Summary
            <span id="steps-summary-date" className="ml-auto text-xs font-normal text-zinc-500">
              {dateLabel(session.createdAt)}
            </span>
          </button>
          {summaryOpen ? (
            <div id="steps-summary-body" className="mt-3 flex flex-col gap-4">
              <p id="steps-summary-overview" className="text-sm leading-relaxed text-zinc-300">
                {summary.overview}
              </p>
              <dl id="steps-summary-stats" className="grid grid-cols-4 gap-2 lg:grid-cols-8">
                {stats.map((stat) => (
                  <div id={`steps-summary-stat-${stat.id}`} key={stat.id} className="rounded-md border border-zinc-800 bg-zinc-900/50 px-2.5 py-2">
                    <dt id={`steps-summary-stat-${stat.id}-label`} className="text-[11px] text-zinc-500">
                      {stat.label}
                    </dt>
                    <dd id={`steps-summary-stat-${stat.id}-value`} className="text-base font-semibold text-zinc-100 tabular-nums">
                      {stat.value}
                    </dd>
                  </div>
                ))}
              </dl>
              <div id="steps-summary-columns" className="grid gap-4 lg:grid-cols-2">
                {summary.sections.length > 0 ? (
                  <div id="steps-summary-sections">
                    <h3 id="steps-summary-sections-title" className="mb-1.5 text-xs font-medium tracking-wide text-zinc-500 uppercase">
                      Contents
                    </h3>
                    <ol id="steps-summary-sections-list" className="flex flex-col">
                      {summary.sections.map((section, position) => (
                        <li id={`steps-summary-section-${position}`} key={`${section.from}-${section.to}`}>
                          <button
                            id={`steps-summary-section-${position}-button`}
                            type="button"
                            className="flex w-full items-baseline gap-2 rounded px-1.5 py-1 text-left text-sm hover:bg-zinc-800/60"
                            onClick={() => jumpTo(section.from)}
                          >
                            <span id={`steps-summary-section-${position}-range`} className="w-14 shrink-0 text-xs text-zinc-500 tabular-nums">
                              {section.from === section.to ? section.from : `${section.from}–${section.to}`}
                            </span>
                            <span id={`steps-summary-section-${position}-app`} className="shrink-0 text-zinc-200">
                              {section.app || "Windows"}
                            </span>
                            {section.window && section.window !== section.app ? (
                              <span id={`steps-summary-section-${position}-window`} className="min-w-0 truncate text-xs text-zinc-500">
                                {section.window}
                              </span>
                            ) : null}
                          </button>
                        </li>
                      ))}
                    </ol>
                  </div>
                ) : null}
                <div id="steps-summary-side" className="flex flex-col gap-4">
                  {summary.apps.length > 0 ? (
                    <div id="steps-summary-apps">
                      <h3 id="steps-summary-apps-title" className="mb-1.5 text-xs font-medium tracking-wide text-zinc-500 uppercase">
                        Programs
                      </h3>
                      <div id="steps-summary-apps-list" className="flex flex-col gap-1">
                        {summary.apps.map((app) => (
                          <button
                            id={`steps-summary-app-${app.exe || app.app}`}
                            key={app.exe || app.app}
                            type="button"
                            className="flex items-center gap-2 rounded px-1.5 py-1 text-left text-sm hover:bg-zinc-800/60"
                            onClick={() => jumpTo(app.first)}
                          >
                            <span id={`steps-summary-app-${app.exe || app.app}-name`} className="min-w-0 flex-1 truncate text-zinc-200">
                              {app.app}
                            </span>
                            <span id={`steps-summary-app-${app.exe || app.app}-bar`} className="h-1.5 w-24 overflow-hidden rounded-full bg-zinc-800">
                              <span
                                id={`steps-summary-app-${app.exe || app.app}-fill`}
                                className="block h-full rounded-full"
                                style={{ width: `${Math.max(6, (app.steps / Math.max(1, summary.stepCount)) * 100)}%`, background: color }}
                              />
                            </span>
                            <span id={`steps-summary-app-${app.exe || app.app}-count`} className="w-14 text-right text-xs text-zinc-500 tabular-nums">
                              {app.steps} {app.steps === 1 ? "step" : "steps"}
                            </span>
                          </button>
                        ))}
                      </div>
                    </div>
                  ) : null}
                  {summary.pauses.length > 0 ? (
                    <div id="steps-summary-pauses">
                      <h3 id="steps-summary-pauses-title" className="mb-1.5 text-xs font-medium tracking-wide text-zinc-500 uppercase">
                        Long pauses
                      </h3>
                      <ul id="steps-summary-pauses-list" className="flex flex-col gap-0.5 text-sm text-zinc-400">
                        {summary.pauses.map((pause) => (
                          <li id={`steps-summary-pause-${pause.after}`} key={pause.after}>
                            <button id={`steps-summary-pause-${pause.after}-button`} type="button" className="hover:text-zinc-200" onClick={() => jumpTo(pause.after)}>
                              {spoken(pause.ms)} after step {pause.after}
                            </button>
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : null}
                  {session.system ? (
                    <div id="steps-summary-system">
                      <h3 id="steps-summary-system-title" className="mb-1.5 text-xs font-medium tracking-wide text-zinc-500 uppercase">
                        Recorded on
                      </h3>
                      <p id="steps-summary-system-os" className="text-sm text-zinc-300">
                        {session.system.os}
                      </p>
                      <p id="steps-summary-system-screens" className="mt-0.5 flex flex-wrap gap-x-3 text-xs text-zinc-500">
                        {session.system.monitors.map((monitor, position) => (
                          <span id={`steps-summary-system-screen-${position}`} key={position} className="inline-flex items-center gap-1">
                            <Monitor id={`steps-summary-system-screen-${position}-icon`} className="size-3" aria-hidden />
                            {monitor.width}×{monitor.height} at {monitor.scale}%{monitor.primary ? " (main)" : ""}
                          </span>
                        ))}
                      </p>
                    </div>
                  ) : null}
                </div>
              </div>
            </div>
          ) : null}
        </section>
        <div id="steps-list-bar" className="sticky top-0 z-10 flex flex-wrap items-center gap-2 border-b border-zinc-800 bg-zinc-950/95 px-4 py-2 backdrop-blur">
          <div id="steps-list-search" className="relative">
            <Search id="steps-list-search-icon" className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-zinc-500" aria-hidden />
            <input
              id="steps-list-search-input"
              value={query}
              placeholder="Search steps"
              aria-label="Search steps"
              className="h-7 w-48 rounded-md border border-zinc-700 bg-zinc-950 pr-2 pl-7 text-sm text-zinc-100 placeholder:text-zinc-600"
              onChange={(event) => setQuery(event.target.value)}
            />
          </div>
          <div id="steps-list-filters" role="radiogroup" aria-label="Show" className="flex flex-wrap gap-1">
            {[{ id: "all", label: "All", kinds: undefined }, ...KIND_FILTERS].map((item) => {
              const count = item.kinds ? steps.filter((step) => item.kinds.includes(step.kind)).length : steps.length;
              if (item.kinds && count === 0) return null;
              return (
                <button
                  id={`steps-list-filter-${item.id}`}
                  key={item.id}
                  type="button"
                  role="radio"
                  aria-checked={filter === item.id}
                  className={cn("h-7 rounded-md px-2 text-xs", filter === item.id ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200")}
                  onClick={() => setFilter(item.id)}
                >
                  {item.label}{" "}
                  <span id={`steps-list-filter-${item.id}-count`} className="text-zinc-500 tabular-nums">
                    {count}
                  </span>
                </button>
              );
            })}
          </div>
          <div id="steps-list-layout" role="radiogroup" aria-label="Layout" className="ml-auto inline-flex rounded-md border border-zinc-700 p-0.5">
            <button
              id="steps-list-layout-list"
              type="button"
              role="radio"
              aria-checked={layout === "list"}
              aria-label="List"
              className={cn("inline-flex size-6 items-center justify-center rounded", layout === "list" ? "bg-zinc-700 text-white" : "text-zinc-400 hover:bg-zinc-800")}
              onClick={() => setLayout("list")}
            >
              <List id="steps-list-layout-list-icon" className="size-3.5" aria-hidden />
            </button>
            <button
              id="steps-list-layout-grid"
              type="button"
              role="radio"
              aria-checked={layout === "grid"}
              aria-label="Grid"
              className={cn("inline-flex size-6 items-center justify-center rounded", layout === "grid" ? "bg-zinc-700 text-white" : "text-zinc-400 hover:bg-zinc-800")}
              onClick={() => setLayout("grid")}
            >
              <LayoutGrid id="steps-list-layout-grid-icon" className="size-3.5" aria-hidden />
            </button>
          </div>
        </div>
        {visible.length === 0 ? (
          <p id="steps-list-empty" className="px-4 py-8 text-center text-sm text-zinc-500">
            {steps.length === 0 ? (live ? "Steps show up here as you work." : "This session has no steps.") : "No steps match."}
          </p>
        ) : (
          <ol id="steps-list" className={cn("p-4", layout === "grid" ? "grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-3" : "flex flex-col gap-2")}>
            {visible.map(({ step, index }) => (
              <StepCard
                key={step.id}
                sessionId={sessionId}
                step={step}
                number={index + 1}
                color={color}
                layout={layout}
                first={index === 0}
                last={index === steps.length - 1}
                dropTarget={overId === step.id && dragId !== step.id}
                onOpen={() => setViewer(index)}
                onEdit={(patch) => editStep(step.id, patch)}
                onMove={(delta) => moveStep(step.id, delta)}
                onDelete={() => deleteStep(step.id)}
                onInsertComment={(text) => insertComment(step.id, text)}
                onDragStart={(event) => {
                  event.dataTransfer.effectAllowed = "move";
                  event.dataTransfer.setData("text/plain", step.id);
                  setDragId(step.id);
                }}
                onDragOver={(event) => {
                  if (!dragId) return;
                  event.preventDefault();
                  event.dataTransfer.dropEffect = "move";
                  if (overId !== step.id) setOverId(step.id);
                }}
                onDrop={(event) => {
                  event.preventDefault();
                  dropOn(step.id);
                  setDragId("");
                  setOverId("");
                }}
                onDragEnd={() => {
                  setDragId("");
                  setOverId("");
                }}
              />
            ))}
          </ol>
        )}
      </div>
      {viewer !== null && steps[viewer] ? (
        <StepViewer
          sessionId={sessionId}
          steps={steps}
          index={viewer}
          color={color}
          onIndex={setViewer}
          onClose={() => setViewer(null)}
          onSaveAnnotations={saveAnnotations}
        />
      ) : null}
      {slideshow !== null ? (
        <StepsSlideshow sessionId={sessionId} title={session.title} steps={steps} color={color} start={slideshow} onClose={() => setSlideshow(null)} />
      ) : null}
    </div>
  );
}
