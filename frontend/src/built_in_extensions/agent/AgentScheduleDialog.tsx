import { useEffect, useMemo, useState } from "react";
import { CalendarClock } from "lucide-react";
import type { Flow, SchedulePromotionRequest } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { Toggle } from "@/components/Toggle";
import { agentPromoteSchedule, previewCronTimes } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { AgentError } from "./AgentError";
import { inputClassName } from "./agent-styles";

type Preset = "every15" | "hourly" | "daily" | "weekdays" | "cron" | "watch";
type NotifyMode = SchedulePromotionRequest["notifyMode"];

const PRESETS: { id: Preset; label: string }[] = [
  { id: "every15", label: "Every 15m" },
  { id: "hourly", label: "Hourly" },
  { id: "daily", label: "Daily 09:00" },
  { id: "weekdays", label: "Weekdays" },
  { id: "cron", label: "Custom Cron" },
  { id: "watch", label: "Watch Page Change" },
];

const NOTIFY_MODES: { id: NotifyMode; label: string; hint: string }[] = [
  { id: "onChange", label: "On change", hint: "Notify only when the result differs from the last run." },
  { id: "always", label: "Always", hint: "Notify after every run." },
  { id: "onFail", label: "On failure", hint: "Notify only when a run fails." },
];

const WATCH_INTERVALS = [5, 15, 30, 60, 360, 1440];

type Props = {
  id?: string;
  open: boolean;
  runId: number;
  runGoal: string;
  onClose: () => void;
  onSaved?: (flow: Flow) => void;
  onNotice?: (text: string) => void;
};

