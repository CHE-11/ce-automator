import { Fragment, useEffect, useState } from "react";
import { AppWindow, Bell, Brain, ClipboardCopy, Code, Compass, Eye, Globe, HardDrive, History, KeyRound, Layers, Lock, Monitor, RefreshCw, Users } from "lucide-react";
import type { AgentAccess, DesktopProgramRef, DesktopWindowInfo, DesktopWindowRef, TabInfo } from "@type/browser";
import { FavIcon } from "@/components/FavIcon";
import { Toggle } from "@/components/Toggle";
import { ACCESS_TOGGLES, type AccessToggle } from "@/lib/agent-access";
import { listDesktopPrograms, listDesktopWindows } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { agentWindowName } from "@/lib/agent-tabs";
import { useTabs } from "@/lib/use-browser";

const ICONS: Record<AccessToggle, typeof Lock> = {
  readOnly: Eye,
  pageNavigation: Compass,
  tabs: Layers,
  browserData: History,
  files: HardDrive,
  clipboard: ClipboardCopy,
  memory: Brain,
  helpers: Users,
  scripts: Code,
  notifications: Bell,
  desktop: Monitor,
  passwordAutofill: KeyRound,
};

type Props = {
  siteTabs: TabInfo[];
  id: string;
  access: AgentAccess;
  onChange: (access: AgentAccess) => void;
  /** Whether the menu changes the run on show or the next task. */
  scope: "run" | "next";
  /** Site of the selected tab, shown for "This site" before a run fills its own in. */
  currentSite: string;
  /** Settings that switch some access off for every run. */
  blockedBySettings: Partial<Record<AccessToggle, string>>;
};

/** Which sites and which parts of the browser the agent may reach. */
export function AgentAccessOptions({ id, siteTabs, access, onChange, scope, currentSite, blockedBySettings }: Props) {
  const site = access.site || currentSite;
  const tabsState = useTabs();
  const desktopBlocked = !!blockedBySettings.desktop;
  const desktopSelected = access.desktop;
  const siteSelected = !desktopSelected && access.sites === "site";
  const browserSelected = !desktopSelected && access.sites === "browser";

  const pickScope = (sites: AgentAccess["sites"], desktop: boolean) => {
    onChange({ ...access, sites, site: sites === "site" ? access.site : "", desktop });
  };

  const scopeOption = (
    key: string,
    Icon: typeof Lock,
    label: string,
    hint: string,
    selected: boolean,
    onPick: () => void,
    disabled = false,
  ) => (
    <button
      id={`${id}-sites-${key}`}
      type="button"
      role="radio"
      aria-checked={selected}
      disabled={disabled}
      title={hint}
      className={cn(
        "flex w-full items-start gap-2 rounded-md px-2 py-1.5 text-left ring-1 ring-transparent hover:bg-zinc-800/70 disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-transparent",
        selected && "bg-zinc-800 ring-sky-800",
      )}
      onClick={() => {
        if (!disabled) {
          onPick();
        }
      }}
    >
      <Icon id={`${id}-sites-${key}-icon`} className={cn("mt-0.5 size-3.5 shrink-0", selected ? "text-sky-400" : "text-zinc-500")} aria-hidden />
      <span id={`${id}-sites-${key}-body`} className="min-w-0">
        <span id={`${id}-sites-${key}-label`} className="block text-xs text-zinc-100">
          {label}
        </span>
        <span id={`${id}-sites-${key}-hint`} className="block text-[11px] text-zinc-500">
          {hint}
        </span>
      </span>
    </button>
  );

  return (
    <div id={id}>
      <div id={`${id}-title`} className="mb-1.5 flex items-baseline justify-between px-1">
            <span id={`${id}-title-text`} className="text-xs font-semibold text-zinc-100">
              What the agent can reach
            </span>
            <span id={`${id}-scope`} className="text-[10px] text-zinc-500">
              {scope === "run" ? "This run, now" : "Next task"}
            </span>
          </div>
          <div id={`${id}-sites`} role="radiogroup" aria-label="Websites" className="mb-2 flex flex-col gap-1">
            {scopeOption("site", AppWindow, site ? `This site: ${site}` : "This site", "Only pages on this site. Leaving it is refused.", siteSelected, () => pickScope("site", false))}
            {scopeOption("browser", Globe, "Whole browser", "Any site automation may use. Blocked sites stay off.", browserSelected, () => pickScope("browser", false))}
            {scopeOption(
              "browser-desktop",
              Monitor,
              "Browser + Desktop",
              desktopBlocked ? blockedBySettings.desktop ?? "Off in Settings, under Automation." : "Any site, plus the desktop and the programs you allow.",
              desktopSelected,
              () => pickScope("browser", true),
              desktopBlocked,
            )}
          </div>
          {access.desktop && !desktopBlocked ? (
            <ul id={`${id}-desktop`} className="mb-2">
              <DesktopPicker id={`${id}-desktop-picker`} access={access} onChange={onChange} />
            </ul>
          ) : null}
          <ul id={`${id}-toggles`} className="flex flex-col border-t border-zinc-800 pt-1.5">
            {ACCESS_TOGGLES.filter((item) => item.key !== "desktop" && item.key !== "passwordAutofill").map((item) => {
              const Icon = ICONS[item.key];
              const blocked = blockedBySettings[item.key];
              const needsTabs = item.key === "helpers" && !access.tabs;
              const staying = item.key === "pageNavigation" && !access.pageNavigation;
              const hint = blocked
                ?? (needsTabs
                  ? "Turn on other tabs to use helpers."
                  : staying
                    ? site
                      ? `Stay on ${site}. Clicks to its other pages still work. Searching or opening another website in this tab does not.`
                      : "Stay on this site. Clicks to its other pages still work. Searching or opening another website in this tab does not."
                    : item.hint);
              return (
                <Fragment key={item.key}>
                <li id={`${id}-${item.key}`} className="flex items-center gap-2 rounded-md px-1 py-1" title={hint}>
                  <Icon id={`${id}-${item.key}-icon`} className="size-3.5 shrink-0 text-zinc-500" aria-hidden />
                  <span id={`${id}-${item.key}-body`} className="min-w-0 flex-1">
                    <span id={`${id}-${item.key}-label`} className={cn("block text-xs", blocked ? "text-zinc-500" : "text-zinc-100")}>
                      {item.label}
                    </span>
                    <span id={`${id}-${item.key}-hint`} className="block truncate text-[10px] text-zinc-500">
                      {hint}
                    </span>
                  </span>
                  <Toggle
                    id={`${id}-${item.key}-toggle`}
                    size="sm"
                    checked={access[item.key] && !blocked}
                    disabled={!!blocked}
                    aria-label={item.label}
                    onChange={(checked) => onChange({ ...access, [item.key]: checked })}
                  />
                </li>
                {item.key === "tabs" && access.tabs && !blocked ? (
                  <TabPicker
                    id={`${id}-tab-picker`}
                    access={access}
                    tabs={siteTabs}
                    activeId={tabsState.activeId}
                    onChange={onChange}
                  />
                ) : null}
                </Fragment>
              );
            })}
          </ul>
      <p id={`${id}-footer`} className="mt-1.5 border-t border-zinc-800 px-1 pt-1.5 text-[10px] text-zinc-500">
        The browser&apos;s own pages and sites blocked in Settings are always off.
      </p>
    </div>
  );
}

