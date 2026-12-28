import { useEffect, useRef, useState } from "react";
import { Eye, Hand, KeyRound, PanelLeftClose, PanelLeftOpen, PanelRight, PanelRightOpen, Play, Rocket, Square, Zap } from "lucide-react";
import type {
  AgentAccess,
  AgentAttachment,
  AgentAutonomy,
  DesktopProgramRef,
  AgentDemoState,
  AgentPickedTarget,
  AgentRun,
  AgentStep,
  BrowserSettings,
  TabInfo,
} from "@type/browser";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { grantMentionedPrograms, viewOnlyAccess, withDefaults, type AccessToggle } from "@/lib/agent-access";
import { autonomyLabel } from "@/lib/agent-autonomy";
import { agentSiteTabs } from "@/lib/agent-tabs";
import { parseAgentInput, type ComposerMode } from "@/lib/agent-commands";
import { fontStack, normalizeAgentFont } from "@/lib/appearance";
import { modelLikelyAcceptsVision } from "@/lib/ai/model-label";
import { AI_INPUT_TOKENS, AI_OUTPUT_TOKENS } from "@/lib/ai/token-limits";
import {
  agentCaptureDiagnostics,
  agentSetAccess,
  agentDemoCurrent,
  agentDemoStart,
  agentDemoStop,
  agentMemorySave,
  agentPickTarget,
  flowTestTarget,
  onAgentDemoChanged,
  openInWindow,
  saveSettings,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";
import { useAgentStream } from "@/lib/use-agent-stream";
import { isActiveRun, useAgentRun } from "@/lib/use-agent-run";
import { useAppearanceState, useSettings, useTabs } from "@/lib/use-browser";
import { formatCost, runCost, useModelPrice } from "@/lib/use-model-prices";
import { AgentApproval } from "./AgentApproval";
import { AgentArenaView } from "./AgentArenaView";
import { AgentCockpit } from "./AgentCockpit";
import { AgentComposer } from "./AgentComposer";
import { AgentError } from "./AgentError";
import { AgentGoalCard } from "./AgentGoalCard";
import { AgentHeader, openAiSettings, type AgentPanelView } from "./AgentHeader";
import { AgentPageTools } from "./AgentPageTools";
import { AgentPermissionsMenu } from "./AgentPermissionsMenu";
import { AgentModePicker, type AgentChatMode } from "./AgentModePicker";
import { AgentInspector } from "./AgentInspector";
import { AgentLaunchpad } from "./AgentLaunchpad";
import { AgentLimitsMenu } from "./AgentLimitsMenu";
import { AgentModelPicker } from "./AgentModelPicker";
import { AgentLiveView } from "./AgentLiveView";
import { AgentPageStatus } from "./AgentPageStatus";
import { AgentPlaybookModal } from "./AgentPlaybookModal";
import { AgentRunDiffView } from "./AgentRunDiffView";
import { AgentSwarmBoard } from "./AgentSwarmBoard";
import { AgentTeachBanner } from "./AgentTeachBanner";
import { AgentTrainingStudio } from "./AgentTrainingStudio";
import { AgentMemoryView } from "./AgentMemoryView";
import { AgentToolsView } from "./AgentToolsView";
import { AgentChatPins } from "./AgentChatPins";
import { AgentResult } from "./AgentResult";
import { AgentRunList } from "./AgentRunList";
import { type AgentTimelineFilter } from "./agent-timeline-filter";
import { AgentTimeline } from "./AgentTimeline";
import { AgentTimelineSearch } from "./AgentTimelineSearch";
import { searchTimeline } from "@/lib/agent-timeline-search";
import { formatTokens, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

const SIDEBAR_WIDTH_KEY = "ce-agent-page-sidebar-width";
const SIDEBAR_OPEN_KEY = "ce-agent-page-sidebar-open";
const INSPECTOR_OPEN_KEY = "ce-agent-page-inspector-open";
const INSPECTOR_WIDTH_KEY = "ce-agent-page-inspector-width";
const SIDEBAR_DEFAULT = 360;
const SIDEBAR_MIN = 220;
const SIDEBAR_MAX = 560;
const INSPECTOR_DEFAULT = 380;
const INSPECTOR_MIN = 280;
const INSPECTOR_MAX = 640;

function readInspectorOpen(page: boolean) {
  if (!page) {
    return false;
  }
  try {
    const raw = localStorage.getItem(INSPECTOR_OPEN_KEY);
    return raw === null ? true : raw === "1";
  } catch {
    return true;
  }
}

/** Older runs stored the goal only on the card; show it as the first chat message. */
function chatSteps(run: AgentRun): AgentStep[] {
  const goal = run.goal.trim();
  if (!goal) {
    return run.steps;
  }
  const already = run.steps.some((step) => step.kind === "user" && step.text.trim() === goal);
  if (already) {
    return run.steps;
  }
  return [
    {
      kind: "user",
      text: run.goal,
      detail: "",
      thumb: null,
      at: run.started,
      px: null,
      py: null,
      px2: null,
      py2: null,
    },
    ...run.steps,
  ];
}

function clampSidebarWidth(size: number) {
  return Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, Math.round(size)));
}

function readSidebarOpen() {
  try {
    const raw = localStorage.getItem(SIDEBAR_OPEN_KEY);
    return raw === null ? true : raw === "1";
  } catch {
    return true;
  }
}

function readSidebarWidth() {
  try {
    const raw = localStorage.getItem(SIDEBAR_WIDTH_KEY);
    if (!raw) {
      return SIDEBAR_DEFAULT;
    }
    const value = Number(raw);
    return Number.isFinite(value) ? clampSidebarWidth(value) : SIDEBAR_DEFAULT;
  } catch {
    return SIDEBAR_DEFAULT;
  }
}

function clampInspectorWidth(size: number) {
  return Math.min(INSPECTOR_MAX, Math.max(INSPECTOR_MIN, Math.round(size)));
}

function readInspectorWidth() {
  try {
    const raw = localStorage.getItem(INSPECTOR_WIDTH_KEY);
    if (!raw) {
      return INSPECTOR_DEFAULT;
    }
    const value = Number(raw);
    return Number.isFinite(value) ? clampInspectorWidth(value) : INSPECTOR_DEFAULT;
  } catch {
    return INSPECTOR_DEFAULT;
  }
}

/** Host of a web page without `www.`, or blank for other pages. */
function siteOf(url: string) {
  try {
    const parsed = new URL(url);
    return /^https?:$/.test(parsed.protocol) ? parsed.hostname.replace(/^www\./, "") : "";
  } catch {
    return "";
  }
}

const CONVERSATION_NOTE = "The user did not attach a tab. Answer in conversation. Do not open or use a browser tab unless they asked for one.";

function conversationInstructions(instructions: string | undefined, conversation: boolean) {
  if (!conversation) {
    return instructions;
  }
  const base = instructions?.trim() ?? "";
  return base ? `${base}\n\n${CONVERSATION_NOTE}` : CONVERSATION_NOTE;
}

/** Tabs the user named in the message, then tabs they ticked. An empty allow-list is not a selection. */
function explicitSiteTab(contextTabs: number[], allowedTabs: number[] | undefined, windowTabs: TabInfo[]) {
  const open = new Set(windowTabs.filter((tab) => /^(https?:|file:)/i.test(tab.url) && !tab.automated).map((tab) => tab.id));
  const mentioned = contextTabs.filter((id) => open.has(id));
  const selected = (allowedTabs ?? []).filter((id) => open.has(id));
  const ordered = [...new Set([...mentioned, ...selected])];
  const tabId = ordered[0];
  if (tabId == null) {
    return null;
  }
  return { tabId, contextTabs: ordered.filter((id) => id !== tabId) };
}

/** Whether `url` is one of `sites` or a subdomain of one. */
function siteBlocked(sites: string[] | undefined, url: string) {
  const host = siteOf(url);
  if (!host || !sites?.length) {
    return false;
  }
  return sites.some((site) => host === site || host.endsWith(`.${site}`));
}

export type AgentWorkspaceLayout = "panel" | "page";

type Props = {
  /** `panel` is the docked sidebar. `page` is the full `ce://agent` chat. */
  layout?: AgentWorkspaceLayout;
  /** From `ce://agent?run=…` — select that chat when the page opens. */
  params?: URLSearchParams;
};

