import { useEffect, useRef, useState } from "react";
import type {
  AgentAccess,
  AgentAttachment,
  AgentAutonomy,
  AgentPickedTarget,
  AgentPlanItem,
  AgentRun,
  AssertionResult,
  AssertionSpec,
  ForkOptions,
} from "@type/browser";
import { DEFAULT_ACCESS, viewOnlyAccess, withDefaults } from "./agent-access";
import { applyProfile, detectProfile, profileById } from "./agent-profiles";
import {
  agentAllowRisk,
  agentAnswer,
  agentAnswerDialog,
  agentClear,
  agentCockpit,
  agentContinue,
  agentDeleteRun,
  agentEditMessage,
  agentForkRun,
  agentRateStep,
  agentReply,
  agentResume,
  agentRun,
  agentRunAssertions,
  agentSaveFlow,
  agentSetAccess,
  agentSetAssertions,
  agentSetAutonomy,
  agentSetRunGold,
  agentShowTab,
  agentStart,
  agentStop,
  agentTakeOver,
  agentUpdatePlan,
  createTab,
  currentWindowLabel,
} from "./browser-client";
import { useAgentRuns, useSettings, useTabs } from "./use-browser";

const OPTIONS_KEY = "ce-agent-panel-options";
const TAB_RUNS_KEY = "ce-agent-panel-tab-runs";

export type AgentChatMode = "ask" | "agent";

/** How the next task starts. */
export type AgentDraftOptions = {
  /** Ask looks at the current page. Agent acts within the permissions. */
  mode: AgentChatMode;
  autonomy: AgentAutonomy;
  /** Model override for the next task. Empty means use Settings. */
  model: string;
  access: AgentAccess;
  profileId?: string;
  maxSteps?: number;
  budget?: number;
  maxCostUsd?: number;
  hardStop?: boolean;
};

export type AgentStartRequest = {
  goal: string;
  /** Other tabs whose text the agent reads first. */
  contextTabs?: number[];
  /** Work in a new background tab instead of the selected one. */
  background?: boolean;
  /** Tab the agent should control. Defaults to the active tab, or a web tab / new tab when that is a `ce://` page. */
  tabId?: number;
  /** Overrides the autonomy picked in the panel for this task only. */
  autonomy?: AgentAutonomy;
  /** Guidance for the model that isn't shown as part of the goal. */
  instructions?: string;
  /** Optional access override for this task. */
  access?: AgentAccess;
  /** Images and text files sent with the opening message. */
  attachments?: AgentAttachment[];
  /** DOM elements or lists pinned from the composer. */
  pinnedTargets?: AgentPickedTarget[];
  /** Post-run verification assertions. */
  assertions?: AssertionSpec[];
  maxVerifyRetries?: number;
};

/** Pages the agent can click and type on. */
function isWorkableUrl(url: string) {
  return /^(https?:|file:)/i.test(url);
}

export function isActiveRun(run: AgentRun | null | undefined) {
  return !!run && (run.status === "running" || run.status === "waiting" || run.status === "paused");
}

/** Root agent tasks that belong to a browser tab (not helpers or MCP). */
function isTabChat(run: AgentRun) {
  return run.parent === null && run.source === "agent";
}

function errorOf(reason: unknown) {
  if (typeof reason === "string") {
    return reason;
  }
  if (reason instanceof Error) {
    return reason.message;
  }
  return "Something went wrong.";
}

function windowLabel() {
  try {
    return currentWindowLabel();
  } catch {
    return "main";
  }
}

function loadOptions(): Partial<AgentDraftOptions> {
  try {
    const saved = JSON.parse(localStorage.getItem(OPTIONS_KEY) ?? "{}") as Partial<AgentDraftOptions>;
    const positiveInt = (value: unknown) =>
      typeof value === "number" && Number.isFinite(value) && value >= 0 ? Math.round(value) : undefined;
    const nonNegativeNum = (value: unknown) =>
      typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : undefined;
    return {
      mode: saved.mode === "ask" || saved.mode === "agent" ? saved.mode : undefined,
      autonomy: saved.autonomy === "ask" || saved.autonomy === "auto" || saved.autonomy === "full" ? saved.autonomy : undefined,
      model: typeof saved.model === "string" ? saved.model : undefined,
      access: saved.access && typeof saved.access === "object" ? withDefaults({ ...saved.access, site: "" }) : undefined,
      profileId: typeof saved.profileId === "string" ? saved.profileId : undefined,
      maxSteps: positiveInt(saved.maxSteps),
      budget: positiveInt(saved.budget),
      maxCostUsd: nonNegativeNum(saved.maxCostUsd),
      hardStop: typeof saved.hardStop === "boolean" ? saved.hardStop : undefined,
    };
  } catch {
    return {};
  }
}