type TabPickerProps = {
  id: string;
  access: AgentAccess;
  tabs: TabInfo[];
  activeId: number | null;
  onChange: (access: AgentAccess) => void;
};

/** All tabs, or only the tabs the user ticks. The run's own tab and tabs it opens stay reachable. */
function TabPicker({ id, access, tabs, activeId, onChange }: TabPickerProps) {
  const chosen = access.allowedTabs ?? [];
  const [choosing, setChoosing] = useState(false);
  const limited = choosing || chosen.length > 0;
  const live = new Set(tabs.map((tab) => tab.id));
  const missing = chosen.filter((tabId) => !live.has(tabId)).length;

  const setChosen = (next: number[]) => onChange({ ...access, allowedTabs: next });
  const toggleTab = (tabId: number, on: boolean) => {
    const next = on ? [...chosen.filter((item) => item !== tabId), tabId] : chosen.filter((item) => item !== tabId);
    // An empty list means every tab, so keep at least one tab ticked while limited.
    if (next.length === 0) {
      return;
    }
    setChosen(next);
  };

  const mode = (value: "all" | "chosen", label: string) => {
    const selected = value === "chosen" ? limited : !limited;
    return (
      <button
        id={`${id}-mode-${value}`}
        type="button"
        role="radio"
        aria-checked={selected}
        className={cn(
          "h-6 flex-1 rounded px-2 text-[11px] font-medium transition-colors",
          selected ? "bg-sky-500/15 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
        )}
        onClick={() => {
          if (value === "all") {
            setChoosing(false);
            setChosen([]);
          } else if (!limited) {
            if (activeId != null && live.has(activeId)) setChosen([activeId]);
            else setChoosing(true);
          }
        }}
      >
        {label}
      </button>
    );
  };

  return (
    <li id={id} className="mb-1 ml-6 mr-1 flex flex-col gap-1.5 rounded-md bg-zinc-950/60 p-1.5 ring-1 ring-zinc-800">
      <div id={`${id}-modes`} role="radiogroup" aria-label="Which tabs" className="flex rounded-md bg-zinc-900 p-0.5 ring-1 ring-zinc-800">
        {mode("all", "Task window")}
        {mode("chosen", "Only these tabs")}
      </div>
      {limited ? (
        <>
          <ul id={`${id}-list`} className="flex max-h-48 flex-col gap-0.5 overflow-y-auto overflow-x-hidden">
            {tabs.map((tab) => {
              const checked = chosen.includes(tab.id);
              const last = checked && chosen.length === 1;
              return (
                <li key={tab.id} id={`${id}-tab-${tab.id}`}>
                  <label
                    id={`${id}-tab-${tab.id}-label`}
                    title={last ? "Keep at least one tab, or choose All tabs" : tab.url}
                    className={cn(
                      "flex min-w-0 cursor-pointer items-center gap-2 rounded px-1.5 py-1 hover:bg-zinc-800/70",
                      last && "cursor-default",
                    )}
                  >
                    <input
                      id={`${id}-tab-${tab.id}-check`}
                      type="checkbox"
                      className="size-3.5 shrink-0 accent-sky-500"
                      checked={checked}
                      disabled={last}
                      onChange={(event) => toggleTab(tab.id, event.target.checked)}
                    />
                    <FavIcon id={`${id}-tab-${tab.id}-icon`} url={tab.url} src={tab.favicon} className="size-3.5 shrink-0" />
                    <span id={`${id}-tab-${tab.id}-title`} className="min-w-0 flex-1 truncate text-[11px] text-zinc-200">
                      {tab.title || tab.url || "New tab"}
                    </span>
                    <span id={`${id}-tab-${tab.id}-window`} className="shrink-0 text-[10px] text-zinc-500">
                      {agentWindowName(tab)}
                    </span>
                    {tab.id === activeId ? (
                      <span id={`${id}-tab-${tab.id}-current`} className="shrink-0 text-[10px] text-zinc-500">
                        current
                      </span>
                    ) : null}
                  </label>
                </li>
              );
            })}
          </ul>
          <p id={`${id}-hint`} className="px-1 text-[10px] leading-4 text-zinc-500">
            {chosen.length ? `${chosen.length} of ${tabs.length} tabs allowed. The task tab and tabs it opens stay reachable.` :
              "Select a tab to apply this limit. The first selection is the task tab unless you mention one with @."}{missing > 0 ? ` ${missing} chosen tab${missing === 1 ? " is" : "s are"} closed.` : ""}
          </p>
        </>
      ) : null}
    </li>
  );
}

