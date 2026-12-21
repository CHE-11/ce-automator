import { useEffect, useMemo, useState } from "react";
import { AppWindow, Check, Globe, GraduationCap, Monitor, Square, X } from "lucide-react";
import type { AgentDemoState, DemoDistillOptions, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { removeRecordedStep } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";
import { stepKindLabel, stepSummary } from "../automation/flow-model";
import { inputClassName } from "./agent-styles";

export type TeachScope = "tabs" | "browser" | "desktop";

type Props = {
  id: string;
  tabs: TabInfo[];
  activeTabId: number | null;
  demo: AgentDemoState | null;
  onStart: (goal: string, scope: TeachScope, tabIds: number[]) => void;
  onStop: (options: DemoDistillOptions) => Promise<void>;
  onCancel: () => Promise<void>;
};

const SCOPES: { id: TeachScope; title: string; detail: string; icon: typeof AppWindow }[] = [
  {
    id: "tabs",
    title: "Tabs",
    detail: "Watch the pages you pick. Clicks, typing, and navigation on those tabs are recorded.",
    icon: AppWindow,
  },
  {
    id: "browser",
    title: "Whole browser",
    detail: "Watch every web page in this window, including tabs you open while teaching.",
    icon: Globe,
  },
  {
    id: "desktop",
    title: "Desktop",
    detail: "Watch clicks and typing in other programs. Passwords are scrubbed when you save.",
    icon: Monitor,
  },
];

function isWebTab(tab: TabInfo) {
  return /^(https?:|file:)/i.test(tab.url);
}

function scopeLabel(scope: string | undefined) {
  if (scope === "browser") {
    return "Whole browser";
  }
  if (scope === "desktop") {
    return "Desktop";
  }
  if (scope === "tabs") {
    return "Selected tabs";
  }
  return "This tab";
}

/** Teach-by-demonstration inside Training. The agent watches tabs, the browser, or the desktop. */
export function AgentTeachPanel({ id, tabs, activeTabId, demo, onStart, onStop, onCancel }: Props) {
  const webTabs = useMemo(() => tabs.filter(isWebTab), [tabs]);
  const [goal, setGoal] = useState("");
  const [scope, setScope] = useState<TeachScope>("tabs");
  const [picked, setPicked] = useState<number[]>(() => (activeTabId != null && webTabs.some((tab) => tab.id === activeTabId) ? [activeTabId] : webTabs.slice(0, 1).map((tab) => tab.id)));
  const [saveSkill, setSaveSkill] = useState(true);
  const [saveGoldTrajectory, setSaveGoldTrajectory] = useState(true);
  const [saveFlow, setSaveFlow] = useState(false);
  const [busy, setBusy] = useState<"stop" | "cancel" | null>(null);
  const [removingIndex, setRemovingIndex] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (picked.length > 0 || activeTabId == null) {
      return;
    }
    if (webTabs.some((tab) => tab.id === activeTabId)) {
      setPicked([activeTabId]);
    }
  }, [activeTabId, picked.length, webTabs]);

  const toggleTab = (tabId: number) => {
    setPicked((current) => (current.includes(tabId) ? current.filter((id) => id !== tabId) : [...current, tabId]));
  };

  const start = () => {
    const title = goal.trim();
    if (!title) {
      return;
    }
    if (scope === "tabs" && picked.length === 0) {
      return;
    }
    onStart(title, scope, scope === "tabs" ? picked : []);
  };

  const finish = async () => {
    setError(null);
    setBusy("stop");
    try {
      await onStop({ saveSkill, saveGoldTrajectory, saveFlow });
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  };

  const cancel = async () => {
    setError(null);
    setBusy("cancel");
    try {
      await onCancel();
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  };

  if (demo) {
    return (
      <div id={id} className="mx-auto flex w-full max-w-[968px] flex-col gap-3 px-3 py-3">
        <section id={`${id}-live`} className="flex flex-col gap-3 rounded-lg bg-rose-950/20 p-3 ring-1 ring-rose-500/30">
          <div id={`${id}-live-header`} className="flex flex-wrap items-start justify-between gap-2">
            <div id={`${id}-live-copy`} className="min-w-0 flex-1">
              <div id={`${id}-live-kicker`} className="flex items-center gap-2 text-[11px] font-semibold text-rose-300">
                <span id={`${id}-live-dot`} className="size-2 animate-pulse rounded-full bg-rose-500" />
                Teaching · {scopeLabel(demo.scope)}
              </div>
              <h2 id={`${id}-live-goal`} className="mt-1 text-sm font-medium text-zinc-100">
                {demo.goal}
              </h2>
              <p id={`${id}-live-hint`} className="mt-1 text-[11px] leading-4 text-zinc-400">
                {demo.scope === "desktop"
                  ? "Use the other program. Clicks and typing show up here. Come back and save when the lesson is done."
                  : demo.scope === "browser"
                    ? "Use any page in this window. New web tabs are included as you open them."
                    : "Use the tabs you picked. Switch between them; each one is being watched."}
              </p>
            </div>
            <div id={`${id}-live-actions`} className="flex shrink-0 items-center gap-1.5">
              <Button id={`${id}-cancel`} size="xs" variant="ghost" disabled={busy !== null} onClick={() => void cancel()}>
                Cancel
              </Button>
              <Button
                id={`${id}-finish`}
                size="xs"
                variant="primary"
                disabled={busy !== null || demo.steps.length === 0 || (!saveSkill && !saveGoldTrajectory && !saveFlow)}
                onClick={() => void finish()}
              >
                <Square id={`${id}-finish-icon`} className="size-2.5" aria-hidden />
                {busy === "stop" ? "Saving…" : "Save lesson"}
              </Button>
            </div>
          </div>
          {error ? (
            <p id={`${id}-error`} role="alert" className="rounded bg-red-950/60 px-2 py-1 text-[11px] text-red-300 ring-1 ring-red-900/60">
              {error}
            </p>
          ) : null}
          <ol id={`${id}-steps`} className="flex max-h-80 flex-col overflow-hidden overflow-y-auto rounded-md">
            {demo.steps.length === 0 ? (
              <li id={`${id}-steps-empty`} className="bg-zinc-950 px-3 py-4 text-xs text-zinc-500">
                Nothing recorded yet.
              </li>
            ) : (
              demo.steps.map((step, index) => (
                <li
                  id={`${id}-step-${index}`}
                  key={step.id || `${index}-${step.kind}`}
                  className={cn("flex items-center gap-2 px-3 py-2 text-xs", index % 2 === 0 ? "bg-zinc-900/80" : "bg-zinc-950")}
                >
                  <span className="inline-flex size-5 shrink-0 items-center justify-center rounded-full bg-zinc-800 text-[10px] tabular-nums text-zinc-300">
                    {index + 1}
                  </span>
                  <span className="w-24 shrink-0 text-[11px] font-medium text-zinc-400">{stepKindLabel(step.kind)}</span>
                  <span className="min-w-0 flex-1 text-[13px] leading-5 text-zinc-100">{stepSummary(step)}</span>
                  <IconButton
                    id={`${id}-step-${index}-remove`}
                    label={`Remove step ${index + 1}`}
                    className="size-6 shrink-0 text-zinc-500 hover:bg-red-950/60 hover:text-red-400"
                    disabled={busy !== null || removingIndex === index}
                    onClick={() => {
                      setRemovingIndex(index);
                      void removeRecordedStep(index)
                        .catch((reason: unknown) => setError(reason instanceof Error ? reason.message : String(reason)))
                        .finally(() => setRemovingIndex(null));
                    }}
                  >
                    <X className="size-3" aria-hidden />
                  </IconButton>
                </li>
              ))
            )}
          </ol>
          <div id={`${id}-save`} className="flex flex-wrap gap-x-4 gap-y-2 text-[11px] text-zinc-300">
            <label htmlFor={`${id}-opt-skill`} className="inline-flex cursor-pointer items-center gap-2">
              <input id={`${id}-opt-skill`} type="checkbox" checked={saveSkill} onChange={(event) => setSaveSkill(event.target.checked)} />
              Save as a skill
            </label>
            <label htmlFor={`${id}-opt-gold`} className="inline-flex cursor-pointer items-center gap-2">
              <input
                id={`${id}-opt-gold`}
                type="checkbox"
                checked={saveGoldTrajectory}
                onChange={(event) => setSaveGoldTrajectory(event.target.checked)}
              />
              Save a training example
            </label>
            <label htmlFor={`${id}-opt-flow`} className="inline-flex cursor-pointer items-center gap-2">
              <input id={`${id}-opt-flow`} type="checkbox" checked={saveFlow} onChange={(event) => setSaveFlow(event.target.checked)} />
              Save a flow
            </label>
          </div>
        </section>
      </div>
    );
  }

  const canStart = goal.trim().length > 0 && (scope !== "tabs" || picked.length > 0) && (scope === "desktop" || webTabs.length > 0);

  return (
    <div id={id} className="mx-auto flex w-full max-w-[968px] flex-col gap-4 px-3 py-4">
      <div id={`${id}-intro`}>
        <h2 id={`${id}-title`} className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
          <GraduationCap id={`${id}-title-icon`} className="size-4 text-sky-400" aria-hidden />
          Teach the agent
        </h2>
        <p id={`${id}-lead`} className="mt-1 max-w-2xl text-xs leading-5 text-zinc-400">
          Do the task once. The agent watches the tabs you choose, every page in this window, or the desktop, then saves the lesson.
        </p>
      </div>
      <label id={`${id}-goal-label`} htmlFor={`${id}-goal`} className="flex flex-col gap-1 text-[11px] font-medium text-zinc-300">
        What should this teach?
        <textarea
          id={`${id}-goal`}
          rows={2}
          className={cn(inputClassName, "min-h-16 resize-y text-sm leading-5")}
          placeholder="Sign in, export the report, and download the file"
          value={goal}
          onChange={(event) => setGoal(event.target.value)}
        />
      </label>
      <div id={`${id}-scopes`} role="radiogroup" aria-label="What the agent watches" className="grid gap-2 md:grid-cols-3">
        {SCOPES.map((item) => {
          const selected = scope === item.id;
          const Icon = item.icon;
          return (
            <button
              id={`${id}-scope-${item.id}`}
              key={item.id}
              type="button"
              role="radio"
              aria-checked={selected}
              className={cn(
                "flex flex-col gap-1 rounded-lg px-3 py-3 text-left ring-1 transition-colors",
                focusRing,
                selected ? "bg-sky-950/40 text-zinc-100 ring-sky-700" : "bg-zinc-900/70 text-zinc-300 ring-zinc-800 hover:bg-zinc-900",
              )}
              onClick={() => setScope(item.id)}
            >
              <span className="flex items-center gap-1.5 text-xs font-semibold">
                <Icon className={cn("size-3.5", selected ? "text-sky-300" : "text-zinc-500")} aria-hidden />
                {item.title}
              </span>
              <span className="text-[11px] leading-4 text-zinc-400">{item.detail}</span>
            </button>
          );
        })}
      </div>
      {scope === "tabs" ? (
        <div id={`${id}-tabs`} className="flex flex-col gap-1.5">
          <div id={`${id}-tabs-header`} className="flex items-center justify-between gap-2">
            <h3 id={`${id}-tabs-title`} className="text-[11px] font-semibold text-zinc-300">
              Pages to watch
            </h3>
            <button
              id={`${id}-tabs-all`}
              type="button"
              className={cn("text-[11px] text-sky-300 hover:text-sky-200", focusRing)}
              onClick={() => setPicked(picked.length === webTabs.length ? [] : webTabs.map((tab) => tab.id))}
            >
              {picked.length === webTabs.length ? "Clear" : "Select all"}
            </button>
          </div>
          {webTabs.length === 0 ? (
            <p id={`${id}-tabs-empty`} className="rounded-md bg-zinc-900/70 px-3 py-3 text-xs text-zinc-500 ring-1 ring-zinc-800">
              Open a web page, then pick it here.
            </p>
          ) : (
            <ul id={`${id}-tabs-list`} className="flex max-h-64 flex-col overflow-hidden overflow-y-auto rounded-md">
              {webTabs.map((tab, index) => {
                const checked = picked.includes(tab.id);
                return (
                  <li key={tab.id} id={`${id}-tab-${tab.id}`} className={cn(index % 2 === 0 ? "bg-zinc-900/80" : "bg-zinc-950")}>
                    <label htmlFor={`${id}-tab-${tab.id}-check`} className="flex cursor-pointer items-center gap-2 px-3 py-2">
                      <input
                        id={`${id}-tab-${tab.id}-check`}
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleTab(tab.id)}
                      />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-[13px] leading-5 text-zinc-100">{tab.title || "Untitled"}</span>
                        <span className="block truncate text-[11px] text-zinc-500">{tab.url}</span>
                      </span>
                      {tab.id === activeTabId ? (
                        <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300">Current</span>
                      ) : null}
                    </label>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      ) : null}
      <div id={`${id}-start-row`} className="flex items-center justify-end">
        <Button id={`${id}-start`} variant="primary" disabled={!canStart} onClick={start}>
          <Check id={`${id}-start-icon`} className="size-3.5" aria-hidden />
          Start teaching
        </Button>
      </div>
    </div>
  );
}
