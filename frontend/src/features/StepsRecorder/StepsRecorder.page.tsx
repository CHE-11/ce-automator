import { useCallback, useEffect, useRef, useState } from "react";
import {
  AppWindow,
  Camera,
  Circle,
  EyeOff,
  Footprints,
  Highlighter,
  ListChecks,
  MessageSquarePlus,
  Monitor,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Square,
  Wand2,
} from "lucide-react";
import type { StepsCaptureTarget, StepsScope, StepsSessionEntry, StepsSettings as Settings, StepsState, StepsStatus } from "@type/browser";
import { cn } from "@/lib/cn";
import { messageOf } from "@/lib/message";
import {
  onStepsError,
  onStepsSaved,
  onStepsSettings,
  onStepsStatus,
  onStepsStep,
  stepsAddComment,
  stepsAddScreenshot,
  stepsLibrary,
  stepsPause,
  stepsResume,
  stepsSave,
  stepsSetMask,
  stepsStart,
  stepsState,
  stepsStatus,
  stepsStop,
  stepsTargets,
} from "@/lib/browser-client";
import { useSettingsSection } from "@/lib/use-settings-section";
import { Button } from "@/components/Button";
import { SETTING_SELECT } from "./StepsFields";
import { StepsLibrary } from "./StepsLibrary";
import { StepsSession } from "./StepsSession";
import { StepsSettings } from "./StepsSettings";
import { clock } from "@/lib/steps-format";

type View = "sessions" | "settings";

const SCOPES: { id: StepsScope; label: string; icon: typeof Monitor }[] = [
  { id: "monitor", label: "Screen", icon: Monitor },
  { id: "window", label: "Window", icon: AppWindow },
];

const FEATURES: { id: string; icon: typeof Monitor; title: string; text: string }[] = [
  { id: "clicks", icon: Highlighter, title: "Every click, highlighted", text: "A screenshot for each click, drag, scroll, and window change, with the control circled." },
  { id: "words", icon: Wand2, title: "Steps written for you", text: "Plain sentences from the names Windows gives each button, menu, and field, plus a summary." },
  { id: "privacy", icon: ShieldCheck, title: "Private by default", text: "Typing is hidden by default. Hide all typing, skip programs, and blur anything afterwards." },
  { id: "share", icon: ListChecks, title: "Edit, then share", text: "Reorder, reword, annotate, and export as a web page, PDF, video, Markdown, ZIP, or text." },
];

function settingsOf(state: StepsState) {
  return state.settings;
}