type DesktopPickerProps = {
  id: string;
  access: AgentAccess;
  onChange: (access: AgentAccess) => void;
};

function sameWindow(saved: DesktopWindowRef, live: DesktopWindowInfo, windows: DesktopWindowInfo[]) {
  if (saved.id === live.id) {
    return true;
  }
  // A live id wins. Exe and title only stand in once that window has closed.
  if (windows.some((window) => window.id === saved.id)) {
    return false;
  }
  if (!saved.exe || saved.exe.toLowerCase() !== live.exe.toLowerCase() || saved.title !== live.title) {
    return false;
  }
  const first = windows.find(
    (window) => window.exe.toLowerCase() === saved.exe.toLowerCase() && window.title === saved.title,
  );
  return first?.id === live.id;
}

function windowRef(window: DesktopWindowInfo): DesktopWindowRef {
  return { id: window.id, title: window.title, exe: window.exe };
}

/** Whole desktop, or only the windows the user ticks. */
function DesktopPicker({ id, access, onChange }: DesktopPickerProps) {
  const chosen = access.allowedWindows ?? [];
  const limited = access.desktopScope === "windows";
  const [windows, setWindows] = useState<DesktopWindowInfo[]>([]);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);

  const refresh = () => {
    setLoading(true);
    setError("");
    void listDesktopWindows()
      .then((next) => setWindows(next))
      .catch((reason: unknown) => setError(reason instanceof Error ? reason.message : "Couldn't list windows."))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    refresh();
  }, []);

  const setChosen = (next: DesktopWindowRef[]) => onChange({ ...access, desktopScope: "windows", allowedWindows: next });
  const toggleWindow = (window: DesktopWindowInfo, on: boolean) => {
    const next = on
      ? [...chosen.filter((item) => !sameWindow(item, window, windows)), windowRef(window)]
      : chosen.filter((item) => !sameWindow(item, window, windows));
    if (next.length === 0) {
      return;
    }
    setChosen(next);
  };

  const mode = (value: "desktop" | "windows", label: string) => {
    const selected = value === "windows" ? limited : !limited;
    return (
      <button
        id={`${id}-mode-${value}`}
        type="button"
        role="radio"
        aria-checked={selected}
        disabled={value === "windows" && windows.length === 0}
        className={cn(
          "h-6 flex-1 rounded px-2 text-[11px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-40",
          selected ? "bg-sky-500/15 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
        )}
        onClick={() => {
          if (value === "desktop") {
            onChange({ ...access, desktopScope: "desktop", allowedWindows: [] });
            return;
          }
          if (limited) {
            return;
          }
          const first = windows[0];
          if (!first) {
            return;
          }
          setChosen([windowRef(first)]);
        }}
      >
        {label}
      </button>
    );
  };

  const missing = chosen.filter((item) => !windows.some((window) => sameWindow(item, window, windows))).length;

  return (
    <li id={id} className="mb-1 ml-6 mr-1 flex flex-col gap-1.5 rounded-md bg-zinc-950/60 p-1.5 ring-1 ring-zinc-800">
      <div id={`${id}-modes`} role="radiogroup" aria-label="Which windows" className="flex rounded-md bg-zinc-900 p-0.5 ring-1 ring-zinc-800">
        {mode("desktop", "Whole desktop")}
        {mode("windows", "Only these windows")}
      </div>
      {limited ? (
        <>
          <div id={`${id}-toolbar`} className="flex items-center justify-between px-1">
            <span id={`${id}-count`} className="text-[10px] text-zinc-500">
              {loading ? "Looking for windows…" : `${windows.length} open`}
            </span>
            <button
              id={`${id}-refresh`}
              type="button"
              className="inline-flex items-center gap-1 rounded px-1 py-0.5 text-[10px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
              onClick={refresh}
            >
              <RefreshCw id={`${id}-refresh-icon`} className={cn("size-3", loading && "animate-spin")} aria-hidden />
              Refresh
            </button>
          </div>
          {error ? (
            <p id={`${id}-error`} className="px-1 text-[10px] text-red-300">
              {error}
            </p>
          ) : null}
          <ul id={`${id}-list`} className="flex max-h-48 flex-col gap-0.5 overflow-y-auto overflow-x-hidden">
            {windows.map((window) => {
              const checked = chosen.some((item) => sameWindow(item, window, windows));
              const last = checked && chosen.length === 1;
              const rowId = `${id}-window-${window.id}`;
              return (
                <li key={window.id} id={rowId}>
                  <label
                    id={`${rowId}-label`}
                    title={last ? "Keep at least one window, or choose Whole desktop" : window.exe || window.title}
                    className={cn(
                      "flex min-w-0 cursor-pointer items-center gap-2 rounded px-1.5 py-1 hover:bg-zinc-800/70",
                      last && "cursor-default",
                    )}
                  >
                    <input
                      id={`${rowId}-check`}
                      type="checkbox"
                      className="size-3.5 shrink-0 accent-sky-500"
                      checked={checked}
                      disabled={last}
                      onChange={(event) => toggleWindow(window, event.target.checked)}
                    />
                    <span id={`${rowId}-title`} className="min-w-0 flex-1 truncate text-[11px] text-zinc-200">
                      {window.title || window.exe || "Window"}
                    </span>
                    {window.minimized ? (
                      <span id={`${rowId}-minimized`} className="shrink-0 text-[10px] text-zinc-500">
                        minimized
                      </span>
                    ) : (
                      <span id={`${rowId}-exe`} className="max-w-20 shrink-0 truncate text-[10px] text-zinc-500">
                        {window.exe}
                      </span>
                    )}
                  </label>
                </li>
              );
            })}
          </ul>
          <p id={`${id}-hint`} className="px-1 text-[10px] leading-4 text-zinc-500">
            {chosen.length} window{chosen.length === 1 ? "" : "s"} allowed. The agent reads their controls and can only click inside them.
            {missing > 0 ? ` ${missing} chosen window${missing === 1 ? " is" : "s are"} closed.` : ""}
            {windows.length === 0 && !loading ? " No windows are open to pick." : ""}
          </p>
        </>
      ) : (
        <p id={`${id}-desktop-hint`} className="px-1 text-[10px] leading-4 text-zinc-500">
          Every monitor. The agent still reads one window at a time, starting with the one in front.
        </p>
      )}
      <ProgramPicker id={`${id}-programs`} access={access} onChange={onChange} />
    </li>
  );
}