/** Cron previews come back as epoch timestamps; accept seconds or milliseconds. */
function formatRunTime(value: number) {
  const ms = value < 1e11 ? value * 1000 : value;
  return new Date(ms).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

function defaultName(goal: string) {
  const trimmed = goal.trim().replace(/\s+/g, " ");
  return trimmed.length > 48 ? `${trimmed.slice(0, 47)}…` : trimmed;
}

function intervalLabel(minutes: number) {
  if (minutes < 60) {
    return `${minutes} min`;
  }
  if (minutes % 1440 === 0) {
    return minutes === 1440 ? "day" : `${minutes / 1440} days`;
  }
  return minutes === 60 ? "hour" : `${minutes / 60} hours`;
}

/** Turns a finished agent run into a scheduled or page-watching flow. */
export function AgentScheduleDialog({ id = "agent-schedule", open, runId, runGoal, onClose, onSaved, onNotice }: Props) {
  const [preset, setPreset] = useState<Preset>("daily");
  const [name, setName] = useState("");
  const [time, setTime] = useState("09:00");
  const [cron, setCron] = useState("*/30 * * * *");
  const [watchMinutes, setWatchMinutes] = useState(15);
  const [mode, setMode] = useState<"steps" | "ai">("steps");
  const [notifyMode, setNotifyMode] = useState<NotifyMode>("onChange");
  const [monitorPrompt, setMonitorPrompt] = useState("");
  const [background, setBackground] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<{ cron: string; times: number[]; error: string | null } | null>(null);

  useEffect(() => {
    if (open) {
      setName(defaultName(runGoal));
      setError(null);
      setSaving(false);
    }
  }, [open, runId, runGoal]);

  const trimmedCron = cron.trim();
  useEffect(() => {
    if (!open || preset !== "cron" || !trimmedCron) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      previewCronTimes(trimmedCron, 3)
        .then((times) => {
          if (!cancelled) {
            setPreview({ cron: trimmedCron, times, error: null });
          }
        })
        .catch((reason: unknown) => {
          if (!cancelled) {
            setPreview({ cron: trimmedCron, times: [], error: reason instanceof Error ? reason.message : String(reason) });
          }
        });
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, preset, trimmedCron]);

  const cronPreview = preview && preview.cron === trimmedCron ? preview : null;
  const needsTime = preset === "daily" || preset === "weekdays";
  const isWatch = preset === "watch";
  const cronInvalid = preset === "cron" && (!trimmedCron || (cronPreview !== null && cronPreview.error !== null));
  const canSave = !saving && !cronInvalid && (!needsTime || /^\d{1,2}:\d{2}$/.test(time));

  const request = useMemo((): SchedulePromotionRequest => {
    const base = {
      name: name.trim() || undefined,
      mode,
      notifyMode,
      monitorPrompt: monitorPrompt.trim() || undefined,
      background,
    };
    switch (preset) {
      case "every15":
        return { ...base, triggerKind: "interval", minutes: 15 };
      case "hourly":
        return { ...base, triggerKind: "interval", minutes: 60 };
      case "daily":
        return { ...base, triggerKind: "daily", time };
      case "weekdays":
        return { ...base, triggerKind: "weekly", time, days: [1, 2, 3, 4, 5] };
      case "cron":
        return { ...base, triggerKind: "cron", cron: trimmedCron };
      case "watch":
        return { ...base, triggerKind: "pageChange", minutes: watchMinutes };
    }
  }, [preset, name, mode, notifyMode, monitorPrompt, background, time, trimmedCron, watchMinutes]);

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const flow = await agentPromoteSchedule(runId, request);
      onNotice?.(isWatch ? `Watching the page: “${flow.name}”.` : `Scheduled “${flow.name}”.`);
      onSaved?.(flow);
      onClose();
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog id={id} title={isWatch ? "Watch page for changes" : "Schedule this run"} open={open} onClose={onClose} panelClassName="max-w-xl">
      <div id={`${id}-form`} className="flex flex-col gap-3">
        <p id={`${id}-goal`} className="line-clamp-2 text-xs text-zinc-400" title={runGoal}>
          <CalendarClock className="mr-1 inline size-3.5 text-sky-400" aria-hidden />
          {runGoal}
        </p>

        <label className="flex flex-col gap-1 text-[11px] font-medium text-zinc-400" htmlFor={`${id}-name`}>
          Name
          <input id={`${id}-name`} className={inputClassName} value={name} onChange={(event) => setName(event.target.value)} />
        </label>

        <div id={`${id}-presets`} role="radiogroup" aria-label="Schedule" className="flex flex-wrap gap-1.5">
          {PRESETS.map((entry) => (
            <button
              key={entry.id}
              id={`${id}-preset-${entry.id}`}
              type="button"
              role="radio"
              aria-checked={preset === entry.id}
              className={cn(
                "rounded-full px-2.5 py-1 text-xs font-medium ring-1 transition-colors",
                preset === entry.id ? "bg-sky-600/20 text-sky-300 ring-sky-500/50" : "bg-zinc-800 text-zinc-300 ring-zinc-700 hover:bg-zinc-700",
              )}
              onClick={() => setPreset(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </div>

        {needsTime ? (
          <label className="flex items-center gap-2 text-[11px] font-medium text-zinc-400" htmlFor={`${id}-time`}>
            {preset === "weekdays" ? "Mon–Fri at" : "Every day at"}
            <input id={`${id}-time`} type="time" className={cn(inputClassName, "w-auto")} value={time} onChange={(event) => setTime(event.target.value)} />
          </label>
        ) : null}

        {preset === "cron" ? (
          <div id={`${id}-cron`} className="flex flex-col gap-1.5">
            <label className="flex flex-col gap-1 text-[11px] font-medium text-zinc-400" htmlFor={`${id}-cron-input`}>
              Cron expression (minute hour day month weekday)
              <input
                id={`${id}-cron-input`}
                className={cn(inputClassName, "font-mono")}
                value={cron}
                spellCheck={false}
                placeholder="*/30 * * * *"
                onChange={(event) => setCron(event.target.value)}
              />
            </label>
            <div id={`${id}-cron-preview`} aria-live="polite" className="rounded-md bg-zinc-950 px-2 py-1.5 text-[11px] ring-1 ring-zinc-800">
              {!trimmedCron ? (
                <span className="text-zinc-500">Enter a cron expression to preview its next runs.</span>
              ) : cronPreview === null ? (
                <span className="text-zinc-500">Checking…</span>
              ) : cronPreview.error ? (
                <span className="text-rose-300">{cronPreview.error}</span>
              ) : (
                <>
                  <span className="text-zinc-500">Next 3 runs</span>
                  <ul className="mt-0.5 text-zinc-200">
                    {cronPreview.times.map((value) => (
                      <li key={value} className="tabular-nums">
                        {formatRunTime(value)}
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </div>
          </div>
        ) : null}

        {isWatch ? (
          <label className="flex items-center gap-2 text-[11px] font-medium text-zinc-400" htmlFor={`${id}-watch-minutes`}>
            Check every
            <select
              id={`${id}-watch-minutes`}
              className={cn(inputClassName, "w-auto")}
              value={watchMinutes}
              onChange={(event) => setWatchMinutes(Number(event.target.value))}
            >
              {WATCH_INTERVALS.map((minutes) => (
                <option key={minutes} value={minutes}>
                  {intervalLabel(minutes)}
                </option>
              ))}
            </select>
          </label>
        ) : null}

        <fieldset id={`${id}-mode`} className="flex flex-col gap-1">
          <legend className="mb-1 text-[11px] font-medium text-zinc-400">Run as</legend>
          <div className="grid gap-1.5 sm:grid-cols-2">
            {(
              [
                { id: "steps", label: "Recorded steps", hint: "Replays the exact steps. Fast and cheap, no AI needed." },
                { id: "ai", label: "AI agent", hint: "Re-runs the goal with the agent. Adapts when the page changes." },
              ] as const
            ).map((entry) => (
              <label
                key={entry.id}
                htmlFor={`${id}-mode-${entry.id}`}
                className={cn(
                  "flex cursor-pointer flex-col rounded-md px-2.5 py-1.5 ring-1",
                  mode === entry.id ? "bg-sky-600/10 ring-sky-500/50" : "bg-zinc-950 ring-zinc-800 hover:ring-zinc-700",
                )}
              >
                <span className="flex items-center gap-1.5 text-xs font-medium text-zinc-100">
                  <input
                    id={`${id}-mode-${entry.id}`}
                    type="radio"
                    name={`${id}-mode`}
                    className="accent-sky-500"
                    checked={mode === entry.id}
                    onChange={() => setMode(entry.id)}
                  />
                  {entry.label}
                </span>
                <span className="text-[11px] text-zinc-500">{entry.hint}</span>
              </label>
            ))}
          </div>
        </fieldset>

        <div id={`${id}-notify`} className="flex flex-col gap-1">
          <label className="text-[11px] font-medium text-zinc-400" htmlFor={`${id}-notify-mode`}>
            Notify
          </label>
          <select
            id={`${id}-notify-mode`}
            className={inputClassName}
            value={notifyMode}
            onChange={(event) => setNotifyMode(event.target.value as NotifyMode)}
          >
            {NOTIFY_MODES.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.label}
              </option>
            ))}
          </select>
          <span className="text-[11px] text-zinc-500">{NOTIFY_MODES.find((entry) => entry.id === notifyMode)?.hint}</span>
        </div>

        <label className="flex flex-col gap-1 text-[11px] font-medium text-zinc-400" htmlFor={`${id}-monitor`}>
          Monitor prompt <span className="font-normal text-zinc-600">(optional)</span>
          <input
            id={`${id}-monitor`}
            className={inputClassName}
            placeholder={isWatch ? "Notify when the price drops below $50" : "Only notify when this is true of the result"}
            value={monitorPrompt}
            onChange={(event) => setMonitorPrompt(event.target.value)}
          />
        </label>

        <div id={`${id}-background-row`} className="flex items-center justify-between gap-3 rounded-md bg-zinc-950 px-2.5 py-1.5 ring-1 ring-zinc-800">
          <label htmlFor={`${id}-background`} className="min-w-0 text-xs text-zinc-200">
            Run in the background
            <span className="block text-[11px] text-zinc-500">Uses a hidden tab so it never interrupts what you're browsing.</span>
          </label>
          <Toggle id={`${id}-background`} checked={background} onChange={setBackground} aria-label="Run in the background" />
        </div>

        {error ? <AgentError id={`${id}-error`} text={error} alert /> : null}

        <div id={`${id}-actions`} className="flex justify-end gap-2">
          <Button id={`${id}-cancel`} variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id={`${id}-save`} variant="primary" disabled={!canSave} onClick={() => void save()}>
            {saving ? "Saving…" : isWatch ? "Start watching" : "Schedule"}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