/** Shared agent chat: docked panel or full-page `ce://agent`. */
export function AgentWorkspace({ layout = "panel", params }: Props) {
  const page = layout === "page";
  const rootId = page ? "agent-page" : "agent-panel";
  useAppearanceState();
  const settings = useSettings();
  const tabs = useTabs();
  const agent = useAgentRun(page);
  const { run, runs, activeTab } = agent;
  const active = isActiveRun(run);
  const stream = useAgentStream(active && run ? run.id : null);
  const settingsRef = useRef(settings);
  const settingsWrites = useRef(0);
  if (settings && settingsWrites.current === 0) {
    settingsRef.current = settings;
  }
  const [view, setView] = useState<AgentPanelView>("run");
  const [notice, setNotice] = useState<string | null>(null);
  const openAgentWindow = () => {
    void openInWindow(run ? `ce://agent?run=${run.id}` : "ce://agent")
      .catch((reason: unknown) => setNotice(String(reason)));
  };
  const [composerFocus, setComposerFocus] = useState(0);
  const [prefill, setPrefill] = useState<{ text: string; key: number } | null>(null);
  const [inspectorOpen, setInspectorOpen] = useState(() => readInspectorOpen(page));
  const [sidebarOpen, setSidebarOpen] = useState(readSidebarOpen);
  const [sidebarWidth, setSidebarWidth] = useState(readSidebarWidth);
  const [inspectorWidth, setInspectorWidth] = useState(readInspectorWidth);
  const [timelineFilter, setTimelineFilter] = useState<AgentTimelineFilter>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [foldAll, setFoldAll] = useState<{ open: boolean; key: number } | null>(null);
  const [playbookModal, setPlaybookModal] = useState<{ runId: number; stepIndices?: number[] } | null>(null);
  const [demo, setDemo] = useState<AgentDemoState | null>(null);
  const [teachRequest, setTeachRequest] = useState(0);
  const [diffPair, setDiffPair] = useState<{ leftId: number | null; rightId: number | null }>({
    leftId: null,
    rightId: null,
  });
  const [arenaPrompt, setArenaPrompt] = useState("");
  const deepLinkRun = params?.get("run");
  const appliedDeepLink = useRef<string | null>(null);
  /** After picking a chat, scroll the transcript to the latest message once content is ready. */
  const scrollToRun = useRef<number | null>(null);

  const openRun = (id: number) => {
    agent.select(id);
    setView("run");
    scrollToRun.current = id;
  };

  const openDiff = (leftId: number | null, rightId: number | null = null) => {
    setDiffPair({ leftId, rightId });
    setView("diff");
  };

  const startTeach = (goal?: string, scope: "tabs" | "browser" | "desktop" = "tabs", tabIds: number[] = []) => {
    const targetTab = tabIds[0] ?? pickTab?.id ?? activeTab?.id ?? 0;
    if (scope !== "desktop" && targetTab === 0) {
      setNotice("Open a web page to record a demonstration.");
      return;
    }
    const label = goal?.trim() || (pickTab?.title ? `Task on ${pickTab.title}` : "Demonstrate task");
    const pages = scope === "tabs" ? (tabIds.length > 0 ? tabIds : targetTab ? [targetTab] : []) : tabIds;
    void agentDemoStart(targetTab, label, scope, pages)
      .then((started) => {
        setDemo(started);
        setView("training");
        setTeachRequest((value) => value + 1);
        const where = scope === "desktop" ? "on the desktop" : scope === "browser" ? "anywhere in this window" : "in the tabs you picked";
        setNotice(`Teaching "${started.goal}" — perform the actions ${where}.`);
      })
      .catch((reason: unknown) => setNotice(String(reason)));
  };

  useEffect(() => {
    if (!page) {
      return;
    }
    localStorage.setItem(SIDEBAR_WIDTH_KEY, String(sidebarWidth));
  }, [page, sidebarWidth]);

  useEffect(() => {
    if (!page) {
      return;
    }
    localStorage.setItem(SIDEBAR_OPEN_KEY, sidebarOpen ? "1" : "0");
  }, [page, sidebarOpen]);

  useEffect(() => {
    if (!page) {
      return;
    }
    localStorage.setItem(INSPECTOR_OPEN_KEY, inspectorOpen ? "1" : "0");
  }, [page, inspectorOpen]);

  useEffect(() => {
    if (!page) {
      return;
    }
    localStorage.setItem(INSPECTOR_WIDTH_KEY, String(inspectorWidth));
  }, [page, inspectorWidth]);

  useEffect(() => {
    document.title = run ? `Agent · ${run.goal.slice(0, 40)}` : "Agent";
  }, [run]);

  // The workspace owns its own scroll areas. Lock the document so wheel or trackpad
  // gestures over the panel never pan the whole pane sideways or vertically.
  useEffect(() => {
    const html = document.documentElement;
    const body = document.body;
    const previous = {
      htmlOverflow: html.style.overflow,
      htmlOverscroll: html.style.overscrollBehavior,
      bodyOverflow: body.style.overflow,
      bodyOverscroll: body.style.overscrollBehavior,
    };
    html.style.overflow = "hidden";
    html.style.overscrollBehavior = "none";
    body.style.overflow = "hidden";
    body.style.overscrollBehavior = "none";
    return () => {
      html.style.overflow = previous.htmlOverflow;
      html.style.overscrollBehavior = previous.htmlOverscroll;
      body.style.overflow = previous.bodyOverflow;
      body.style.overscrollBehavior = previous.bodyOverscroll;
    };
  }, []);

  useEffect(() => {
    setTimelineFilter("all");
    setSearchQuery("");
    setFoldAll(null);
  }, [run?.id]);

  useEffect(() => {
    let live = true;
    void agentDemoCurrent()
      .then((current) => {
        if (live) {
          setDemo(current);
        }
      })
      .catch(() => undefined);
    const unlisten = onAgentDemoChanged((next) => setDemo(next));
    return () => {
      live = false;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const selectRun = agent.select;
  useEffect(() => {
    if (!page || !activeTab || deepLinkRun == null || appliedDeepLink.current === deepLinkRun) {
      return;
    }
    const id = Number(deepLinkRun);
    if (!Number.isFinite(id)) {
      return;
    }
    if (!runs.some((item) => item.id === id)) {
      return;
    }
    appliedDeepLink.current = deepLinkRun;
    selectRun(id);
    setView("run");
    scrollToRun.current = id;
  }, [page, activeTab, deepLinkRun, runs, selectRun]);

  useEffect(() => {
    if (composerFocus === 0) {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const input = document.getElementById(`${rootId}-composer-input`) ?? document.getElementById("agent-composer-input");
      if (input instanceof HTMLTextAreaElement) {
        input.focus();
      }
    });
    return () => window.cancelAnimationFrame(frame);
  }, [composerFocus, rootId]);

  useEffect(() => {
    const target = scrollToRun.current;
    if (target == null || view !== "run" || run?.id !== target) {
      return;
    }
    const body = document.getElementById(`${rootId}-body`);
    if (!(body instanceof HTMLElement)) {
      return;
    }
    const scroll = () => {
      body.scrollTop = body.scrollHeight;
    };
    scroll();
    const frame = window.requestAnimationFrame(() => {
      scroll();
      if (run.steps.length > 0 || run.stepCount === 0) {
        scrollToRun.current = null;
      }
    });
    return () => window.cancelAnimationFrame(frame);
  }, [run?.id, run?.steps.length, run?.stepCount, view, rootId]);

  const stopRef = useRef(agent.stop);
  stopRef.current = agent.stop;
  const escapeRun = active ? run?.id : undefined;
  useEffect(() => {
    if (escapeRun === undefined) {
      return;
    }
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented) {
        return;
      }
      if (event.target instanceof Element && event.target.closest("[data-agent-edit]")) {
        return;
      }
      if (document.querySelector("[data-agent-popover]")) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) {
        stopRef.current(escapeRun);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [escapeRun]);

  const mode: ComposerMode = !run ? "start" : active ? "reply" : run.source === "agent" ? "followup" : "start";
  const showRunAutonomy = !!run && active && run.source === "agent";
  const autonomy: AgentAutonomy = showRunAutonomy ? run.autonomy : agent.draft.autonomy;
  const provider = settings?.aiProvider ?? "local";
  const providerModel = settings?.aiProviders[provider]?.model ?? "";
  const savedModel = settings?.automation.agentModel ?? "";
  const selectedModel = (run?.model || agent.draft.model || savedModel || providerModel).trim();
  const thinking = settings?.aiProviders[provider]?.thinking ?? "";
  const inputTokens = settings?.aiMaxInputTokens ?? AI_INPUT_TOKENS.fallback;
  const outputTokens = settings?.aiMaxOutputTokens ?? AI_OUTPUT_TOKENS.fallback;
  const modelPrice = useModelPrice(selectedModel);
  const spend = run ? runCost(modelPrice, run.tokensIn, run.tokensOut) : null;
  const visionOk = modelLikelyAcceptsVision(provider, selectedModel);
  const screenshotsOn = settings?.automation.screenshotsToModel !== false;
  const agentFontFamily = fontStack(normalizeAgentFont(settings?.agentFont));
  const saveChatSettings = (patch: Partial<BrowserSettings>) => {
    const current = settingsRef.current;
    if (!current) {
      return;
    }
    const next = { ...current, ...patch };
    settingsRef.current = next;
    settingsWrites.current += 1;
    void saveSettings(next).finally(() => {
      settingsWrites.current -= 1;
    });
  };
  const access = showRunAutonomy ? withDefaults(run.access) : agent.draft.access;
  const currentSite = siteOf(activeTab?.url ?? "");
  const pinnedProfileId = currentSite ? settings?.automation.domainProfiles?.[currentSite] : undefined;
  const pinDomainProfile = (site: string, profileId: string | null) => {
    const current = settingsRef.current;
    if (!current || !site) {
      return;
    }
    const nextProfiles = { ...(current.automation.domainProfiles ?? {}) };
    if (profileId) {
      nextProfiles[site] = profileId;
    } else {
      delete nextProfiles[site];
    }
    saveChatSettings({
      automation: { ...current.automation, domainProfiles: nextProfiles },
    });
    setNotice(profileId ? `Pinned ${profileId} for ${site}.` : `Cleared pinned profile for ${site}.`);
  };
  const accessBlocked: Partial<Record<AccessToggle, string>> = {
    ...(settings?.automation.agentAllowScript ? {} : { scripts: "Off in Settings, under Automation." }),
    ...(settings?.automation.desktopControl ? {} : { desktop: "Off in Settings, under Automation." }),
    ...(settings?.automation.agentMemory === false ? { memory: "Off in Settings, under Automation." } : {}),
    ...(settings?.automation.maxParallelAgents === 0 ? { helpers: "Off in Settings, under Automation." } : {}),
  };
  const history = [...new Set(runs.filter((item) => item.source === "agent" && item.parent === null).map((item) => item.goal))].slice(0, 30);
  const siteTabs = agentSiteTabs(page ? tabs.allTabs : tabs.windowTabs, activeTab?.window ?? "main")
    .filter((tab) => !siteBlocked(settings?.aiBlockedSites, tab.url) && !siteBlocked(settings?.automation.blockedSites, tab.url));
  const mentionTabs = siteTabs.filter((tab) => tab.id !== activeTab?.id && !tab.automated);
  const runTabInfo = run ? tabs.allTabs.find((tab) => tab.id === run.tabId) ?? null : null;
  const selectedId = page && access.tabs ? explicitSiteTab([], access.allowedTabs, siteTabs)?.tabId : undefined;
  const pickTab = page
    ? siteTabs.find((tab) => tab.id === (mode === "start" ? selectedId : run?.tabId))
    : siteTabs.find((tab) => tab.id === activeTab?.id) ?? [...mentionTabs].sort((a, b) => b.lastActive - a.lastActive)[0];
  const workingUrl = mode === "start" ? (activeTab?.url ?? "") : (runTabInfo?.url ?? activeTab?.url ?? "");
  const aiBlocked = siteBlocked(settings?.aiBlockedSites, workingUrl);

  const triggerPrefill = (text: string) => {
    setView("run");
    setPrefill({ text, key: Date.now() });
    setComposerFocus((token) => token + 1);
  };

  const startNewTask = () => {
    setView("run");
    agent.newTask();
    setComposerFocus((token) => token + 1);
  };

  const changeAutonomy = (level: AgentAutonomy) => {
    if (showRunAutonomy && run) {
      agent.setAutonomy(run.id, level);
    } else {
      agent.setDraft({ autonomy: level });
    }
  };

  const agentPermissions = useRef<AgentAccess | null>(null);

  const changeMode = (next: AgentChatMode) => {
    if (next === "ask") {
      if (run && !run.access.viewOnly) {
        agentPermissions.current = withDefaults(run.access);
      }
      if (run) {
        agent.setAccess(run.id, viewOnlyAccess(currentSite));
      }
    } else if (run) {
      agent.setAccess(run.id, agentPermissions.current ?? { ...withDefaults(agent.draft.access), viewOnly: false });
    }
    agent.setDraft({ mode: next });
  };

  const changeAccess = (next: AgentAccess) => {
    const stored = { ...withDefaults(next), viewOnly: false as const };
    if (agent.draft.mode === "ask") {
      agentPermissions.current = stored;
      agent.setDraft({ access: stored });
      return;
    }
    if (showRunAutonomy && run) {
      agent.setAccess(run.id, stored);
    } else {
      agent.setDraft({ access: stored });
    }
  };

  const pageSiteStart = (contextTabs: number[], taskAccess: AgentAccess | undefined) => {
    const intent = withDefaults(taskAccess ?? agent.draft.access);
    if (!page) {
      return { contextTabs, tabId: undefined as number | undefined, conversation: false };
    }
    const choice = explicitSiteTab(contextTabs, intent.tabs ? intent.allowedTabs : [], siteTabs);
    if (choice) {
      return { ...choice, conversation: false };
    }
    // No tab was mentioned or ticked. Stay on this page and talk; do not borrow another tab.
    return { contextTabs: [] as number[], tabId: activeTab?.id, conversation: true };
  };

  const submit = (
    text: string,
    contextTabs: number[],
    attachments: AgentAttachment[] = [],
    pinnedTargets: AgentPickedTarget[] = [],
    overrides?: { autonomy?: AgentAutonomy; access?: AgentAccess },
    mentionedPrograms: DesktopProgramRef[] = [],
  ) => {
    setNotice(null);
    const baseAccess = overrides?.access ?? (run && mode !== "start" ? withDefaults(run.access) : access);
    const grantedAccess = grantMentionedPrograms(baseAccess, mentionedPrograms);
    const startAccess = mentionedPrograms.length > 0 ? grantedAccess : overrides?.access;
    const grantRunning = async () => {
      if (!run || mode === "start") {
        return;
      }
      if (agent.draft.mode === "ask") {
        if (!run.access.viewOnly) {
          await agentSetAccess(run.id, viewOnlyAccess(currentSite));
        }
        return;
      }
      if (run.access.viewOnly) {
        await agentSetAccess(run.id, grantMentionedPrograms(agentPermissions.current ?? agent.draft.access, mentionedPrograms));
        return;
      }
      if (mentionedPrograms.length === 0) {
        return;
      }
      await agentSetAccess(run.id, grantedAccess);
    };
    const parsed = parseAgentInput(text, mode);
    if (parsed.kind === "memory") {
      setView("memory");
      return;
    }
    if (parsed.kind === "remember") {
      void agentMemorySave({
        id: "",
        text: parsed.text,
        site: "",
        pinned: false,
        created: 0,
        used: 0,
        category: "fact",
        sourceUrl: activeTab?.url ?? "",
        sourceRun: 0,
        expires: 0,
      })
        .then(() => setNotice("Saved to memory."))
        .catch((reason: unknown) => setNotice(String(reason)));
      return;
    }
    if (parsed.kind === "teach") {
      startTeach(parsed.goal);
      return;
    }
    if (parsed.kind === "arena") {
      setArenaPrompt(parsed.prompt);
      setView("arena");
      return;
    }
    if (parsed.kind === "verify_deterministic") {
      if (!run) {
        setNotice("Start or select a run first.");
        return;
      }
      void agent.runAssertions(run.id, parsed.spec).then((results) => {
        const first = results[0];
        if (first) {
          setNotice(`${first.passed ? "PASS" : "FAIL"}: ${first.label || first.kind}${first.detail ? ` — ${first.detail}` : ""}`);
        }
      });
      return;
    }
    if (parsed.kind === "debug") {
      const starting = mode === "start" || !run;
      const targeted = starting ? pageSiteStart(contextTabs, startAccess ?? baseAccess) : null;
      const targetTab = targeted
        ? targeted.conversation
          ? null
          : targeted.tabId
        : (run?.tabId ?? pickTab?.id ?? activeTab?.id ?? null);
      const runDebug = async () => {
        let diagAttachment: AgentAttachment[] = [];
        if (targetTab != null) {
          try {
            const diag = await agentCaptureDiagnostics(targetTab);
            diagAttachment = [
              {
                id: `diag-${Date.now()}`,
                kind: "text",
                name: "console-diagnostics.json",
                mediaType: "application/json",
                data: JSON.stringify(diag, null, 2),
              },
            ];
          } catch {
            diagAttachment = [];
          }
        }
        const combined = [...attachments, ...diagAttachment].slice(0, 6);
        const goal = parsed.text || "Debug console errors and failed network requests on this page";
        const debugInstructions = conversationInstructions(
          "Inspect the attached console errors, failed network requests, sniffed endpoints. Also call read_console_network if page state updates. Explain root causes clearly.",
          targeted?.conversation ?? false,
        );
        if (mode !== "start" && run) {
          void grantRunning().then(() => {
            if (active) {
              agent.reply(run.id, `${goal}\n\n${debugInstructions}`, combined);
            } else {
              agent.followUp(run.id, `${goal}\n\n${debugInstructions}`, combined);
            }
          }).catch((reason: unknown) => setNotice(String(reason)));
          return;
        }
        setView("run");
        void agent.start({
          goal,
          instructions: debugInstructions,
          contextTabs: targeted?.contextTabs ?? contextTabs,
          tabId: targeted?.tabId,
          autonomy: overrides?.autonomy,
          access: startAccess,
          attachments: combined,
          pinnedTargets,
        });
      };
      void runDebug();
      return;
    }
    if (parsed.kind === "message") {
      if (!run) {
        return;
      }
      void grantRunning()
        .then(() => {
          if (active) {
            agent.reply(run.id, parsed.text, attachments);
          } else {
            agent.followUp(run.id, parsed.text, attachments);
          }
        })
        .catch((reason: unknown) => setNotice(String(reason)));
      return;
    }
    const targeted = pageSiteStart(contextTabs, startAccess ?? baseAccess);
    setView("run");
    void agent.start({
      goal: parsed.goal,
      instructions: conversationInstructions(parsed.instructions, targeted.conversation),
      contextTabs: targeted.contextTabs,
      tabId: targeted.tabId,
      background: parsed.background,
      autonomy: overrides?.autonomy ?? parsed.autonomy,
      access: startAccess,
      attachments,
      pinnedTargets,
    });
  };

  const launchFromPrompt = (prompt: string, options?: { autonomy?: AgentAutonomy; access?: AgentAccess }) => {
    if (options?.autonomy) {
      agent.setDraft({ autonomy: options.autonomy });
    }
    if (options?.access) {
      agent.setDraft({ access: options.access });
    }
    setNotice(null);
    const parsed = parseAgentInput(prompt, "start");
    if (parsed.kind === "memory") {
      setView("memory");
      return;
    }
    if (parsed.kind === "teach") {
      startTeach(parsed.goal);
      return;
    }
    if (parsed.kind === "arena") {
      setArenaPrompt(parsed.prompt);
      setView("arena");
      return;
    }
    if (parsed.kind === "debug") {
      submit(prompt, [], [], [], options);
      return;
    }
    if (parsed.kind === "task") {
      const targeted = pageSiteStart([], options?.access);
      setView("run");
      void agent.start({
        goal: parsed.goal,
        instructions: conversationInstructions(parsed.instructions, targeted.conversation),
        contextTabs: targeted.contextTabs,
        tabId: targeted.tabId,
        background: parsed.background,
        autonomy: options?.autonomy ?? parsed.autonomy,
        access: options?.access,
      });
      return;
    }
    submit(prompt, [], [], [], options);
  };

  const duplicateRun = (target: AgentRun) => {
    agent.newTask();
    triggerPrefill(target.goal);
  };

  const helpers = run ? agent.childrenOf(run.id) : [];
  const isFullWorkspaceView =
    view === "runs" ||
    view === "memory" ||
    view === "tools" ||
    view === "training" ||
    view === "diff" ||
    view === "swarm" ||
    view === "arena";
  const livePhase = !run
    ? ""
    : run.approval
      ? "Needs approval"
      : run.status === "paused"
        ? "Paused"
        : stream.thinking
          ? "Thinking…"
          : stream.text
            ? "Writing…"
            : STATUS_TEXT[run.status];

  const telemetryStrip = run ? (
    <div
      id={`${rootId}-telemetry`}
      className={cn(
        "flex flex-wrap items-center justify-between gap-2 text-[11px]",
        !page && "rounded-lg bg-zinc-900/70 px-2.5 py-1.5 ring-1 ring-zinc-800",
      )}
    >
      <div id={`${rootId}-telemetry-left`} className="flex min-w-0 flex-wrap items-center gap-2">
        <span
          id={`${rootId}-telemetry-dot`}
          className={cn("size-2 shrink-0 rounded-full", STATUS_TONE[run.status], active && run.status === "running" && "animate-pulse")}
        />
        <span id={`${rootId}-telemetry-phase`} className="font-medium text-zinc-200">
          {livePhase}
        </span>
        <span id={`${rootId}-telemetry-steps`} className="tabular-nums text-zinc-500">
          {run.actions}/{run.maxSteps} actions
        </span>
        {access.passwordAutofill ? (
          <span
            id={`${rootId}-telemetry-autofill`}
            className="inline-flex items-center gap-1 rounded bg-emerald-500/10 px-1.5 py-0.5 text-[10px] text-emerald-300 ring-1 ring-emerald-500/30"
          >
            <KeyRound id={`${rootId}-telemetry-autofill-icon`} className="size-2.5" aria-hidden />
            Autofill
          </span>
        ) : null}
      </div>
      <div id={`${rootId}-telemetry-right`} className="flex min-w-0 flex-wrap items-center gap-1.5">
        {runTabInfo ? (
          <button
            id={`${rootId}-telemetry-tab`}
            type="button"
            title={`Switch to ${runTabInfo.title || runTabInfo.url}`}
            className="inline-flex max-w-[140px] items-center gap-1 rounded bg-zinc-800/90 px-1.5 py-0.5 text-[10px] text-zinc-300 hover:bg-zinc-700"
            onClick={() => agent.showTab(run.tabId)}
          >
            <Eye id={`${rootId}-telemetry-tab-icon`} className="size-2.5 shrink-0 text-sky-400" aria-hidden />
            <span id={`${rootId}-telemetry-tab-title`} className="truncate">{runTabInfo.title || `Tab ${run.tabId}`}</span>
          </button>
        ) : null}
        <button
          id={`${rootId}-telemetry-inspector`}
          type="button"
          className={cn(
            "inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] ring-1 transition-colors",
            (page ? inspectorOpen : view === "inspector")
              ? "bg-sky-500/15 text-sky-300 ring-sky-500/40"
              : "bg-zinc-800/80 text-zinc-400 ring-zinc-700 hover:text-zinc-200",
          )}
          onClick={() => (page ? setInspectorOpen((open) => !open) : setView((current) => (current === "inspector" ? "run" : "inspector")))}
        >
          <PanelRight id={`${rootId}-telemetry-inspector-icon`} className="size-2.5" aria-hidden />
          Inspector
        </button>
      </div>
    </div>
  ) : null;

  const steps = run ? chatSteps(run) : [];
  const canRecover = run && (active || run.status === "failed" || run.status === "stopped" || (page && run.source === "agent"));
  const cockpit = run ? (
    <AgentCockpit
      id={`${rootId}-cockpit`}
      continuesRun={!active}
      onAction={canRecover ? (action) => agent.cockpit(run.id, action) : undefined}
      onPromote={run.source === "agent" && steps.length ? () => setPlaybookModal({ runId: run.id }) : undefined}
      onRerun={run.goal.trim() ? () => duplicateRun(run) : undefined}
    />
  ) : null;

  const matchingEntries = searchTimeline(steps, timelineFilter, searchQuery);
  const chatBody = run ? (
      <div id={`${rootId}-run`} className={page ? "mx-auto flex w-full max-w-[968px] flex-col gap-3" : "flex flex-col gap-3"}>
        <AgentChatPins
          id={`${rootId}-pins`}
          run={run}
          page={page}
          livePhase={page ? livePhase : undefined}
          telemetry={page ? telemetryStrip : null}
          cockpit={cockpit}
          matchCount={matchingEntries?.length}
          search={
            <AgentTimelineSearch
              id={`${rootId}-steps`}
              query={searchQuery}
              onQuery={setSearchQuery}
            />
          }
          filter={timelineFilter}
          onFilter={setTimelineFilter}
          onExpandAll={() => setFoldAll({ open: true, key: Date.now() })}
          onCollapseAll={() => setFoldAll({ open: false, key: Date.now() })}
          onPlanChange={run.source === "agent" ? (plan) => agent.updatePlan(run.id, plan) : undefined}
        />
        {!page && telemetryStrip}
        <AgentGoalCard
          run={run}
          helpers={helpers}
          onSelect={agent.select}
          onCompareFork={(sourceId, currentId) => openDiff(sourceId, currentId)}
          onOpenSwarm={() => setView("swarm")}
        />
        {active ? (
          <AgentLiveView
            run={run}
            onShowTab={() => agent.showTab(run.tabId)}
            screen={!!settings?.automation.desktopControl && access.desktop}
            onVerify={() => agent.cockpit(run.id, "verify")}
            onTakeOver={run.source === "agent" ? () => agent.takeOver(run.id) : undefined}
            onResume={run.source === "agent" ? () => agent.resume(run.id) : undefined}
          />
        ) : null}
        {run.steps.length < run.stepCount && run.steps.length === 0 ? (
          <p id={`${rootId}-steps-loading`} className="text-xs text-zinc-500">
            Loading steps…
          </p>
        ) : null}
        <AgentTimeline
          id={`${rootId}-steps`}
          run={run}
          steps={steps}
          searchQuery={searchQuery}
          matchingEntries={matchingEntries}
          filter={timelineFilter}
          foldAll={foldAll}
          streaming={active ? stream : null}
          onCockpit={(action) => agent.cockpit(run.id, action)}
          onSaveFlow={() => agent.saveFlow(run.id)}
          onNotice={setNotice}
          onRateStep={
            run.source === "agent"
              ? (index, rating, note, saveCorrection) => {
                  const prepended = chatSteps(run).length !== run.steps.length;
                  const stepIndex = prepended ? (index === 0 ? null : index - 1) : index;
                  if (stepIndex === null) {
                    return;
                  }
                  agent.rateStep(run.id, stepIndex, rating, note, saveCorrection);
                }
              : undefined
          }
          onForkStep={
            run.source === "agent"
              ? (index, forkOpts) => {
                  const prepended = chatSteps(run).length !== run.steps.length;
                  const stepIndex = prepended ? Math.max(0, index - 1) : index;
                  void agent.forkRun(run.id, stepIndex, forkOpts).then((forkedId) => {
                    if (forkedId != null) {
                      setView("run");
                      scrollToRun.current = forkedId;
                      setNotice(`Forked run #${run.id} into #${forkedId}.`);
                    }
                  });
                }
              : undefined
          }
          onPromotePlaybook={
            run.source === "agent"
              ? (stepIndices) => {
                  const prepended = chatSteps(run).length !== run.steps.length;
                  const mapped = stepIndices
                    ?.map((idx) => (prepended ? (idx === 0 ? -1 : idx - 1) : idx))
                    .filter((idx) => idx >= 0);
                  setPlaybookModal({ runId: run.id, stepIndices: mapped?.length ? mapped : undefined });
                }
              : undefined
          }
          onEdit={
            run.source === "agent"
              ? (index, text) => {
                  const prepended = chatSteps(run).length !== run.steps.length;
                  const stepIndex = prepended ? (index === 0 ? null : index - 1) : index;
                  agent.editMessage(run.id, stepIndex, text);
                }
              : undefined
          }
        />
        {!active ? <AgentResult run={run} /> : null}
      </div>
    ) : (
      <AgentLaunchpad
        id={`${rootId}-launchpad`}
        page={page}
        aiBlocked={aiBlocked}
        access={access}
        onPrefill={(text, options) => {
          if (options?.autonomy) {
            agent.setDraft({ autonomy: options.autonomy });
          }
          if (options?.access) {
            agent.setDraft({ access: options.access });
          }
          triggerPrefill(text);
        }}
        onLaunch={launchFromPrompt}
      />
    );

  const footer = (
    <footer id={`${rootId}-footer`} className={page ? "mx-auto flex w-full max-w-[968px] shrink-0 flex-col gap-2 px-4 pb-4 pt-2" : "flex shrink-0 flex-col gap-2 border-t border-zinc-800 p-3"}>
      {agent.error ? <AgentError id={`${rootId}-error`} text={agent.error} alert /> : null}
      {notice ? (
        <p id={`${rootId}-notice`} role="status" className="text-xs text-zinc-400">
          {notice}
        </p>
      ) : null}
      {run && active && (run.dialog || run.download || run.openedTab) ? (
        <AgentPageStatus run={run} onDialog={(accept, text) => agent.answerDialog(run.id, accept, text)} onShowTab={(tabId) => agent.showTab(tabId)} />
      ) : null}
      {run?.approval ? (
        <AgentApproval
          approval={run.approval}
          autonomy={run.autonomy}
          onAnswer={(allow) => agent.answer(run.id, run.approval!.id, allow)}
          onReply={(text) => agent.reply(run.id, text)}
          onRaise={run.source === "agent" ? (level) => agent.setAutonomy(run.id, level) : undefined}
          onAllowRisk={run.source === "agent" ? (risk) => agent.allowRisk(run.id, risk) : undefined}
        />
      ) : null}
      {screenshotsOn && selectedModel && !visionOk ? (
        <p id={`${rootId}-vision-warning`} role="status" className="rounded-md bg-amber-950/40 px-2 py-1.5 text-[11px] text-amber-200 ring-1 ring-amber-900/60">
          {selectedModel} may not accept screenshots. Turn off “Screenshots to model” in Settings, or pick a vision model.
        </p>
      ) : null}
      {run && active ? (
        <div id={`${rootId}-controls`} className="flex gap-2">
          {run.status === "paused" ? (
            <Button id={`${rootId}-resume`} size="sm" variant="primary" className="flex-1" onClick={() => agent.resume(run.id)}>
              <Play id={`${rootId}-resume-icon`} className="size-3.5" aria-hidden />
              Resume
            </Button>
          ) : run.source === "agent" ? (
            <Button id={`${rootId}-take-over`} size="sm" variant="outline" className="flex-1" onClick={() => agent.takeOver(run.id)}>
              <Hand id={`${rootId}-take-over-icon`} className="size-3.5" aria-hidden />
              Take over
            </Button>
          ) : null}
          <Button
            id={`${rootId}-stop`}
            size="sm"
            variant="destructiveOutline"
            className="flex-1"
            aria-keyshortcuts="Escape"
            title="Stop (Esc)"
            onClick={() => agent.stop(run.id)}
          >
            <Square id={`${rootId}-stop-icon`} className="size-3.5" aria-hidden />
            Stop
            <kbd id={`${rootId}-stop-key`} className="rounded border border-red-800 bg-red-950/70 px-1 font-sans text-[10px] leading-4 text-red-200">
              Esc
            </kbd>
          </Button>
        </div>
      ) : null}
      {aiBlocked ? (
        <p id={`${rootId}-site-blocked`} role="status" className="rounded-md bg-zinc-900 px-3 py-2 text-sm text-zinc-200">
          Not allowed on this site.
        </p>
      ) : run && active && run.source === "mcp" ? null : (
        <AgentComposer
          key={`${mode}-${run?.id ?? "new"}`}
          mode={mode}
          draftKey={`${mode}-${run?.id ?? "new"}`}
          disabled={mode === "start" && !page && !activeTab}
          allowImages={visionOk}
          tabs={mentionTabs}
          history={mode === "start" ? history : []}
          prefill={prefill}
          access={access}
          canMentionPrograms={!!settings?.automation.desktopControl && access.desktop}
          activeTabId={pickTab?.id ?? null}
          pickMentionedTab={page && mode === "start"}
          onPickTarget={agentPickTarget}
          onFlashTarget={(tabId, target) => {
            if (target.target) void flowTestTarget(tabId, target.target);
          }}
          onOpenPrompt={triggerPrefill}
          onOpenArena={(draftText) => {
            setArenaPrompt(draftText);
            setView("arena");
          }}
          onNewTask={startNewTask}
          onSubmit={(text, contextTabs, attachments, pinnedTargets, programs) =>
            submit(text, contextTabs, attachments, pinnedTargets, undefined, programs)
          }
        />
      )}
      {aiBlocked || (run && active && run.source === "mcp") ? null : (
        <div id={`${rootId}-composer-controls`} className="grid grid-cols-[auto_1fr_auto] items-center gap-2">
          <AgentPermissionsMenu
            id="agent-panel-chat-settings"
            siteTabs={siteTabs}
            access={agent.draft.mode === "ask" ? agent.draft.access : access}
            onAccess={changeAccess}
            autonomy={autonomy}
            onAutonomy={changeAutonomy}
            pinnedProfileId={pinnedProfileId}
            onPinDomainProfile={pinDomainProfile}
            scope={showRunAutonomy ? "run" : "next"}
            currentSite={currentSite}
            blockedBySettings={accessBlocked}
            menuPlacement="up"
          />
          <div id="agent-composer-status" className="flex flex-wrap items-center justify-center gap-1.5 text-[10px] text-zinc-400">
            <span
              id="agent-composer-status-autonomy"
              className={cn(
                "inline-flex items-center gap-1 rounded px-1.5 py-0.5 ring-1",
                autonomy === "full"
                  ? "bg-fuchsia-950/50 text-fuchsia-200 ring-fuchsia-900/60"
                  : autonomy === "auto"
                    ? "bg-sky-950/50 text-sky-300 ring-sky-900/60"
                    : "bg-zinc-900 text-zinc-300 ring-zinc-800",
              )}
            >
              {autonomy === "full" ? (
                <Rocket id="agent-composer-status-autonomy-icon" className="size-2.5 shrink-0" aria-hidden />
              ) : autonomy === "auto" ? (
                <Zap id="agent-composer-status-autonomy-icon" className="size-2.5 shrink-0" aria-hidden />
              ) : (
                <Hand id="agent-composer-status-autonomy-icon" className="size-2.5 shrink-0" aria-hidden />
              )}
              {autonomyLabel(autonomy)}
            </span>
            {access.passwordAutofill ? (
              <span
                id="agent-composer-status-autofill"
                className="inline-flex items-center gap-1 rounded bg-amber-950/40 px-1.5 py-0.5 text-amber-200 ring-1 ring-amber-800/60"
                title="Password manager autofill enabled"
              >
                <KeyRound id="agent-composer-status-autofill-icon" className="size-2.5 shrink-0" aria-hidden />
                Password autofill
              </span>
            ) : null}
          </div>
          <AgentModePicker id={`${rootId}-mode`} className="justify-self-end" value={agent.draft.mode} onChange={changeMode} />
        </div>
      )}
      <div id={`${rootId}-chat-meta`} className="relative grid grid-cols-3 items-center gap-1">
        <div id={`${rootId}-chat-meta-limits-slot`} className="justify-self-start">
          <AgentLimitsMenu
            id={`${rootId}-chat-meta-limits`}
            inputTokens={inputTokens}
            outputTokens={outputTokens}
            onInputTokens={(aiMaxInputTokens) => saveChatSettings({ aiMaxInputTokens })}
            onOutputTokens={(aiMaxOutputTokens) => saveChatSettings({ aiMaxOutputTokens })}
            maxSteps={agent.draft.maxSteps ?? settings?.automation.maxSteps}
            tokenBudget={agent.draft.budget ?? 0}
            maxCostUsd={agent.draft.maxCostUsd ?? 0}
            hardStop={agent.draft.hardStop ?? false}
            onMaxSteps={(maxSteps) => agent.setDraft({ maxSteps })}
            onTokenBudget={(budget) => agent.setDraft({ budget })}
            onMaxCostUsd={(maxCostUsd) => agent.setDraft({ maxCostUsd })}
            onHardStop={(hardStop) => agent.setDraft({ hardStop })}
          />
        </div>
        <AgentModelPicker
          id={`${rootId}-chat-meta-model`}
          className="min-w-0 w-full justify-self-center text-center"
          value={run?.model || agent.draft.model || savedModel}
          fallback={providerModel}
          provider={provider}
          disabledModels={settings?.disabledGatewayModels}
          thinking={thinking}
          onChange={(model) => {
            const current = settingsRef.current;
            if (!current) {
              return;
            }
            const provider = current.aiProvider;
            const slot = current.aiProviders[provider];
            saveChatSettings({
              automation: { ...current.automation, agentModel: model },
              aiProviders: model ? { ...current.aiProviders, [provider]: { ...slot, model } } : current.aiProviders,
            });
            agent.setDraft({ model });
          }}
          onThinking={(thinking) => {
            const current = settingsRef.current;
            if (!current) {
              return;
            }
            const provider = current.aiProvider;
            const slot = current.aiProviders[provider];
            saveChatSettings({
              aiProviders: { ...current.aiProviders, [provider]: { ...slot, thinking } },
            });
          }}
        />
        <div id={`${rootId}-chat-meta-used`} className="flex flex-col items-end justify-self-end text-[10px] leading-tight text-zinc-500">
          {run && run.tokensIn + run.tokensOut > 0 ? (
            <>
              <span id={`${rootId}-chat-meta-used-in`}>
                {formatTokens(run.tokensIn)} in / {formatTokens(run.tokensOut)} out
              </span>
              {spend !== null ? (
                <span id={`${rootId}-chat-meta-used-cost`} className="text-emerald-400/80" title="Estimated spend at list price">
                  {formatCost(spend)}
                  {run.budget > 0 ? ` · ${Math.min(100, Math.round(((run.tokensIn + run.tokensOut) / run.budget) * 100))}% budget` : ""}
                </span>
              ) : null}
            </>
          ) : (
            <span id={`${rootId}-chat-meta-used-in`}>— in / — out</span>
          )}
        </div>
      </div>
    </footer>
  );

  const playbookDialog = playbookModal ? (
    <AgentPlaybookModal
      id={`${rootId}-playbook-modal`}
      open
      runId={playbookModal.runId}
      stepIndices={playbookModal.stepIndices}
      tabId={runTabInfo?.id ?? activeTab?.id ?? null}
      onClose={() => setPlaybookModal(null)}
      onNotice={setNotice}
    />
  ) : null;

  const stopTeach = async (options: { saveSkill: boolean; saveGoldTrajectory: boolean; saveFlow: boolean }) => {
    const distilled = await agentDemoStop(options);
    setDemo(null);
    if (distilled) {
      setNotice(`Saved demonstration (${distilled.stepCount} steps): ${distilled.summary.slice(0, 120)}`);
    } else {
      setNotice("Demonstration ended with no saved artifacts.");
    }
  };

  const cancelTeach = async () => {
    await agentDemoStop({ saveSkill: false, saveGoldTrajectory: false, saveFlow: false });
    setDemo(null);
    setNotice("Demonstration cancelled.");
  };

  const demoBanner = demo && view !== "training" ? (
    <div className={page ? "mx-auto w-full max-w-[968px] px-4 pt-2" : "px-3 pt-2"}>
      <AgentTeachBanner
        id={`${rootId}-teach-banner`}
        demo={demo}
        onStop={stopTeach}
        onCancel={cancelTeach}
      />
    </div>
  ) : null;

  if (page) {
    return (
      <div
        id={rootId}
        className="flex h-screen overflow-hidden overscroll-none bg-zinc-950 text-zinc-100"
        style={{ fontFamily: agentFontFamily }}
        onContextMenu={(event) => event.preventDefault()}
      >
        {sidebarOpen ? (
        <aside id={`${rootId}-sidebar`} style={{ width: sidebarWidth }} className="flex max-w-[50%] shrink-0 flex-col border-r border-zinc-800 bg-zinc-950">
          <AgentRunList
            runs={runs}
            tabs={tabs.allTabs}
            selectedId={run?.id ?? null}
            onSelect={openRun}
            onDelete={agent.deleteRun}
            onClear={agent.clear}
            onClose={() => setView("run")}
            onShowTab={agent.showTab}
            onPause={agent.takeOver}
            onResume={agent.resume}
            onStop={agent.stop}
            onDuplicate={duplicateRun}
            onCompare={(id) => openDiff(id, run && run.id !== id ? run.id : null)}
            toolbarEnd={
              <IconButton id={`${rootId}-sidebar-collapse`} label="Hide tasks" className="size-7" onClick={() => setSidebarOpen(false)}>
                <PanelLeftClose id={`${rootId}-sidebar-collapse-icon`} aria-hidden />
              </IconButton>
            }
          />
        </aside>
        ) : (
          <button
            id={`${rootId}-sidebar-expand`}
            type="button"
            aria-label="Show tasks"
            title="Show tasks"
            className={cn(
              "flex w-8 shrink-0 cursor-pointer flex-col items-center border-r border-zinc-800 bg-zinc-950 pt-1.5 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100",
              focusRing,
            )}
            onClick={() => setSidebarOpen(true)}
          >
            <PanelLeftOpen id={`${rootId}-sidebar-expand-icon`} className="size-3.5" aria-hidden />
            <span id={`${rootId}-sidebar-expand-label`} className="mt-3 text-[11px] font-medium tracking-wide [writing-mode:vertical-rl] rotate-180">
              Tasks
            </span>
          </button>
        )}
        {sidebarOpen ? (
        <div
          id={`${rootId}-sidebar-resize`}
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize the task list"
          aria-valuemin={SIDEBAR_MIN}
          aria-valuemax={SIDEBAR_MAX}
          aria-valuenow={Math.round(sidebarWidth)}
          tabIndex={0}
          title="Drag to resize. Left and right arrows change the width."
          className={cn("w-1.5 shrink-0 cursor-col-resize touch-none hover:bg-sky-500/40 focus-visible:bg-sky-500/40 focus-visible:outline-none", focusRing)}
          onPointerDown={(event) => {
            if (event.button !== 0) {
              return;
            }
            event.preventDefault();
            const origin = sidebarWidth;
            const start = event.clientX;
            const node = event.currentTarget;
            node.setPointerCapture(event.pointerId);
            const move = (ev: globalThis.PointerEvent) => {
              setSidebarWidth(clampSidebarWidth(origin + ev.clientX - start));
            };
            const end = () => {
              node.removeEventListener("pointermove", move);
              node.removeEventListener("pointerup", end);
              node.removeEventListener("pointercancel", end);
            };
            node.addEventListener("pointermove", move);
            node.addEventListener("pointerup", end);
            node.addEventListener("pointercancel", end);
          }}
          onKeyDown={(event) => {
            const step = event.shiftKey ? 32 : 16;
            if (event.key === "ArrowRight") {
              event.preventDefault();
              setSidebarWidth((width) => clampSidebarWidth(width + step));
            } else if (event.key === "ArrowLeft") {
              event.preventDefault();
              setSidebarWidth((width) => clampSidebarWidth(width - step));
            }
          }}
        />
        ) : null}
        <div id={`${rootId}-main`} className="flex min-w-0 flex-1 flex-col">
          <div id={`${rootId}-workspace`} className="flex min-h-0 flex-1">
            <div id={`${rootId}-chat-col`} className="flex min-w-0 flex-1 flex-col">
              <AgentPageTools
                view={view}
                runCount={runs.length}
                helperCount={helpers.length}
                tasksOpen={sidebarOpen}
                onToggleTasks={() => setSidebarOpen((open) => !open)}
                onView={setView}
                onOpenSettings={() => openAiSettings(tabs.windowTabs)}
                onOpenWindow={openAgentWindow}
              />
              {demoBanner}
              <main id={`${rootId}-body`} className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain px-4 pb-4 pt-0">
                {view === "memory" ? (
                  <div id={`${rootId}-memory-wrap`} className="mx-auto h-full max-w-[968px]">
                    <AgentMemoryView
                      enabled={settings?.automation.agentMemory ?? true}
                      activeUrl={workingUrl}
                      draftGoal={run?.goal ?? ""}
                      onClose={() => setView("run")}
                    />
                  </div>
                ) : view === "tools" ? (
                  <AgentToolsView tabs={siteTabs} activeTabId={pickTab?.id ?? activeTab?.id} />
                ) : view === "training" ? (
                  <div id={`${rootId}-training-wrap`} className="mx-auto h-full max-w-[968px]">
                    <AgentTrainingStudio
                      id={`${rootId}-training`}
                      currentRunId={run?.id ?? null}
                      onSelectRun={openRun}
                      onNotice={setNotice}
                      onClose={() => setView("run")}
                      tabs={tabs.windowTabs}
                      activeTabId={pickTab?.id ?? activeTab?.id ?? null}
                      demo={demo}
                      teachRequest={teachRequest}
                      onStartTeach={startTeach}
                      onStopTeach={stopTeach}
                      onCancelTeach={cancelTeach}
                    />
                  </div>
                ) : view === "diff" ? (
                  <div id={`${rootId}-diff-wrap`} className="mx-auto h-full max-w-[1180px]">
                    <AgentRunDiffView
                      id={`${rootId}-diff`}
                      runs={runs}
                      initialLeftId={diffPair.leftId ?? run?.forkedFrom?.runId ?? runs[1]?.id ?? null}
                      initialRightId={diffPair.rightId ?? run?.id ?? runs[0]?.id ?? null}
                      onSelectRun={openRun}
                      onClose={() => setView("run")}
                    />
                  </div>
                ) : view === "swarm" ? (
                  <div id={`${rootId}-swarm-wrap`} className="mx-auto h-full max-w-[1180px]">
                    {run ? (
                      <AgentSwarmBoard
                        id={`${rootId}-swarm`}
                        parentRun={run}
                        helpers={helpers}
                        onSelectRun={openRun}
                        onShowTab={agent.showTab}
                        onPause={agent.takeOver}
                        onResume={agent.resume}
                        onStop={agent.stop}
                        onApprove={(runId, approvalId, allow) => agent.answer(runId, approvalId, allow)}
                        onNotice={setNotice}
                        onClose={() => setView("run")}
                      />
                    ) : (
                      <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
                        <p className="text-sm text-zinc-400">Select or start a run to view its Swarm Command board.</p>
                        <Button id={`${rootId}-swarm-back`} size="sm" variant="outline" onClick={() => setView("run")}>
                          Back to Run
                        </Button>
                      </div>
                    )}
                  </div>
                ) : view === "runs" ? (
                  <div id={`${rootId}-history-wrap`} className="flex h-full min-h-0 flex-col">
                  <AgentRunList
                    listId={`${rootId}-history`}
                    runs={runs}
                    tabs={tabs.allTabs}
                    selectedId={run?.id ?? null}
                    onSelect={openRun}
                    onDelete={agent.deleteRun}
                    onClear={agent.clear}
                    onClose={() => setView("run")}
                    onShowTab={agent.showTab}
                    onPause={agent.takeOver}
                    onResume={agent.resume}
                    onStop={agent.stop}
                    onDuplicate={duplicateRun}
                    onCompare={(id) => openDiff(id, run && run.id !== id ? run.id : null)}
                  />
                  </div>
                ) : view === "arena" ? (
                  <div id={`${rootId}-arena-wrap`} className="mx-auto h-full max-w-[1180px]">
                    <AgentArenaView
                      id={`${rootId}-arena`}
                      runs={runs}
                      tabs={tabs.windowTabs}
                      activeTabId={pickTab?.id ?? activeTab?.id ?? null}
                      initialPrompt={arenaPrompt}
                      onSelectRun={openRun}
                      onNotice={setNotice}
                      onClose={() => setView("run")}
                    />
                  </div>
                ) : (
                  chatBody
                )}
              </main>
              {isFullWorkspaceView ? null : footer}
            </div>
            {isFullWorkspaceView ? null : inspectorOpen ? (
              <div
                id={`${rootId}-inspector-resize`}
                role="separator"
                aria-orientation="vertical"
                aria-label="Resize the workbench"
                aria-valuemin={INSPECTOR_MIN}
                aria-valuemax={INSPECTOR_MAX}
                aria-valuenow={Math.round(inspectorWidth)}
                tabIndex={0}
                title="Drag to resize. Left and right arrows change the width."
                className={cn("w-1.5 shrink-0 cursor-col-resize touch-none hover:bg-sky-500/40 focus-visible:bg-sky-500/40 focus-visible:outline-none", focusRing)}
                onPointerDown={(event) => {
                  if (event.button !== 0) {
                    return;
                  }
                  event.preventDefault();
                  const origin = inspectorWidth;
                  const start = event.clientX;
                  const node = event.currentTarget;
                  node.setPointerCapture(event.pointerId);
                  const move = (ev: globalThis.PointerEvent) => {
                    setInspectorWidth(clampInspectorWidth(origin - (ev.clientX - start)));
                  };
                  const end = () => {
                    node.removeEventListener("pointermove", move);
                    node.removeEventListener("pointerup", end);
                    node.removeEventListener("pointercancel", end);
                  };
                  node.addEventListener("pointermove", move);
                  node.addEventListener("pointerup", end);
                  node.addEventListener("pointercancel", end);
                }}
                onKeyDown={(event) => {
                  const step = event.shiftKey ? 32 : 16;
                  if (event.key === "ArrowLeft") {
                    event.preventDefault();
                    setInspectorWidth((width) => clampInspectorWidth(width + step));
                  } else if (event.key === "ArrowRight") {
                    event.preventDefault();
                    setInspectorWidth((width) => clampInspectorWidth(width - step));
                  }
                }}
              />
            ) : null}
            {isFullWorkspaceView ? null : inspectorOpen ? (
              <aside id={`${rootId}-inspector-pane`} style={{ width: inspectorWidth }} className="flex shrink-0 flex-col border-l border-zinc-800 bg-zinc-950">
                <AgentInspector
                  id={`${rootId}-inspector`}
                  run={run}
                  activeTabId={activeTab?.id ?? null}
                  onShowTab={agent.showTab}
                  onPlanChange={run && run.source === "agent" ? (plan) => agent.updatePlan(run.id, plan) : undefined}
                  onRunPrompt={(prompt) => launchFromPrompt(prompt)}
                  onNotice={setNotice}
                  onVerify={run ? () => agent.cockpit(run.id, "verify") : undefined}
                  onTakeOver={run && run.source === "agent" ? () => agent.takeOver(run.id) : undefined}
                  onResume={run && run.source === "agent" ? () => agent.resume(run.id) : undefined}
                  onSaveFlow={run ? () => agent.saveFlow(run.id) : undefined}
                  onSetAssertions={run ? (assertions) => agent.setAssertions(run.id, assertions) : undefined}
                  onRunAssertions={run ? (one) => void agent.runAssertions(run.id, one) : undefined}
                  onPromotePlaybook={run ? () => setPlaybookModal({ runId: run.id }) : undefined}
                  onClose={() => setInspectorOpen(false)}
                />
              </aside>
            ) : (
              <button
                id={`${rootId}-inspector-expand`}
                type="button"
                aria-label="Show workbench"
                title="Show workbench"
                className={cn(
                  "flex w-8 shrink-0 cursor-pointer flex-col items-center border-l border-zinc-800 bg-zinc-950 pt-2 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100",
                  focusRing,
                )}
                onClick={() => setInspectorOpen(true)}
              >
                <span id={`${rootId}-inspector-expand-label`} className="text-[11px] font-medium tracking-wide [writing-mode:vertical-rl]">
                  Workbench
                </span>
                <PanelRightOpen id={`${rootId}-inspector-expand-icon`} className="mt-2 size-3.5" aria-hidden />
              </button>
            )}
          </div>
        </div>
        {playbookDialog}
      </div>
    );
  }

  return (
    <div
      id={rootId}
      className={cn(
        "relative flex h-screen flex-col overflow-hidden overscroll-none border-zinc-800 bg-zinc-950 text-zinc-100",
        settings?.agentPanelEdge === "left" ? "border-r" : "border-l",
      )}
      style={{ fontFamily: agentFontFamily }}
      onContextMenu={(event) => event.preventDefault()}
    >
      <AgentHeader
        onOpenWindow={openAgentWindow}
        tabs={tabs.windowTabs}
        view={view}
        runCount={runs.length}
        helperCount={helpers.length}
        runId={run?.id ?? null}
        onView={setView}
        inspectorOpen={view === "inspector"}
        onToggleInspector={() => setView((current) => (current === "inspector" ? "run" : "inspector"))}
      />

      {demoBanner}

      {view === "runs" ? (
        <AgentRunList
          runs={runs}
          tabs={tabs.windowTabs}
          selectedId={run?.id ?? null}
          onSelect={openRun}
          onDelete={agent.deleteRun}
          onClear={agent.clear}
          onClose={() => setView("run")}
          onShowTab={agent.showTab}
          onPause={agent.takeOver}
          onResume={agent.resume}
          onStop={agent.stop}
          onDuplicate={duplicateRun}
          onCompare={(id) => openDiff(id, run && run.id !== id ? run.id : null)}
        />
      ) : view === "memory" ? (
        <AgentMemoryView
          enabled={settings?.automation.agentMemory ?? true}
          activeUrl={workingUrl}
          draftGoal={run?.goal ?? ""}
          onClose={() => setView("run")}
        />
      ) : view === "tools" ? (
        <AgentToolsView tabs={siteTabs} activeTabId={pickTab?.id ?? activeTab?.id} />
      ) : view === "training" ? (
        <AgentTrainingStudio
          id={`${rootId}-training`}
          currentRunId={run?.id ?? null}
          onSelectRun={openRun}
          onNotice={setNotice}
          onClose={() => setView("run")}
          tabs={tabs.windowTabs}
          activeTabId={pickTab?.id ?? activeTab?.id ?? null}
          demo={demo}
          teachRequest={teachRequest}
          onStartTeach={startTeach}
          onStopTeach={stopTeach}
          onCancelTeach={cancelTeach}
        />
      ) : view === "diff" ? (
        <AgentRunDiffView
          id={`${rootId}-diff`}
          runs={runs}
          initialLeftId={diffPair.leftId ?? run?.forkedFrom?.runId ?? runs[1]?.id ?? null}
          initialRightId={diffPair.rightId ?? run?.id ?? runs[0]?.id ?? null}
          onSelectRun={openRun}
          onClose={() => setView("run")}
        />
      ) : view === "swarm" ? (
        run ? (
          <AgentSwarmBoard
            id={`${rootId}-swarm`}
            parentRun={run}
            helpers={helpers}
            onSelectRun={openRun}
            onShowTab={agent.showTab}
            onPause={agent.takeOver}
            onResume={agent.resume}
            onStop={agent.stop}
            onApprove={(runId, approvalId, allow) => agent.answer(runId, approvalId, allow)}
            onNotice={setNotice}
            onClose={() => setView("run")}
          />
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 px-4 text-center">
            <p className="text-sm text-zinc-400">Select or start a run to view its Swarm Command board.</p>
            <Button id={`${rootId}-swarm-back`} size="sm" variant="outline" onClick={() => setView("run")}>
              Back to Run
            </Button>
          </div>
        )
      ) : view === "arena" ? (
        <AgentArenaView
          id={`${rootId}-arena`}
          runs={runs}
          tabs={tabs.windowTabs}
          activeTabId={pickTab?.id ?? activeTab?.id ?? null}
          initialPrompt={arenaPrompt}
          onSelectRun={openRun}
          onNotice={setNotice}
          onClose={() => setView("run")}
        />
      ) : view === "inspector" ? (
        <AgentInspector
          id={`${rootId}-inspector`}
          run={run}
          activeTabId={activeTab?.id ?? null}
          onShowTab={agent.showTab}
          onPlanChange={run && run.source === "agent" ? (plan) => agent.updatePlan(run.id, plan) : undefined}
          onRunPrompt={(prompt) => launchFromPrompt(prompt)}
          onNotice={setNotice}
          onVerify={run ? () => agent.cockpit(run.id, "verify") : undefined}
          onTakeOver={run && run.source === "agent" ? () => agent.takeOver(run.id) : undefined}
          onResume={run && run.source === "agent" ? () => agent.resume(run.id) : undefined}
          onSaveFlow={run ? () => agent.saveFlow(run.id) : undefined}
          onSetAssertions={run ? (assertions) => agent.setAssertions(run.id, assertions) : undefined}
          onRunAssertions={run ? (one) => void agent.runAssertions(run.id, one) : undefined}
          onPromotePlaybook={run ? () => setPlaybookModal({ runId: run.id }) : undefined}
          onClose={() => setView("run")}
        />
      ) : (
        <main id={`${rootId}-body`} className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain px-3 pb-3 pt-0">
          {chatBody}
        </main>
      )}

      {view === "run" ? footer : null}
      {playbookDialog}
    </div>
  );
}