function sameProgram(saved: DesktopProgramRef, live: DesktopProgramRef) {
  return saved.exe.toLowerCase() === live.exe.toLowerCase() || (saved.path !== "" && saved.path.toLowerCase() === live.path.toLowerCase());
}

/** Programs the agent may start. Nothing is ticked until the user allows one. */
function ProgramPicker({ id, access, onChange }: DesktopPickerProps) {
  const chosen = access.allowedPrograms ?? [];
  const [programs, setPrograms] = useState<DesktopProgramRef[]>([]);
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);

  const refresh = () => {
    setLoading(true);
    setError("");
    void listDesktopPrograms()
      .then((next) => setPrograms(next))
      .catch((reason: unknown) => setError(reason instanceof Error ? reason.message : "Couldn't list programs."))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    refresh();
  }, []);

  const rows = [
    ...chosen.filter((item) => !programs.some((program) => sameProgram(item, program))),
    ...programs,
  ].filter((program) => {
    if (program.hidden) {
      return false;
    }
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return true;
    }
    return program.name.toLowerCase().includes(needle) || program.exe.toLowerCase().includes(needle);
  });

  const toggleProgram = (program: DesktopProgramRef, on: boolean) => {
    const next = on
      ? [...chosen.filter((item) => !sameProgram(item, program)), { name: program.name, exe: program.exe, path: program.path }]
      : chosen.filter((item) => !sameProgram(item, program));
    onChange({ ...access, allowedPrograms: next });
  };

  return (
    <div id={id} className="flex flex-col gap-1 border-t border-zinc-800 pt-1.5">
      <div id={`${id}-toolbar`} className="flex items-center justify-between px-1">
        <span id={`${id}-title`} className="text-[10px] font-medium text-zinc-300">
          Programs it may open
        </span>
        <button
          id={`${id}-refresh`}
          type="button"
          className="inline-flex items-center gap-1 rounded px-1 py-0.5 text-[10px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
          onClick={refresh}
        >
          <RefreshCw id={`${id}-refresh-icon`} className={cn("size-3", loading && "animate-spin")} aria-hidden />
          Refresh
        </button>
      </div>
      <input
        id={`${id}-search`}
        type="search"
        value={query}
        placeholder="Search programs"
        className="h-6 rounded bg-zinc-900 px-2 text-[11px] text-zinc-200 ring-1 ring-zinc-800 outline-none placeholder:text-zinc-600"
        onChange={(event) => setQuery(event.target.value)}
      />
      {error ? (
        <p id={`${id}-error`} className="px-1 text-[10px] text-red-300">
          {error}
        </p>
      ) : null}
      <ul id={`${id}-list`} className="flex max-h-40 flex-col gap-0.5 overflow-y-auto overflow-x-hidden">
        {rows.map((program) => {
          const checked = chosen.some((item) => sameProgram(item, program));
          const rowId = `${id}-program-${program.exe.replace(/[^a-zA-Z0-9]+/g, "-")}-${program.path.length}`;
          return (
            <li key={`${program.exe}-${program.path}`} id={rowId}>
              <label id={`${rowId}-label`} title={program.path} className="flex min-w-0 cursor-pointer items-center gap-2 rounded px-1.5 py-1 hover:bg-zinc-800/70">
                <input
                  id={`${rowId}-check`}
                  type="checkbox"
                  className="size-3.5 shrink-0 accent-sky-500"
                  checked={checked}
                  onChange={(event) => toggleProgram(program, event.target.checked)}
                />
                <span id={`${rowId}-name`} className="min-w-0 flex-1 truncate text-[11px] text-zinc-200">
                  {program.name || program.exe}
                </span>
                <span id={`${rowId}-exe`} className="max-w-24 shrink-0 truncate text-[10px] text-zinc-500">
                  {program.exe}
                </span>
              </label>
            </li>
          );
        })}
      </ul>
      <p id={`${id}-hint`} className="px-1 text-[10px] leading-4 text-zinc-500">
        {loading
          ? "Looking for programs…"
          : chosen.length === 0
            ? "None allowed. The agent cannot open a program until you tick one."
            : `${chosen.length} program${chosen.length === 1 ? "" : "s"} allowed. Anything else is refused.`}
        {!loading && rows.length === 0 ? " No programs match." : ""}
      </p>
    </div>
  );
}