export function StepsRecorderPage() {
  const { state, settings, error, setError, update, accept } = useSettingsSection<StepsState, Settings>({
    load: stepsState,
    save: stepsSave,
    settingsOf,
  });
  const [view, setView] = useState<View>("sessions");
  const [status, setStatus] = useState<StepsStatus | null>(null);
  const [items, setItems] = useState<StepsSessionEntry[]>([]);
  const [selected, setSelected] = useState("");
  const [scope, setScope] = useState<StepsScope>("monitor");
  const [targets, setTargets] = useState<StepsCaptureTarget[]>([]);
  const [target, setTarget] = useState("");
  const [masked, setMasked] = useState(true);
  const [title, setTitle] = useState("");
  const [comment, setComment] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [liveTick, setLiveTick] = useState(0);
  const [now, setNow] = useState(() => performance.now());
  const stamp = useRef({ elapsed: 0, at: performance.now() });
  const liveId = useRef("");

  const loadTargets = useCallback(() => {
    void stepsTargets()
      .then(setTargets)
      .catch((caught: unknown) => setError(messageOf(caught)));
  }, [setError]);

  const libraryVersion = useRef(0);
  const loadLibrary = useCallback(
    (select?: string) => {
      const version = ++libraryVersion.current;
      void stepsLibrary()
        .then((next) => {
          if (version !== libraryVersion.current) return;
          setItems(next);
          setSelected((current) => {
            const wanted = select ?? current;
            return next.some((entry) => entry.id === wanted) ? wanted : (next[0]?.id ?? "");
          });
        })
        .catch((caught: unknown) => setError(messageOf(caught)));
    },
    [setError],
  );

  const applyStatus = useCallback(
    (next: StepsStatus) => {
      stamp.current = { elapsed: next.elapsedMs, at: performance.now() };
      setStatus(next);
      const id = next.phase === "idle" ? "" : next.sessionId;
      if (id !== liveId.current) {
        liveId.current = id;
        if (id) loadLibrary();
      }
    },
    [loadLibrary],
  );

  useEffect(() => {
    document.title = "Steps Recorder";
    let disposed = false;
    const listening = [
      onStepsSettings(() => {
        void stepsState().then((next) => {
          if (!disposed) accept(next);
        }).catch((caught) => {
          if (!disposed) setError(messageOf(caught));
        });
      }),
      onStepsStatus(applyStatus),
      onStepsStep(() => setLiveTick((tick) => tick + 1)),
      onStepsSaved((entry) => {
        setView("sessions");
        loadLibrary(entry.id);
      }),
      onStepsError((message) => setError(message)),
    ];
    void Promise.all(listening).then(() => stepsStatus()).then((next) => {
      if (!disposed) applyStatus(next);
    }).catch((caught) => {
      if (!disposed) setError(messageOf(caught));
    });
    return () => {
      disposed = true;
      for (const pending of listening) void pending.then((stop) => stop()).catch(() => undefined);
    };
  }, [accept, applyStatus, loadLibrary, setError]);

  useEffect(() => {
    loadLibrary();
    return () => { libraryVersion.current++; };
  }, [state?.folder, loadLibrary]);

  useEffect(() => {
    if (settings?.scope) setScope(settings.scope);
  }, [settings?.scope]);

  useEffect(() => {
    setMasked(settings?.maskAllText ?? true);
  }, [settings?.maskAllText]);

  const phase = status?.phase ?? "idle";
  const running = phase === "recording" || phase === "paused" || phase === "stopping";

  useEffect(() => {
    if (phase !== "recording") return;
    const timer = window.setInterval(() => setNow(performance.now()), 500);
    return () => window.clearInterval(timer);
  }, [phase]);

  const elapsed = phase === "recording" ? stamp.current.elapsed + Math.max(0, now - stamp.current.at) : (status?.elapsedMs ?? 0);
  const live = running ? (status?.sessionId ?? "") : "";
  const picked = targets.filter((item) => item.kind === (scope === "window" ? "window" : "display"));
  const chosen = picked.some((item) => item.id === target) ? target : (picked[0]?.id ?? "");

  useEffect(() => {
    if (running) return;
    loadTargets();
  }, [loadTargets, running, scope]);

  async function start() {
    if (!settings) return;
    setBusy(true);
    setError(null);
    try {
      const next = await stepsStart({ scope, title: title.trim(), target: chosen, masked });
      applyStatus(next);
      setTitle("");
      setView("sessions");
      loadLibrary(next.sessionId);
    } catch (caught) {
      setError(messageOf(caught));
    } finally {
      setBusy(false);
    }
  }

  async function run(action: () => Promise<StepsStatus | void>) {
    try {
      const next = await action();
      if (next) applyStatus(next);
    } catch (caught) {
      setError(messageOf(caught));
    }
  }

  async function stop() {
    setBusy(true);
    try {
      const entry = await stepsStop();
      loadLibrary(entry.id);
    } catch (caught) {
      setError(messageOf(caught));
    } finally {
      setBusy(false);
    }
  }

  async function sendComment() {
    const text = comment?.trim();
    if (!text) return;
    await run(() => stepsAddComment(text));
    setComment(null);
  }

  return (
    <section id="steps-tool" className="flex h-screen overflow-hidden bg-zinc-950 text-zinc-100 min-h-0 min-w-0 flex-1 flex-col">
      <header id="steps-header" className="flex flex-col gap-3 border-b border-zinc-800 px-4 py-3">
        <div id="steps-header-row" className="flex items-start justify-between gap-3">
          <div id="steps-heading" className="min-w-0">
            <h1 id="steps-title" className="text-base font-semibold text-zinc-100">
              Steps Recorder
            </h1>
            <p id="steps-introduction" className="mt-1 text-sm text-zinc-400">
              Records what you click, type, and open as numbered steps with screenshots, then writes them up for you.
              {settings?.enabled ? ` ${settings.hotkey} starts and stops a recording.` : ""}
            </p>
          </div>
          <div id="steps-header-actions" className="flex shrink-0 items-center gap-2">
            <Button
              id="steps-enabled"
              variant={settings?.enabled ? "primary" : "outline"}
              aria-pressed={settings?.enabled ?? false}
              disabled={!settings}
              onClick={() => update({ enabled: !settings?.enabled })}
            >
              {settings?.enabled ? "Shortcut on" : "Shortcut off"}
            </Button>
          </div>
        </div>
        {running && status ? (
          <div id="steps-live" className="flex flex-col gap-2 rounded-lg border border-rose-500/30 bg-rose-500/5 px-3 py-2">
            <div id="steps-live-row" className="flex flex-wrap items-center gap-2">
              <span id="steps-live-state" className={cn("inline-flex items-center gap-1.5 text-sm font-semibold", phase === "paused" ? "text-amber-300" : "text-rose-300")}>
                <Circle id="steps-live-dot" className={cn("size-2.5 fill-current", phase === "recording" && "animate-pulse")} aria-hidden />
                {phase === "paused" ? "Paused" : phase === "stopping" ? "Saving…" : "Recording"}
              </span>
              <span id="steps-live-count" className="text-sm text-zinc-300 tabular-nums">
                {status.steps} {status.steps === 1 ? "step" : "steps"} · {clock(elapsed)}
              </span>
              {status.masked ? (
                <span id="steps-live-masked" className="inline-flex items-center gap-1 rounded bg-amber-500/10 px-1.5 py-0.5 text-xs text-amber-300">
                  <EyeOff id="steps-live-masked-icon" className="size-3" aria-hidden />
                  Typing hidden
                </span>
              ) : null}
              <div id="steps-live-actions" className="ml-auto flex flex-wrap items-center gap-1.5">
                <Button
                  id="steps-live-pause"
                  variant="outline"
                  size="sm"
                  disabled={phase === "stopping"}
                  onClick={() => void run(phase === "paused" ? stepsResume : stepsPause)}
                >
                  {phase === "paused" ? <Play id="steps-live-pause-icon" className="size-3.5" aria-hidden /> : <Pause id="steps-live-pause-icon" className="size-3.5" aria-hidden />}
                  {phase === "paused" ? "Resume" : "Pause"}
                </Button>
                <Button id="steps-live-comment" variant="outline" size="sm" disabled={phase !== "recording"} onClick={() => setComment(comment === null ? "" : null)}>
                  <MessageSquarePlus id="steps-live-comment-icon" className="size-3.5" aria-hidden />
                  Comment
                </Button>
                <Button id="steps-live-shot" variant="outline" size="sm" disabled={phase !== "recording"} onClick={() => void run(stepsAddScreenshot)}>
                  <Camera id="steps-live-shot-icon" className="size-3.5" aria-hidden />
                  Screenshot
                </Button>
                <Button id="steps-live-mask" variant="outline" size="sm" aria-pressed={status.masked} onClick={() => void run(() => stepsSetMask(!status.masked))}>
                  <EyeOff id="steps-live-mask-icon" className="size-3.5" aria-hidden />
                  {status.masked ? "Show typing" : "Hide typing"}
                </Button>
                <Button id="steps-live-stop" variant="destructive" size="sm" disabled={busy || phase === "stopping"} onClick={() => void stop()}>
                  <Square id="steps-live-stop-icon" className="size-3 fill-current" aria-hidden />
                  Stop
                </Button>
              </div>
            </div>
            {status.last ? (
              <p id="steps-live-last" className="truncate text-xs text-zinc-400">
                Last: {status.last}
              </p>
            ) : null}
            {comment !== null && phase === "recording" ? (
              <div id="steps-live-comment-box" className="flex items-center gap-2">
                <input
                  id="steps-live-comment-input"
                  autoFocus
                  value={comment}
                  placeholder="A comment for the next step"
                  aria-label="Comment"
                  className="h-8 flex-1 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100"
                  onChange={(event) => setComment(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void sendComment();
                    else if (event.key === "Escape") setComment(null);
                  }}
                />
                <Button id="steps-live-comment-add" variant="primary" size="sm" disabled={!comment.trim()} onClick={() => void sendComment()}>
                  Add
                </Button>
              </div>
            ) : null}
          </div>
        ) : (
          <div id="steps-start-bar" className="flex flex-wrap items-center gap-2">
            <div id="steps-scope" role="radiogroup" aria-label="Screenshots show" className="inline-flex rounded-md border border-zinc-700 bg-zinc-950 p-0.5">
              {SCOPES.map((item) => {
                const Icon = item.icon;
                return (
                  <button
                    id={`steps-scope-${item.id}`}
                    key={item.id}
                    type="button"
                    role="radio"
                    aria-checked={scope === item.id}
                    title={item.id === "monitor" ? "Record the screen you pick" : "Record the window you pick"}
                    className={cn("inline-flex h-7 items-center gap-1.5 rounded px-2.5 text-sm text-zinc-300", scope === item.id ? "bg-zinc-700 text-white" : "hover:bg-zinc-800")}
                    onClick={() => setScope(item.id)}
                  >
                    <Icon id={`steps-scope-${item.id}-icon`} className="size-4" aria-hidden />
                    {item.label}
                  </button>
                );
              })}
            </div>
            <select
              id="steps-target-select"
              aria-label={scope === "window" ? "Window to record" : "Screen to record"}
              className={cn(SETTING_SELECT, "max-w-80 min-w-48")}
              value={chosen}
              onChange={(event) => setTarget(event.target.value)}
            >
              {picked.length === 0 ? (
                <option id="steps-target-none" value="">
                  {scope === "window" ? "No windows open" : "No screens found"}
                </option>
              ) : null}
              {picked.map((item) => (
                <option id={`steps-target-${item.id}`} key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
            <Button id="steps-target-refresh" variant="ghost" size="sm" aria-label="Refresh the list" title="Refresh the list" onClick={loadTargets}>
              <RefreshCw id="steps-target-refresh-icon" className="size-4" aria-hidden />
            </Button>
            <input
              id="steps-start-title"
              value={title}
              placeholder="What are you showing? (optional)"
              aria-label="Session title"
              className="h-8 min-w-48 flex-1 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100 placeholder:text-zinc-600"
              onChange={(event) => setTitle(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") void start();
              }}
            />
            <Button
              id="steps-start-mask"
              variant={masked ? "secondary" : "ghost"}
              aria-pressed={masked}
              disabled={!settings?.captureKeyboard}
              title="Hide typed text in step descriptions. Screenshots are unaffected."
              onClick={() => setMasked(!masked)}
            >
              <EyeOff id="steps-start-mask-icon" className="size-4" aria-hidden />
              {masked ? "Typing hidden" : "Hide typing"}
            </Button>
            <Button id="steps-start" variant="primary" disabled={busy || !status || !settings || !chosen} onClick={() => void start()}>
              <Footprints id="steps-start-icon" className="size-4" aria-hidden />
              {busy ? "Starting…" : "Start recording"}
            </Button>
          </div>
        )}
        {!live && (
          <p id="steps-capture-notice" className="text-xs text-zinc-400">
            {scope === "monitor" ? "Screenshots include everything visible on the selected screen." : "Some apps may block window screenshots."} Hiding typing only masks step descriptions. Screenshots can still show sensitive information.
          </p>
        )}
        <div id="steps-views" role="tablist" aria-label="Steps Recorder views" className="flex gap-1">
          {(["sessions", "settings"] as const).map((id) => (
            <button
              id={`steps-view-${id}`}
              key={id}
              type="button"
              role="tab"
              aria-selected={view === id}
              className={cn("rounded-md px-2.5 py-1 text-sm", view === id ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200")}
              onClick={() => setView(id)}
            >
              {id === "sessions" ? `Sessions${items.length ? ` (${items.length})` : ""}` : "Settings"}
            </button>
          ))}
        </div>
      </header>
      {error ? (
        <p id="steps-error" className="border-b border-zinc-800 px-4 py-2 text-sm text-red-400">
          {error}
        </p>
      ) : null}
      {view === "sessions" ? (
        <div id="steps-sessions" className="flex min-h-0 flex-1">
          {items.length > 0 ? <StepsLibrary items={items} selected={selected} liveId={live} onSelect={setSelected} /> : null}
          {selected ? (
            <StepsSession
              key={selected}
              sessionId={selected}
              live={selected === live}
              liveTick={selected === live ? liveTick : 0}
              onChanged={() => loadLibrary()}
              onDeleted={() => loadLibrary("")}
            />
          ) : (
            <div id="steps-welcome" className="flex min-h-0 flex-1 flex-col items-center justify-center gap-6 overflow-y-auto px-6 py-8">
              <div id="steps-welcome-heading" className="flex flex-col items-center gap-2 text-center">
                <Footprints id="steps-welcome-icon" className="size-10 text-zinc-600" aria-hidden />
                <h2 id="steps-welcome-title" className="text-lg font-semibold text-zinc-100">
                  Show someone exactly what you did
                </h2>
                <p id="steps-welcome-text" className="max-w-lg text-sm text-zinc-400">
                  Press Start, do the task or reproduce the problem, then press Stop. You get a numbered guide you can edit and share.
                </p>
              </div>
              <ul id="steps-welcome-features" className="grid max-w-3xl gap-3 sm:grid-cols-2">
                {FEATURES.map((feature) => {
                  const Icon = feature.icon;
                  return (
                    <li id={`steps-welcome-feature-${feature.id}`} key={feature.id} className="flex gap-3 rounded-lg border border-zinc-800 bg-zinc-900/40 p-3">
                      <Icon id={`steps-welcome-feature-${feature.id}-icon`} className="mt-0.5 size-5 shrink-0 text-orange-400" aria-hidden />
                      <div id={`steps-welcome-feature-${feature.id}-text`}>
                        <p id={`steps-welcome-feature-${feature.id}-title`} className="text-sm font-medium text-zinc-100">
                          {feature.title}
                        </p>
                        <p id={`steps-welcome-feature-${feature.id}-description`} className="mt-0.5 text-xs text-zinc-400">
                          {feature.text}
                        </p>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </div>
      ) : settings && state ? (
        <StepsSettings state={state} settings={settings} update={update} onError={(message) => setError(message)} />
      ) : null}
    </section>
  );
}