function siteHostOf(url: string | undefined) {
  if (!url) {
    return "";
  }
  try {
    const parsed = new URL(url);
    return /^https?:$/.test(parsed.protocol) ? parsed.hostname.replace(/^www\./, "").toLowerCase() : "";
  } catch {
    return "";
  }
}

type TabRunMap = Record<string, number | "new">;

function loadTabRuns(): TabRunMap {
  try {
    const saved = JSON.parse(localStorage.getItem(TAB_RUNS_KEY) ?? "{}") as TabRunMap;
    if (!saved || typeof saved !== "object") {
      return {};
    }
    const next: TabRunMap = {};
    for (const [key, value] of Object.entries(saved)) {
      if (value === "new" || (typeof value === "number" && Number.isFinite(value))) {
        next[key] = value;
      }
    }
    return next;
  } catch {
    return {};
  }
}

function saveTabRuns(map: TabRunMap) {
  localStorage.setItem(TAB_RUNS_KEY, JSON.stringify(map));
}

/** Newest matching chat for a tab, or null when that tab has none. */
function runForTab(windowRuns: AgentRun[], tabId: number | null | undefined): AgentRun | null {
  if (tabId == null) {
    return null;
  }
  return (
    windowRuns.find((item) => isTabChat(item) && item.tabId === tabId && isActiveRun(item)) ??
    windowRuns.find((item) => isTabChat(item) && item.tabId === tabId) ??
    null
  );
}

/** Resolve the run to show for the active tab, honoring an explicit per-tab pick. */
function resolveListed(windowRuns: AgentRun[], tabId: number | null | undefined, binding: number | "new" | undefined): AgentRun | null {
  if (binding === "new") {
    return null;
  }
  if (typeof binding === "number") {
    const picked = windowRuns.find((item) => item.id === binding);
    if (picked) {
      return picked;
    }
  }
  return runForTab(windowRuns, tabId);
}

