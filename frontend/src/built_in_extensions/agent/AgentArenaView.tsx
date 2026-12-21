import { useEffect, useMemo, useState } from "react";
import { Columns2, Crown, Lock, Plus, Rocket, Square, Trash2, X } from "lucide-react";
import type { AgentRun, ArenaEntry, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { Toggle } from "@/components/Toggle";
import { DEFAULT_ACCESS } from "@/lib/agent-access";
import { agentPickArenaWinner, agentStartArena, agentStopArena, listAiModelsForProvider } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { isActiveRun } from "@/lib/use-agent-run";
import { formatCost, runCost, useModelPrice } from "@/lib/use-model-prices";
import { formatElapsed, formatTokens, inputClassName, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type Props = {
  id?: string;
  runs: AgentRun[];
  tabs: TabInfo[];
  activeTabId: number | null;
  initialPrompt?: string;
  onSelectRun: (id: number) => void;
  onNotice?: (text: string) => void;
  onClose: () => void;
};

type ArenaMode = "models" | "tabs";
type Provider = "openai" | "claude" | "local" | "custom";

type Lane = {
  key: number;
  label: string;
  provider: Provider;
  model: string;
  tabId: number | null;
};

const PROVIDERS: { value: Provider; label: string }[] = [
  { value: "local", label: "Local" },
  { value: "openai", label: "OpenAI" },
  { value: "claude", label: "Claude" },
  { value: "custom", label: "Custom" },
];

const MAX_LANES = 3;
const MAX_ARENAS = 6;
const LABELS = ["A", "B", "C"];

let laneKey = 0;

function newLane(index: number, provider: Provider = "local", tabId: number | null = null): Lane {
  laneKey += 1;
  return { key: laneKey, label: `Lane ${LABELS[index] ?? index + 1}`, provider, model: "", tabId };
}

function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function latestThumb(run: AgentRun) {
  for (let index = run.steps.length - 1; index >= 0; index -= 1) {
    if (run.steps[index].thumb) {
      return run.steps[index].thumb;
    }
  }
  return null;
}

/** Cost cell. A component of its own because each lane's model needs its own price lookup. */
function LaneCost({ run }: { run: AgentRun }) {
  const price = useModelPrice(run.model);
  const cost = runCost(price, run.tokensIn, run.tokensOut);
  return <>{cost === null ? "—" : formatCost(cost)}</>;
}

type ArenaGroup = { arenaId: string; runs: AgentRun[]; started: number };

export function AgentArenaView({ id = "agent-arena", runs, tabs, activeTabId, initialPrompt = "", onSelectRun, onNotice, onClose }: Props) {
  const [mode, setMode] = useState<ArenaMode>("models");
  const [prompt, setPrompt] = useState(initialPrompt);
  const [lanes, setLanes] = useState<Lane[]>(() => [newLane(0), newLane(1)]);
  const [readOnly, setReadOnly] = useState(true);
  const [closeLosers, setCloseLosers] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [models, setModels] = useState<Record<string, string[]>>({});
  const [selectedArena, setSelectedArena] = useState<string | null>(null);
  const [activeLane, setActiveLane] = useState(0);
  const [winners, setWinners] = useState<Record<string, number>>({});
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    setPrompt(initialPrompt);
  }, [initialPrompt]);

  // Load model suggestions once per provider in use.
  const providersInUse = mode === "models" ? Array.from(new Set(lanes.map((lane) => lane.provider))) : [];
  const providerKey = providersInUse.join(",");
  useEffect(() => {
    for (const provider of providerKey ? providerKey.split(",") : []) {
      if (models[provider]) {
        continue;
      }
      void listAiModelsForProvider(provider)
        .then((list) => setModels((previous) => ({ ...previous, [provider]: list })))
        .catch(() => setModels((previous) => ({ ...previous, [provider]: [] })));
    }
  }, [providerKey, models]);

  const groups = useMemo<ArenaGroup[]>(() => {
    const byId = new Map<string, AgentRun[]>();
    for (const run of runs) {
      if (run.arenaId) {
        byId.set(run.arenaId, [...(byId.get(run.arenaId) ?? []), run]);
      }
    }
    return Array.from(byId, ([arenaId, members]) => ({
      arenaId,
      runs: members.sort((a, b) => (a.arenaLabel ?? "").localeCompare(b.arenaLabel ?? "") || a.id - b.id),
      started: Math.min(...members.map((member) => member.started)),
    }))
      .sort((a, b) => b.started - a.started)
      .slice(0, MAX_ARENAS);
  }, [runs]);

  const arena = groups.find((group) => group.arenaId === selectedArena) ?? groups[0] ?? null;
  const arenaActive = !!arena && arena.runs.some(isActiveRun);

  useEffect(() => {
    if (!arenaActive) {
      return;
    }
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [arenaActive]);

  useEffect(() => {
    setActiveLane(0);
  }, [arena?.arenaId]);

  const changeMode = (next: ArenaMode) => {
    if (next === mode) {
      return;
    }
    setMode(next);
    setReadOnly(next === "models");
    if (next === "tabs") {
      const open = tabs.filter((tab) => /^(https?:|file:)/i.test(tab.url));
      setLanes((previous) =>
        previous.map((lane, index) => ({
          ...lane,
          tabId: lane.tabId ?? open[index]?.id ?? (index === 0 ? activeTabId : null),
        })),
      );
    }
  };

  const updateLane = (key: number, patch: Partial<Lane>) =>
    setLanes((previous) => previous.map((lane) => (lane.key === key ? { ...lane, ...patch } : lane)));

  const addLane = () =>
    setLanes((previous) => (previous.length >= MAX_LANES ? previous : [...previous, newLane(previous.length, "local")]));

  const removeLane = (key: number) => setLanes((previous) => (previous.length <= 2 ? previous : previous.filter((lane) => lane.key !== key)));

  const tabsOk = mode !== "tabs" || lanes.every((lane) => lane.tabId !== null);
  const canLaunch = !launching && prompt.trim().length > 0 && lanes.length >= 2 && tabsOk && (mode === "tabs" || activeTabId !== null);

  const launch = async () => {
    const goal = prompt.trim();
    if (!goal) {
      return;
    }
    const startTab = mode === "tabs" ? (lanes[0].tabId ?? activeTabId) : activeTabId;
    if (startTab === null) {
      onNotice?.("Open a page tab to start an arena.");
      return;
    }
    const entries: ArenaEntry[] = lanes.map((lane) =>
      mode === "models"
        ? { label: lane.label, provider: lane.provider, model: lane.model.trim() }
        : { label: lane.label, model: lane.model.trim(), tabId: lane.tabId },
    );
    setLaunching(true);
    try {
      const session = await agentStartArena(startTab, goal, entries, mode, {
        access: { ...DEFAULT_ACCESS, readOnly },
      });
      setSelectedArena(session.arenaId);
      onNotice?.(`Arena started with ${session.runIds.length} lanes.`);
    } catch (error) {
      onNotice?.(errorText(error));
    } finally {
      setLaunching(false);
    }
  };

  const stopArena = async () => {
    if (!arena) {
      return;
    }
    try {
      const count = await agentStopArena(arena.arenaId);
      onNotice?.(count > 0 ? `Stopped ${count} ${count === 1 ? "lane" : "lanes"}.` : "No running lanes to stop.");
    } catch (error) {
      onNotice?.(errorText(error));
    }
  };

  const pickWinner = async (run: AgentRun) => {
    if (!arena) {
      return;
    }
    try {
      await agentPickArenaWinner(arena.arenaId, run.id, closeLosers);
      setWinners((previous) => ({ ...previous, [arena.arenaId]: run.id }));
      onNotice?.(`Picked ${run.arenaLabel ?? `run #${run.id}`} as the winner.`);
    } catch (error) {
      onNotice?.(errorText(error));
    }
  };

  const winnerId = arena ? (winners[arena.arenaId] ?? arena.runs.find((run) => run.gold)?.id) : undefined;
  const openTabs = tabs.filter((tab) => /^(https?:|file:)/i.test(tab.url));
  const laneCount = arena?.runs.length ?? 0;

  return (
    <section id={id} className="@container flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3">
      <header id={`${id}-header`} className="flex items-center gap-2">
        <Columns2 id={`${id}-icon`} className="size-4 shrink-0 text-sky-400" aria-hidden />
        <div id={`${id}-title`} className="min-w-0 flex-1 text-xs font-medium text-zinc-100">
          Arena
        </div>
        <IconButton id={`${id}-close`} label="Close Arena" className="size-6" onClick={onClose}>
          <X aria-hidden />
        </IconButton>
      </header>

      <div id={`${id}-launch`} className="flex flex-col gap-2 rounded-lg bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
        <div id={`${id}-mode`} role="tablist" className="inline-flex self-start rounded-md bg-zinc-950 p-0.5 ring-1 ring-zinc-800">
          {(
            [
              ["models", "Compare Models"],
              ["tabs", "Compare Tabs"],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              id={`${id}-mode-${value}`}
              type="button"
              role="tab"
              aria-selected={mode === value}
              className={cn(
                "rounded px-2 py-1 text-[11px] transition-colors",
                mode === value ? "bg-zinc-700 text-zinc-100" : "text-zinc-400 hover:text-zinc-200",
              )}
              onClick={() => changeMode(value)}
            >
              {label}
            </button>
          ))}
        </div>
        <textarea
          id={`${id}-prompt`}
          className={cn(inputClassName, "min-h-14 resize-none text-xs")}
          rows={2}
          value={prompt}
          placeholder={mode === "models" ? "Prompt to run on every model…" : "Prompt to run on every tab…"}
          onChange={(event) => setPrompt(event.target.value)}
        />
        <div id={`${id}-lanes`} className="flex flex-col gap-1.5">
          {lanes.map((lane, index) => (
            <div key={lane.key} id={`${id}-lane-cfg-${index}`} className="flex flex-wrap items-center gap-1.5">
              <input
                id={`${id}-lane-cfg-${index}-label`}
                className={cn(inputClassName, "h-7 w-20 py-0 text-xs")}
                value={lane.label}
                aria-label="Lane label"
                onChange={(event) => updateLane(lane.key, { label: event.target.value })}
              />
              {mode === "models" ? (
                <>
                  <select
                    id={`${id}-lane-cfg-${index}-provider`}
                    className={cn(inputClassName, "h-7 w-24 py-0 text-xs")}
                    value={lane.provider}
                    aria-label="Provider"
                    onChange={(event) => updateLane(lane.key, { provider: event.target.value as Provider, model: "" })}
                  >
                    {PROVIDERS.map((provider) => (
                      <option key={provider.value} value={provider.value}>
                        {provider.label}
                      </option>
                    ))}
                  </select>
                  <input
                    id={`${id}-lane-cfg-${index}-model`}
                    className={cn(inputClassName, "h-7 min-w-32 flex-1 py-0 text-xs")}
                    list={`${id}-models-${lane.provider}`}
                    value={lane.model}
                    placeholder="Model (blank = provider default)"
                    aria-label="Model"
                    onChange={(event) => updateLane(lane.key, { model: event.target.value })}
                  />
                </>
              ) : (
                <select
                  id={`${id}-lane-cfg-${index}-tab`}
                  className={cn(inputClassName, "h-7 min-w-32 flex-1 py-0 text-xs")}
                  value={lane.tabId ?? ""}
                  aria-label="Tab"
                  onChange={(event) => updateLane(lane.key, { tabId: event.target.value === "" ? null : Number(event.target.value) })}
                >
                  <option value="">Choose a tab…</option>
                  {openTabs.map((tab) => (
                    <option key={tab.id} value={tab.id}>
                      {(tab.title || tab.url).slice(0, 60)}
                    </option>
                  ))}
                </select>
              )}
              <IconButton
                id={`${id}-lane-cfg-${index}-remove`}
                label="Remove lane"
                className="size-6"
                disabled={lanes.length <= 2}
                onClick={() => removeLane(lane.key)}
              >
                <Trash2 aria-hidden />
              </IconButton>
            </div>
          ))}
          {PROVIDERS.map((provider) => (
            <datalist key={provider.value} id={`${id}-models-${provider.value}`}>
              {(models[provider.value] ?? []).map((model) => (
                <option key={model} value={model} />
              ))}
            </datalist>
          ))}
          <Button id={`${id}-add-lane`} size="xs" variant="ghost" className="self-start" disabled={lanes.length >= MAX_LANES} onClick={addLane}>
            <Plus className="size-3" aria-hidden />
            Add lane
          </Button>
        </div>
        <div id={`${id}-launch-row`} className="flex flex-wrap items-center gap-2">
          <label id={`${id}-readonly`} className="inline-flex items-center gap-1.5 text-[11px] text-zinc-300" title="Lanes can browse and read, but not click, type, or save.">
            <Toggle id={`${id}-readonly-toggle`} size="sm" checked={readOnly} onChange={setReadOnly} aria-label="Read-only lock" />
            <Lock className="size-3 text-zinc-500" aria-hidden />
            Read-only lock
          </label>
          <div className="ml-auto flex items-center gap-1.5">
            <Button id={`${id}-stop`} size="sm" variant="destructiveOutline" disabled={!arenaActive} onClick={() => void stopArena()}>
              <Square className="size-3.5" aria-hidden />
              Stop Arena
            </Button>
            <Button id={`${id}-launch-btn`} size="sm" variant="primary" disabled={!canLaunch} onClick={() => void launch()}>
              <Rocket className="size-3.5" aria-hidden />
              {launching ? "Launching…" : "Launch Arena"}
            </Button>
          </div>
        </div>
        {!readOnly ? (
          <div id={`${id}-readonly-warning`} className="text-[10px] text-amber-300">
            Lanes can act on pages. Racing writable lanes on the same site may conflict.
          </div>
        ) : null}
      </div>

      {groups.length === 0 ? (
        <div id={`${id}-empty`} className="rounded-lg border border-dashed border-zinc-800 p-6 text-center text-xs text-zinc-500">
          No arenas yet. Launch one to race models or tabs side by side.
        </div>
      ) : arena ? (
        <>
          {groups.length > 1 ? (
            <div id={`${id}-recent`} className="flex flex-wrap items-center gap-1">
              {groups.map((group) => (
                <button
                  key={group.arenaId}
                  id={`${id}-recent-${group.arenaId}`}
                  type="button"
                  title={group.runs[0]?.goal}
                  className={cn(
                    "max-w-40 truncate rounded-full px-2 py-0.5 text-[10px] ring-1",
                    group.arenaId === arena.arenaId
                      ? "bg-sky-950/60 text-sky-200 ring-sky-800/70"
                      : "bg-zinc-900 text-zinc-400 ring-zinc-800 hover:text-zinc-200",
                  )}
                  onClick={() => setSelectedArena(group.arenaId)}
                >
                  {group.runs[0]?.goal ?? group.arenaId}
                </button>
              ))}
            </div>
          ) : null}

          <div id={`${id}-goal`} className="line-clamp-2 text-[11px] text-zinc-400" title={arena.runs[0]?.goal}>
            {arena.runs[0]?.goal}
          </div>

          <div id={`${id}-scorecard`} className="overflow-x-auto rounded-lg ring-1 ring-zinc-800">
            <table id={`${id}-scorecard-table`} className="w-full min-w-max border-collapse text-left text-[11px]">
              <thead className="bg-zinc-900 text-[10px] uppercase text-zinc-500">
                <tr>
                  {["Lane", "Model", "Status", "Elapsed", "Actions", "Tokens", "Cost", ""].map((heading) => (
                    <th key={heading || "pick"} className="px-2 py-1.5 font-medium">
                      {heading}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {arena.runs.map((run) => {
                  const active = isActiveRun(run);
                  const isWinner = winnerId === run.id;
                  return (
                    <tr key={run.id} id={`${id}-score-${run.id}`} className={cn("border-t border-zinc-800", isWinner && "bg-emerald-950/30")}>
                      <td className="px-2 py-1.5 text-zinc-200">
                        <button type="button" className="inline-flex items-center gap-1 hover:underline" onClick={() => onSelectRun(run.id)}>
                          {isWinner ? <Crown className="size-3 text-amber-300" aria-hidden /> : null}
                          {run.arenaLabel ?? `#${run.id}`}
                        </button>
                      </td>
                      <td className="max-w-40 truncate px-2 py-1.5 text-zinc-400" title={run.model}>
                        {run.provider ? `${run.provider} · ` : ""}
                        {run.model || "default"}
                      </td>
                      <td className="px-2 py-1.5">
                        <span className="inline-flex items-center gap-1.5 text-zinc-300">
                          <span className={cn("size-1.5 rounded-full", STATUS_TONE[run.status], run.status === "running" && "animate-pulse")} />
                          {run.approval ? "Needs you" : STATUS_TEXT[run.status]}
                        </span>
                      </td>
                      <td className="px-2 py-1.5 tabular-nums text-zinc-400">{formatElapsed((run.finished || now) - run.started)}</td>
                      <td className="px-2 py-1.5 tabular-nums text-zinc-400">{run.actions}</td>
                      <td className="px-2 py-1.5 tabular-nums text-zinc-400">{formatTokens(run.tokensIn + run.tokensOut)}</td>
                      <td className="px-2 py-1.5 tabular-nums text-zinc-400">
                        <LaneCost run={run} />
                      </td>
                      <td className="px-2 py-1.5">
                        <Button
                          id={`${id}-pick-${run.id}`}
                          size="xs"
                          variant={isWinner ? "primary" : "secondary"}
                          disabled={active || winnerId !== undefined}
                          title={active ? "Wait for the lane to finish" : undefined}
                          onClick={() => void pickWinner(run)}
                        >
                          <Crown className="size-3" aria-hidden />
                          {isWinner ? "Winner" : "Pick Winner"}
                        </Button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <label id={`${id}-close-losers`} className="inline-flex items-center gap-1.5 self-start text-[11px] text-zinc-400">
            <Toggle id={`${id}-close-losers-toggle`} size="sm" checked={closeLosers} onChange={setCloseLosers} aria-label="Close losing tabs" />
            Close losing tabs when picking a winner
          </label>

          {laneCount > 1 ? (
            <div id={`${id}-lane-switcher`} role="tablist" className="flex gap-1 @3xl:hidden">
              {arena.runs.map((run, index) => (
                <button
                  key={run.id}
                  id={`${id}-lane-tab-${run.id}`}
                  type="button"
                  role="tab"
                  aria-selected={index === activeLane}
                  className={cn(
                    "flex-1 truncate rounded px-2 py-1 text-[11px] ring-1",
                    index === activeLane ? "bg-zinc-700 text-zinc-100 ring-zinc-600" : "bg-zinc-900 text-zinc-400 ring-zinc-800",
                  )}
                  onClick={() => setActiveLane(index)}
                >
                  {run.arenaLabel ?? `#${run.id}`}
                </button>
              ))}
            </div>
          ) : null}

          <div id={`${id}-panes`} className={cn("grid grid-cols-1 gap-2", laneCount >= 3 ? "@3xl:grid-cols-3" : "@3xl:grid-cols-2")}>
            {arena.runs.map((run, index) => {
              const thumb = latestThumb(run);
              const recent = run.steps.slice(-6).reverse();
              return (
                <article
                  key={run.id}
                  id={`${id}-pane-${run.id}`}
                  className={cn(
                    "min-w-0 flex-col gap-2 rounded-lg bg-zinc-900/70 p-2 ring-1",
                    index === activeLane ? "flex" : "hidden @3xl:flex",
                    winnerId === run.id ? "ring-emerald-700/70" : "ring-zinc-800",
                  )}
                >
                  <div className="flex items-center gap-1.5 text-xs text-zinc-200">
                    <span className={cn("size-2 shrink-0 rounded-full", STATUS_TONE[run.status])} />
                    <span className="min-w-0 flex-1 truncate">{run.arenaLabel ?? `#${run.id}`}</span>
                    <Button id={`${id}-pane-${run.id}-open`} size="xs" variant="ghost" onClick={() => onSelectRun(run.id)}>
                      Open
                    </Button>
                  </div>
                  <div className="relative aspect-video w-full overflow-hidden rounded bg-zinc-950 ring-1 ring-zinc-800">
                    {thumb ? (
                      <img src={thumb} alt="" className="size-full object-cover object-top" draggable={false} />
                    ) : (
                      <div className="flex size-full items-center justify-center text-[10px] text-zinc-600">No preview yet</div>
                    )}
                  </div>
                  <ol id={`${id}-pane-${run.id}-steps`} className="flex flex-col gap-0.5 text-[11px] text-zinc-400">
                    {recent.length === 0 ? <li className="text-zinc-600">No steps yet</li> : null}
                    {recent.map((step, stepIndex) => (
                      <li key={`${step.at}-${stepIndex}`} className="truncate" title={step.text}>
                        {step.text || step.kind}
                      </li>
                    ))}
                  </ol>
                  {run.result.trim() ? (
                    <div
                      id={`${id}-pane-${run.id}-result`}
                      className="max-h-48 overflow-y-auto whitespace-pre-wrap break-words rounded bg-zinc-950/70 p-2 text-[11px] leading-relaxed text-zinc-300"
                    >
                      {run.result}
                    </div>
                  ) : null}
                </article>
              );
            })}
          </div>
        </>
      ) : null}
    </section>
  );
}