/** Agent runs for this window, the run on show, and the actions the panel offers. */
export function useAgentRun(acrossWindows = false) {
  const { runs, loaded: runsLoaded } = useAgentRuns();
  const tabs = useTabs();
  const settings = useSettings();
  const label = windowLabel();
  const [tabRuns, setTabRuns] = useState<TabRunMap>(loadTabRuns);
  const [error, setError] = useState<string | null>(null);
  const [details, setDetails] = useState<Record<number, AgentRun>>({});
  const [options, setOptions] = useState<Partial<AgentDraftOptions>>(loadOptions);
  // A page can host a chat whose working tab and run belong to another window.
  const windowRuns = runs.filter((run) => run.window === label || (acrossWindows && run.source === "agent"));
  const activeTab = tabs.windowTabs.find((tab) => tab.id === tabs.activeId) ?? null;
  const activeTabId = activeTab?.id ?? null;
  const tabKey = activeTabId == null ? null : String(activeTabId);
  const binding = tabKey == null ? undefined : tabRuns[tabKey];
  const listed = resolveListed(windowRuns, activeTabId, binding);
  const missingSteps = !!listed && listed.steps.length < listed.stepCount;
  const cached = listed ? details[listed.id] : undefined;
  const run = listed && missingSteps && cached ? { ...listed, steps: cached.steps } : listed;
  const draft: AgentDraftOptions = {
    mode: options.mode ?? "agent",
    autonomy: options.autonomy ?? settings?.automation.defaultAutonomy ?? "ask",
    model: options.model ?? "",
    access: options.access ?? DEFAULT_ACCESS,
    profileId: options.profileId ?? "",
    maxSteps: options.maxSteps ?? settings?.automation.maxSteps,
    budget: options.budget ?? 0,
    maxCostUsd: options.maxCostUsd ?? 0,
    hardStop: options.hardStop ?? false,
  };

  const activeHost = siteHostOf(activeTab?.url);
  const domainProfiles = settings?.automation.domainProfiles;
  const domainProfileId = activeHost ? domainProfiles?.[activeHost] : undefined;
  const lastTabProfile = useRef<string>("");
  const listedActive = isActiveRun(listed);
  useEffect(() => {
    if (activeTabId == null || !activeHost) {
      return;
    }
    const key = `${activeTabId}:${activeHost}:${domainProfileId ?? ""}`;
    if (lastTabProfile.current === key) {
      return;
    }
    lastTabProfile.current = key;
    if (listedActive || !domainProfileId) {
      return;
    }
    const profile = profileById(domainProfileId);
    if (!profile) {
      return;
    }
    const applied = applyProfile(profile);
    setOptions((previous) => {
      const next = {
        ...previous,
        autonomy: applied.autonomy,
        access: applied.access,
        profileId: profile.id,
      };
      localStorage.setItem(OPTIONS_KEY, JSON.stringify(next));
      return next;
    });
  }, [activeTabId, activeHost, domainProfileId, listedActive]);

  const bindTab = (tabId: number | null | undefined, value: number | "new") => {
    if (tabId == null) {
      return;
    }
    const next = { ...loadTabRuns(), [String(tabId)]: value };
    saveTabRuns(next);
    setTabRuns(next);
  };

  // Drop bindings for tabs that no longer exist, and clear stale run ids.
  useEffect(() => {
    if (!tabs.loaded || !runsLoaded) return;
    const runIds = new Set(runs.map((item) => item.id));
    const openTabs = new Set(tabs.allTabs.map((tab) => String(tab.id)));
    // Another window may have bound a chat since our last render.
    const saved = loadTabRuns();
    let changed = false;
    for (const [key, value] of Object.entries(saved)) {
      if (!openTabs.has(key) || (value !== "new" && !runIds.has(value))) {
        delete saved[key];
        changed = true;
      }
    }
    if (changed) saveTabRuns(saved);
    setTabRuns((previous) =>
      Object.keys(previous).length === Object.keys(saved).length &&
      Object.keys(saved).every((key) => previous[key] === saved[key]) ? previous : saved,
    );
  }, [tabs.loaded, tabs.allTabs, runsLoaded, runs]);

  const listedId = listed?.id;
  const listedCount = listed?.stepCount;
  useEffect(() => {
    if (listedId === undefined || !missingSteps || cached?.stepCount === listedCount) {
      return;
    }
    let live = true;
    void agentRun(listedId).then((detail) => {
      if (live && detail) {
        setDetails((previous) => ({ ...previous, [detail.id]: detail }));
      }
    });
    return () => {
      live = false;
    };
  }, [listedId, listedCount, missingSteps, cached?.stepCount]);

  const guard = (action: Promise<unknown>) => {
    setError(null);
    void action.catch((reason: unknown) => setError(errorOf(reason)));
  };

  const start = async ({
    goal,
    contextTabs = [],
    background = false,
    tabId: preferredTab,
    autonomy,
    instructions,
    access: accessOverride,
    attachments,
    pinnedTargets,
    assertions,
    maxVerifyRetries,
  }: AgentStartRequest) => {
    setError(null);
    try {
      let tabId = preferredTab;
      let workInBackground = background;
      if (tabId === undefined && background) {
        tabId = await createTab(undefined, true);
      } else if (tabId === undefined) {
        if (activeTab && isWorkableUrl(activeTab.url)) {
          tabId = activeTab.id;
        } else {
          const other = tabs.windowTabs
            .filter((tab) => isWorkableUrl(tab.url) && !tab.automated)
            .sort((a, b) => b.lastActive - a.lastActive)[0];
          if (other) {
            tabId = other.id;
          } else {
            tabId = await createTab(undefined, true);
            workInBackground = true;
          }
        }
      }
      if (tabId === undefined) {
        setError("Open a tab for the agent to work in.");
        return;
      }
      const resolvedAccess =
        draft.mode === "ask" ? viewOnlyAccess("") : { ...(accessOverride ?? draft.access), site: "" };
      const resolvedAutonomy = autonomy ?? draft.autonomy;
      const detectedProfile = detectProfile(resolvedAccess, resolvedAutonomy);
      const id = await agentStart(tabId, goal, {
        autonomy: resolvedAutonomy,
        model: draft.model,
        background: workInBackground,
        contextTabs: contextTabs.filter((id) => id !== tabId),
        instructions,
        access: resolvedAccess,
        attachments,
        maxSteps: draft.maxSteps && draft.maxSteps > 0 ? draft.maxSteps : undefined,
        budget: draft.budget && draft.budget > 0 ? draft.budget : undefined,
        maxCostUsd: draft.maxCostUsd && draft.maxCostUsd > 0 ? draft.maxCostUsd : undefined,
        hardStop: draft.hardStop || undefined,
        profileId: detectedProfile?.id ?? (draft.profileId || undefined),
        pinnedTargets: pinnedTargets?.length ? pinnedTargets : undefined,
        assertions: assertions?.length ? assertions : undefined,
        maxVerifyRetries,
      });
      // Keep the chat on the tab the user is viewing (e.g. ce://agent), even when work happens elsewhere.
      bindTab(activeTabId ?? tabId, id);
    } catch (reason: unknown) {
      setError(errorOf(reason));
    }
  };

  return {
    runs: windowRuns,
    run,
    activeTab,
    error,
    draft,
    clearError: () => setError(null),
    setDraft: (patch: Partial<AgentDraftOptions>) => {
      setOptions((previous) => {
        const next = { ...previous, ...patch };
        localStorage.setItem(OPTIONS_KEY, JSON.stringify(next));
        return next;
      });
    },
    select: (id: number | null) => {
      if (id == null) {
        bindTab(activeTabId, "new");
        return;
      }
      bindTab(activeTabId, id);
    },
    start,
    newTask: () => bindTab(activeTabId, "new"),
    childrenOf: (id: number) => windowRuns.filter((item) => item.parent === id),
    stop: (id: number) => guard(agentStop(id)),
    answer: (id: number, approval: number, allow: boolean) => guard(agentAnswer(id, approval, allow)),
    answerDialog: (id: number, accept: boolean, text = "") => guard(agentAnswerDialog(id, accept, text)),
    reply: (id: number, text: string, attachments?: AgentAttachment[]) => guard(agentReply(id, text, attachments)),
    followUp: (id: number, text: string, attachments?: AgentAttachment[]) =>
      guard(agentContinue(id, text, activeTab?.id, attachments)),
    editMessage: (id: number, stepIndex: number | null, text: string) => guard(agentEditMessage(id, stepIndex, text)),
    setAutonomy: (id: number, autonomy: AgentAutonomy) => guard(agentSetAutonomy(id, autonomy)),
    setAccess: (id: number, access: AgentAccess) => guard(agentSetAccess(id, access)),
    updatePlan: (id: number, plan: AgentPlanItem[]) => guard(agentUpdatePlan(id, plan)),
    allowRisk: (id: number, risk: string) => guard(agentAllowRisk(id, risk)),
    cockpit: (id: number, action: "retry" | "skip" | "replan" | "verify") => guard(agentCockpit(id, action)),
    takeOver: (id: number) => guard(agentTakeOver(id)),
    resume: (id: number) => guard(agentResume(id)),
    showTab: (tabId: number) => guard(agentShowTab(tabId)),
    saveFlow: (id: number) => guard(agentSaveFlow(id)),
    rateStep: (id: number, stepIndex: number, rating: number, note = "", saveCorrection = false) =>
      guard(
        agentRateStep(id, stepIndex, rating, note, saveCorrection).then((updated) => {
          if (updated) {
            setDetails((previous) => (previous[id] ? { ...previous, [id]: updated } : previous));
          }
        }),
      ),
    setRunGold: (id: number, gold: boolean) =>
      guard(
        agentSetRunGold(id, gold).then((updated) => {
          if (updated) {
            setDetails((previous) => (previous[id] ? { ...previous, [id]: updated } : previous));
          }
        }),
      ),
    setAssertions: (id: number, assertions: AssertionSpec[]) =>
      guard(
        agentSetAssertions(id, assertions).then((updated) => {
          if (updated) {
            setDetails((previous) => (previous[id] ? { ...previous, [id]: updated } : previous));
          }
        }),
      ),
    runAssertions: async (id: number, one?: AssertionSpec): Promise<AssertionResult[]> => {
      setError(null);
      try {
        const results = await agentRunAssertions(id, one);
        if (!one) {
          const detail = await agentRun(id);
          if (detail) {
            setDetails((previous) => ({ ...previous, [id]: detail }));
          }
        }
        return results;
      } catch (reason: unknown) {
        setError(errorOf(reason));
        return [];
      }
    },
    forkRun: async (id: number, stepIndex: number, options: ForkOptions = {}): Promise<number | null> => {
      setError(null);
      try {
        const nextId = await agentForkRun(id, stepIndex, options);
        bindTab(activeTabId, nextId);
        return nextId;
      } catch (reason: unknown) {
        setError(errorOf(reason));
        return null;
      }
    },
    deleteRun: (id: number) => {
      setTabRuns((previous) => {
        let changed = false;
        const next: TabRunMap = {};
        for (const [key, value] of Object.entries(previous)) {
          if (value === id) {
            changed = true;
            next[key] = "new";
            continue;
          }
          next[key] = value;
        }
        if (changed) {
          saveTabRuns(next);
          return next;
        }
        return previous;
      });
      guard(agentDeleteRun(id));
    },
    clear: () => {
      setTabRuns(() => {
        const next: TabRunMap = {};
        saveTabRuns(next);
        return next;
      });
      guard(agentClear());
    },
  };
}

export type AgentController = ReturnType<typeof useAgentRun>;
