import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Braces,
  CalendarClock,
  CheckCircle2,
  Copy,
  Database,
  PanelsTopLeft,
  ExternalLink,
  FileDown,
  FileText,
  FileUp,
  FlaskConical,
  Image as ImageIcon,
  ListChecks,
  PanelRightClose,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  SkipForward,
  Sparkles,
  Square,
  StepForward,
  Table2,
  Trash2,
  Workflow,
  X,
  XCircle,
} from "lucide-react";
import type {
  AgentArtifact,
  AgentPlanItem,
  AgentRun,
  AssertionKind,
  AssertionResult,
  AssertionSpec,
  AuditEntry,
  AutomationsSnapshot,
  DatasetInfo,
  Flow,
  FlowRun,
} from "@type/browser";
import { Button } from "@/components/Button";
import { FavIcon } from "@/components/FavIcon";
import { IconButton } from "@/components/IconButton";
import { accessSummary, withDefaults } from "@/lib/agent-access";
import {
  agentAuditLog,
  agentRunAssertions,
  agentSetAssertions,
  automationsSnapshot,
  copyDataset,
  copyText,
  createTab,
  flowStepControl,
  onAutomationAudit,
  onAutomationsChanged,
  openAutomations,
  runFlow,
  toggleScriptingPanel,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { isActiveRun } from "@/lib/use-agent-run";
import { useSettings } from "@/lib/use-browser";
import { formatCost, runCost, useModelPrice } from "@/lib/use-model-prices";
import { AgentAuditImage } from "./AgentAuditImage";
import { AgentPlan } from "./AgentPlan";
import { AgentPlaybookExportModal, AgentPlaybookImportModal } from "./AgentPlaybookIO";
import { AgentPlaybookModal } from "./AgentPlaybookModal";
import { AgentScheduleDialog } from "./AgentScheduleDialog";
import { AgentTabs } from "./AgentTabs";
import { formatClock, formatElapsed, formatTokens, inputClassName, STATUS_TEXT, STATUS_TONE } from "./agent-styles";

type InspectorTab = "plan" | "tabs" | "sources" | "flows" | "telemetry";

type Props = {
  id: string;
  run: AgentRun | null;
  activeTabId: number | null;
  onShowTab: (tabId: number) => void;
  onPlanChange?: (plan: AgentPlanItem[]) => void;
  onRunPrompt?: (prompt: string) => void;
  onNotice?: (text: string) => void;
  onVerify?: () => void;
  onTakeOver?: () => void;
  onResume?: () => void;
  onSaveFlow?: () => void;
  onClose?: () => void;
  onSetAssertions?: (assertions: AssertionSpec[]) => void;
  onRunAssertions?: (one?: AssertionSpec) => void;
  onPromotePlaybook?: () => void;
};

type SourceEntry = {
  url: string;
  path: string;
  isStart: boolean;
};

type SourceGroup = {
  host: string;
  items: SourceEntry[];
};

type PresetKind = "urlMatch" | "textPresent" | "textAbsent" | "selectorCount" | "datasetSchema";

type PresetDraft = {
  kind: PresetKind;
  label: string;
  pattern: string;
  text: string;
  selector: string;
  min: string;
  max: string;
  minRows: string;
  soft: boolean;
};

const ASSERTION_PRESETS: { kind: PresetKind; label: string }[] = [
  { kind: "urlMatch", label: "URL matches" },
  { kind: "textPresent", label: "Text present" },
  { kind: "textAbsent", label: "Text absent" },
  { kind: "selectorCount", label: "Selector count" },
  { kind: "datasetSchema", label: "Dataset min rows" },
];

function errorOf(reason: unknown) {
  return typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Something went wrong.";
}

function hostOf(url: string) {
  try {
    return new URL(url).hostname.replace(/^www\./, "") || url;
  } catch {
    return "Other";
  }
}

function pathOf(url: string) {
  try {
    const parsed = new URL(url);
    const path = `${parsed.pathname}${parsed.search}${parsed.hash}`;
    return path === "/" ? "/" : path;
  } catch {
    return url;
  }
}

function isOpenableUrl(url: string) {
  return /^(https?:|ce:)/i.test(url);
}

function groupSources(run: AgentRun | null): { groups: SourceGroup[]; urls: string[] } {
  if (!run) {
    return { groups: [], urls: [] };
  }
  const seen = new Set<string>();
  const entries: { url: string; host: string; path: string; isStart: boolean }[] = [];
  const startKey = run.startUrl.trim().toLowerCase();

  const add = (raw: string) => {
    const url = raw.trim();
    if (!url) {
      return;
    }
    const key = url.toLowerCase();
    if (seen.has(key)) {
      return;
    }
    seen.add(key);
    entries.push({
      url,
      host: hostOf(url),
      path: pathOf(url),
      isStart: key === startKey,
    });
  };

  add(run.startUrl);
  for (const url of run.sources ?? []) {
    add(url);
  }

  const byHost = new Map<string, SourceEntry[]>();
  for (const entry of entries) {
    const list = byHost.get(entry.host) ?? [];
    list.push({ url: entry.url, path: entry.path, isStart: entry.isStart });
    byHost.set(entry.host, list);
  }

  return {
    groups: [...byHost.entries()].map(([host, items]) => ({ host, items })),
    urls: entries.map((entry) => entry.url),
  };
}

function useNow(ticking: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) {
      return;
    }
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [ticking]);
  return now;
}

function assertionTargetSummary(spec: AssertionSpec): string {
  switch (spec.kind) {
    case "urlMatch":
      return spec.pattern || "*";
    case "textPresent":
      return `contains "${spec.text ?? ""}"`;
    case "textAbsent":
      return `missing "${spec.text ?? ""}"`;
    case "selectorCount": {
      const bounds = [spec.min != null ? `min ${spec.min}` : "", spec.max != null ? `max ${spec.max}` : ""].filter(Boolean).join(", ");
      return `${spec.selector || "*"}${bounds ? ` (${bounds})` : ""}`;
    }
    case "datasetSchema":
      return `>= ${spec.minRows ?? 1} rows`;
    case "elementState":
      return `${spec.attr || "state"} = ${spec.expected ?? ""}`;
    case "outputJsonSchema":
      return spec.requiredKeys?.length ? `keys: ${spec.requiredKeys.join(", ")}` : "valid JSON";
    case "aiCheck":
      return spec.condition || "AI verification";
  }
}

function kindLabel(kind: AssertionKind | string): string {
  switch (kind) {
    case "urlMatch":
      return "URL";
    case "textPresent":
      return "Text +";
    case "textAbsent":
      return "Text -";
    case "selectorCount":
      return "Selector";
    case "datasetSchema":
      return "Dataset";
    case "elementState":
      return "Element";
    case "outputJsonSchema":
      return "JSON";
    case "aiCheck":
      return "AI";
    default:
      return kind;
  }
}

function csvCell(value: unknown): string {
  const raw = value == null ? "" : typeof value === "string" ? value : JSON.stringify(value);
  if (/[",\r\n]/.test(raw)) {
    return `"${raw.replace(/"/g, '""')}"`;
  }
  return raw;
}

function artifactToCsv(artifact: AgentArtifact): string | null {
  const rows = artifact.rowsPreview ?? (Array.isArray(artifact.data) ? (artifact.data as Record<string, unknown>[]) : null);
  if (!rows || rows.length === 0) {
    return null;
  }
  const cols = artifact.columns?.length ? artifact.columns : [...new Set(rows.flatMap((row) => Object.keys(row ?? {})))];
  if (cols.length === 0) {
    return null;
  }
  const header = cols.map(csvCell).join(",");
  const body = rows.map((row) => cols.map((col) => csvCell(row?.[col])).join(","));
  return [header, ...body].join("\n");
}

function auditPillTone(action: string, detail: string): string {
  const text = `${action} ${detail}`.toLowerCase();
  if (/(block|deny|denied|error|fail|destructive|payment|delete|upload)/.test(text)) {
    return "bg-red-950/70 text-red-300 ring-red-800/60";
  }
  if (/(warn|risk|send|script|desktop|autofill|heal|pause|break|retry)/.test(text)) {
    return "bg-amber-950/70 text-amber-300 ring-amber-800/60";
  }
  if (/(pass|done|ok|extract|read|complete|save)/.test(text)) {
    return "bg-emerald-950/70 text-emerald-300 ring-emerald-800/60";
  }
  if (/(navigate|open|click|type|assert|verify|start|run)/.test(text)) {
    return "bg-sky-950/70 text-sky-300 ring-sky-800/60";
  }
  return "bg-zinc-800 text-zinc-300 ring-zinc-700";
}

function riskBadgeTone(risk: string): string {
  const normalized = risk.toLowerCase();
  if (/(destructive|payment|upload|high|critical)/.test(normalized)) {
    return "bg-red-950/80 text-red-200 ring-red-700/70";
  }
  if (/(send|script|desktop|open|medium|warn)/.test(normalized)) {
    return "bg-amber-950/80 text-amber-200 ring-amber-700/70";
  }
  return "bg-sky-950/80 text-sky-200 ring-sky-700/70";
}

/** Mission Inspector workbench for the selected agent run. */
export function AgentInspector({
  id,
  run,
  activeTabId,
  onShowTab,
  onPlanChange,
  onRunPrompt,
  onNotice,
  onVerify,
  onSaveFlow,
  onClose,
  onSetAssertions,
  onRunAssertions,
  onPromotePlaybook,
}: Props) {
  const [tab, setTab] = useState<InspectorTab>("plan");
  const [newStep, setNewStep] = useState("");
  const [flowQuery, setFlowQuery] = useState("");
  const [snapshot, setSnapshot] = useState<AutomationsSnapshot | null>(null);
  const [presetDraft, setPresetDraft] = useState<PresetDraft | null>(null);
  const [runningChecks, setRunningChecks] = useState(false);
  const [localVerifications, setLocalVerifications] = useState<AssertionResult[] | null>(null);
  const [breakOnRiskByFlow, setBreakOnRiskByFlow] = useState<Record<string, boolean>>({});
  const [stepControlBusy, setStepControlBusy] = useState<number | null>(null);
  const [promoteOpen, setPromoteOpen] = useState(false);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [exportSource, setExportSource] = useState<{ flowId?: string; runId?: number } | null>(null);
  const [importOpen, setImportOpen] = useState(false);
  const [auditEntries, setAuditEntries] = useState<AuditEntry[]>([]);
  const [auditImage, setAuditImage] = useState<AuditEntry | null>(null);
  const [auditLoading, setAuditLoading] = useState(false);

  const settings = useSettings();
  const active = isActiveRun(run);
  const now = useNow(active);

  useEffect(() => {
    setLocalVerifications(null);
    setPresetDraft(null);
  }, [run?.id]);

  useEffect(() => {
    if (run?.verifications) {
      setLocalVerifications(null);
    }
  }, [run?.verifications]);

  useEffect(() => {
    let live = true;
    void automationsSnapshot()
      .then((next) => {
        if (live) {
          setSnapshot(next);
        }
      })
      .catch(() => {});

    const unlistenPromise = onAutomationsChanged((next) => {
      if (live) {
        setSnapshot(next);
      }
    });

    return () => {
      live = false;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  const auditTabFilter = run?.tabId ?? null;

  const refreshAuditLog = useCallback(async () => {
    setAuditLoading(true);
    try {
      const entries = await agentAuditLog(50, auditTabFilter);
      setAuditEntries([...entries].sort((a, b) => b.at - a.at).slice(0, 50));
    } catch {
      // Ignore transient IPC fetch errors when audit log is unavailable.
    } finally {
      setAuditLoading(false);
    }
  }, [auditTabFilter]);

  useEffect(() => {
    setAuditImage(null);
    if (tab !== "telemetry") {
      return;
    }
    let live = true;
    void refreshAuditLog();
    const unlistenPromise = onAutomationAudit((entry) => {
      if (!live) {
        return;
      }
      if (auditTabFilter != null && entry.tab !== auditTabFilter) {
        return;
      }
      setAuditEntries((previous) => [entry, ...previous].slice(0, 50));
    });
    return () => {
      live = false;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [tab, auditTabFilter, refreshAuditLog]);

  const plan = run?.plan ?? [];
  const planDone = plan.filter((item) => item.status === "done").length;
  const planSkipped = plan.filter((item) => item.status === "skipped").length;
  const planCompleted = planDone + planSkipped;
  const canEditPlan = !!run && run.source === "agent" && !!onPlanChange;

  const assertions = run?.assertions ?? [];
  const verifications = localVerifications ?? run?.verifications ?? [];
  const verificationMap = useMemo(() => {
    const map = new Map<string, AssertionResult>();
    for (const item of verifications) {
      map.set(item.id, item);
    }
    return map;
  }, [verifications]);
  const adhocVerifications = useMemo(() => {
    const ids = new Set(assertions.map((item) => item.id));
    return verifications.filter((item) => !ids.has(item.id));
  }, [assertions, verifications]);

  const { groups: sourceGroups, urls: sourceUrls } = useMemo(() => groupSources(run), [run]);
  const runArtifacts = useMemo(() => {
    if (!run) {
      return [];
    }
    const items: { stepIndex: number; at: number; artifact: AgentArtifact }[] = [];
    run.steps.forEach((step, stepIndex) => {
      if (step.artifact) {
        items.push({ stepIndex, at: step.at, artifact: step.artifact });
      }
    });
    return items;
  }, [run]);

  const datasets: DatasetInfo[] = useMemo(() => {
    return [...(snapshot?.datasets ?? [])].sort((a, b) => b.updated - a.updated).slice(0, 6);
  }, [snapshot?.datasets]);

  const flows: Flow[] = useMemo(() => {
    const all = snapshot?.flows ?? [];
    const needle = flowQuery.trim().toLowerCase();
    if (!needle) {
      return all;
    }
    return all.filter(
      (flow) =>
        flow.name.toLowerCase().includes(needle) ||
        flow.description.toLowerCase().includes(needle) ||
        flow.startUrl.toLowerCase().includes(needle),
    );
  }, [snapshot?.flows, flowQuery]);

  const activeFlowRuns: FlowRun[] = useMemo(() => {
    return (snapshot?.runs ?? []).filter((flowRun) => flowRun.status === "running" || flowRun.status === "paused");
  }, [snapshot?.runs]);

  const provider = settings?.aiProvider ?? "local";
  const fallbackModel = settings?.automation.agentModel || settings?.aiProviders[provider]?.model || "";
  const modelName = (run?.model || fallbackModel).trim();
  const modelPrice = useModelPrice(run && run.tokensIn + run.tokensOut > 0 ? modelName : "");
  const cost = run ? runCost(modelPrice, run.tokensIn, run.tokensOut) : null;

  const notifyAction = (message: string, action: Promise<unknown>) => {
    void action
      .then(() => onNotice?.(message))
      .catch((reason: unknown) => onNotice?.(errorOf(reason)));
  };

  const addPlanStep = () => {
    if (!canEditPlan || !run) {
      return;
    }
    const text = newStep.trim();
    if (!text) {
      return;
    }
    onPlanChange([...run.plan, { text, status: "pending" }]);
    setNewStep("");
  };

  const saveAssertions = (next: AssertionSpec[], message?: string) => {
    if (!run) {
      return;
    }
    if (onSetAssertions) {
      onSetAssertions(next);
      if (message) {
        onNotice?.(message);
      }
      return;
    }
    void agentSetAssertions(run.id, next)
      .then(() => {
        if (message) {
          onNotice?.(message);
        }
      })
      .catch((reason: unknown) => onNotice?.(errorOf(reason)));
  };

  const triggerRunAssertions = (one?: AssertionSpec) => {
    if (!run) {
      return;
    }
    if (onRunAssertions) {
      onRunAssertions(one);
      return;
    }
    setRunningChecks(true);
    void agentRunAssertions(run.id, one)
      .then((results) => {
        setLocalVerifications((previous) => {
          if (!one) {
            return results;
          }
          const byId = new Map((previous ?? run.verifications ?? []).map((item) => [item.id, item]));
          for (const item of results) {
            byId.set(item.id, item);
          }
          return [...byId.values()];
        });
        const passed = results.filter((item) => item.passed).length;
        onNotice?.(`Checks: ${passed}/${results.length} passed`);
      })
      .catch((reason: unknown) => onNotice?.(errorOf(reason)))
      .finally(() => setRunningChecks(false));
  };

  const openPreset = (kind: PresetKind) => {
    const startHost = run?.startUrl ? hostOf(run.startUrl) : "";
    setPresetDraft({
      kind,
      label: "",
      pattern: startHost && startHost !== "Other" ? `*${startHost}*` : "*",
      text: "",
      selector: "",
      min: "1",
      max: "",
      minRows: "1",
      soft: false,
    });
  };

  const submitPreset = () => {
    if (!run || !presetDraft) {
      return;
    }
    const idSuffix = `${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    let spec: AssertionSpec | null = null;
    const customLabel = presetDraft.label.trim();

    if (presetDraft.kind === "urlMatch") {
      const pattern = presetDraft.pattern.trim();
      if (!pattern) {
        onNotice?.("Enter a URL pattern.");
        return;
      }
      spec = {
        id: `assert-${idSuffix}`,
        label: customLabel || `URL matches ${pattern}`,
        kind: "urlMatch",
        pattern,
        mode: "wildcard",
        soft: presetDraft.soft,
      };
    } else if (presetDraft.kind === "textPresent") {
      const text = presetDraft.text.trim();
      if (!text) {
        onNotice?.("Enter expected text.");
        return;
      }
      spec = {
        id: `assert-${idSuffix}`,
        label: customLabel || `Text present: ${text.slice(0, 32)}`,
        kind: "textPresent",
        text,
        soft: presetDraft.soft,
      };
    } else if (presetDraft.kind === "textAbsent") {
      const text = presetDraft.text.trim();
      if (!text) {
        onNotice?.("Enter absent text.");
        return;
      }
      spec = {
        id: `assert-${idSuffix}`,
        label: customLabel || `Text absent: ${text.slice(0, 32)}`,
        kind: "textAbsent",
        text,
        soft: presetDraft.soft,
      };
    } else if (presetDraft.kind === "selectorCount") {
      const selector = presetDraft.selector.trim();
      if (!selector) {
        onNotice?.("Enter a CSS selector.");
        return;
      }
      const minParsed = presetDraft.min.trim() ? Number(presetDraft.min) : null;
      const maxParsed = presetDraft.max.trim() ? Number(presetDraft.max) : null;
      spec = {
        id: `assert-${idSuffix}`,
        label: customLabel || `Selector ${selector}`,
        kind: "selectorCount",
        selector,
        min: minParsed !== null && Number.isFinite(minParsed) ? minParsed : null,
        max: maxParsed !== null && Number.isFinite(maxParsed) ? maxParsed : null,
        soft: presetDraft.soft,
      };
    } else if (presetDraft.kind === "datasetSchema") {
      const minRows = Math.max(0, Number(presetDraft.minRows) || 1);
      spec = {
        id: `assert-${idSuffix}`,
        label: customLabel || `Dataset >= ${minRows} rows`,
        kind: "datasetSchema",
        minRows,
        soft: presetDraft.soft,
      };
    }

    if (!spec) {
      return;
    }
    saveAssertions([...assertions, spec], "Added assertion");
    setPresetDraft(null);
  };

  const copyCitations = () => {
    if (sourceUrls.length === 0) {
      return;
    }
    const markdown = sourceUrls.map((url, index) => `${index + 1}. [${hostOf(url)}${pathOf(url) === "/" ? "" : pathOf(url)}](${url})`).join("\n");
    notifyAction("Copied Markdown citations", copyText(markdown));
  };


  const handleFlowStepControl = (flowRunId: number, action: "next" | "continue" | "skip" | "abort") => {
    setStepControlBusy(flowRunId);
    void flowStepControl(flowRunId, action)
      .catch((reason: unknown) => onNotice?.(errorOf(reason)))
      .finally(() => setStepControlBusy(null));
  };

  const copyArtifactCsv = (artifact: AgentArtifact) => {
    if (artifact.datasetId) {
      notifyAction("Copied dataset CSV", copyDataset(artifact.datasetId, "csv"));
      return;
    }
    const csv = artifactToCsv(artifact);
    if (!csv) {
      onNotice?.("No tabular rows available for CSV.");
      return;
    }
    notifyAction("Copied CSV", copyText(csv));
  };

  const copyArtifactJson = (artifact: AgentArtifact) => {
    if (artifact.datasetId) {
      notifyAction("Copied dataset JSON", copyDataset(artifact.datasetId, "json"));
      return;
    }
    const payload = artifact.data ?? artifact.rowsPreview ?? artifact.preview ?? artifact;
    const text = typeof payload === "string" ? payload : JSON.stringify(payload, null, 2);
    notifyAction("Copied JSON", copyText(text));
  };

  const tabs: { key: InspectorTab; label: string; badge?: string; Icon: typeof ListChecks }[] = [
    {
      key: "plan",
      label: "Plan",
      badge: plan.length > 0 ? `${planCompleted}/${plan.length}` : assertions.length > 0 ? String(assertions.length) : undefined,
      Icon: ListChecks,
    },
    { key: "tabs", label: "Tabs", Icon: PanelsTopLeft },
    {
      key: "sources",
      label: "Sources",
      badge: sourceUrls.length + runArtifacts.length > 0 ? String(sourceUrls.length + runArtifacts.length) : undefined,
      Icon: ExternalLink,
    },
    {
      key: "flows",
      label: "Flows",
      badge: activeFlowRuns.length > 0 ? `${activeFlowRuns.length} live` : snapshot ? String(snapshot.flows.length) : undefined,
      Icon: Workflow,
    },
    { key: "telemetry", label: "Telemetry", Icon: Activity },
  ];

  const access = run ? withDefaults(run.access) : null;
  const totalTokens = run ? run.tokensIn + run.tokensOut : 0;
  const budgetPct = run && run.budget > 0 ? Math.min(100, Math.round((totalTokens / run.budget) * 100)) : 0;
  const stepPct = run && run.maxSteps > 0 ? Math.min(100, Math.round((run.actions / run.maxSteps) * 100)) : 0;
  const costCap = run?.maxCostUsd ?? 0;
  const costPct = costCap > 0 && cost !== null ? Math.min(100, Math.round((cost / costCap) * 100)) : 0;
  const elapsedMs = run ? Math.max(0, (run.finished || now) - run.started) : 0;

  return (
    <section
      id={id}
      aria-label="Mission inspector"
      className="@container/inspector flex min-h-0 flex-1 flex-col overflow-hidden border-zinc-800 bg-zinc-950/90 text-zinc-100"
    >
      <div id={`${id}-tabs`} role="tablist" aria-label="Mission inspector sections" className="flex shrink-0 items-center border-b border-zinc-800 bg-zinc-900/40 px-1 py-1.5 @min-[360px]/inspector:gap-1">
        {onClose ? (
          <IconButton id={`${id}-close`} label="Collapse workbench" className="size-7 shrink-0" onClick={onClose}>
            <PanelRightClose id={`${id}-close-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {tabs.map(({ key, label, badge, Icon }) => {
          const selected = tab === key;
          return (
            <button
              id={`${id}-tab-${key}`}
              key={key}
              type="button"
              role="tab"
              title={badge ? `${label} (${badge})` : label}
              aria-selected={selected}
              aria-controls={`${id}-panel-${key}`}
              className={cn(
                "inline-flex min-w-0 flex-auto items-center justify-center gap-1 rounded-md px-1 py-1 text-[11px] font-medium transition-colors",
                selected ? "bg-zinc-800 text-sky-300 ring-1 ring-zinc-700" : "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200",
              )}
              onClick={() => setTab(key)}
            >
              <Icon id={`${id}-tab-${key}-icon`} className="hidden size-3 shrink-0 @min-[360px]/inspector:block" aria-hidden />
              <span id={`${id}-tab-${key}-label`} className="truncate">{label}</span>
              {badge ? (
                <span id={`${id}-tab-${key}-badge`} className={cn("hidden rounded-full px-1 text-[10px] tabular-nums @min-[470px]/inspector:block", selected ? "bg-sky-950/80 text-sky-300" : "bg-zinc-900 text-zinc-500")}>
                  {badge}
                </span>
              ) : null}
            </button>
          );
        })}
      </div>

      <div id={`${id}-body`} className="min-h-0 flex-1 overflow-y-auto p-3">
        {tab === "tabs" && <AgentTabs id={id} run={run} onShowTab={onShowTab} />}
        {tab === "plan" ? (
          <div id={`${id}-panel-plan`} role="tabpanel" aria-labelledby={`${id}-tab-plan`} className="flex flex-col gap-3">
            <div id={`${id}-plan-summary`} className="flex items-center justify-between gap-2 rounded-md bg-zinc-900/70 px-2.5 py-2 text-xs ring-1 ring-zinc-800">
              <div className="flex flex-col">
                <span className="font-medium text-zinc-200">
                  {plan.length > 0 ? `${planCompleted} of ${plan.length} completed` : "No checklist steps yet"}
                </span>
                <span className="text-[11px] text-zinc-500">
                  {plan.length > 0
                    ? `${planDone} done${planSkipped > 0 ? ` · ${planSkipped} skipped` : ""}${canEditPlan ? " · click status to toggle" : ""}`
                    : canEditPlan
                      ? "Add a step below to guide this run."
                      : "The agent populates steps for multi-part tasks."}
                </span>
              </div>
              {plan.length > 0 ? (
                <span className="shrink-0 rounded-full bg-zinc-800 px-2 py-0.5 text-[11px] font-medium tabular-nums text-sky-300">
                  {Math.round((planCompleted / plan.length) * 100)}%
                </span>
              ) : null}
            </div>

            {plan.length > 0 ? (
              <AgentPlan id={`${id}-plan-list`} plan={plan} embedded editable={canEditPlan} onChange={onPlanChange} />
            ) : null}

            {canEditPlan ? (
              <form
                id={`${id}-plan-add`}
                className="flex gap-1.5"
                onSubmit={(event) => {
                  event.preventDefault();
                  addPlanStep();
                }}
              >
                <input
                  id={`${id}-plan-add-input`}
                  type="text"
                  className={cn(inputClassName, "h-7 flex-1 py-1 text-xs")}
                  placeholder="Add step to plan…"
                  value={newStep}
                  onChange={(event) => setNewStep(event.target.value)}
                />
                <Button id={`${id}-plan-add-submit`} size="sm" variant="secondary" type="submit" disabled={!newStep.trim()}>
                  <Plus className="size-3.5" aria-hidden />
                  Add
                </Button>
              </form>
            ) : null}

            <div id={`${id}-assertions-card`} className="flex flex-col gap-2 rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <ShieldCheck className="size-3.5 text-sky-400" aria-hidden />
                  <span className="text-xs font-medium text-zinc-200">Assertions &amp; Verification Gates</span>
                  {assertions.length > 0 ? (
                    <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                      {assertions.length}
                    </span>
                  ) : null}
                </div>
                <Button
                  id={`${id}-assertions-run`}
                  size="xs"
                  variant="outline"
                  disabled={!run || assertions.length === 0 || runningChecks}
                  onClick={() => triggerRunAssertions()}
                >
                  <Play className="size-3 text-sky-400" aria-hidden />
                  {runningChecks ? "Running…" : "Run checks"}
                </Button>
              </div>

              {run ? (
                <>
                  {assertions.length > 0 ? (
                    <ul id={`${id}-assertions-list`} className="flex flex-col gap-1.5">
                      {assertions.map((spec, index) => {
                        const result = verificationMap.get(spec.id);
                        const isSoft = !!(result?.soft ?? spec.soft);
                        return (
                          <li
                            id={`${id}-assertion-${index}`}
                            key={spec.id}
                            className="flex flex-col gap-1 rounded bg-zinc-950/70 px-2 py-1.5 text-[11px] ring-1 ring-zinc-800/80"
                          >
                            <div className="flex items-center gap-1.5">
                              {result ? (
                                result.passed ? (
                                  <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-emerald-950/70 px-1.5 py-0.5 text-[10px] font-medium text-emerald-300 ring-1 ring-emerald-800/60">
                                    <CheckCircle2 className="size-2.5" aria-hidden />
                                    pass
                                  </span>
                                ) : isSoft ? (
                                  <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-amber-950/70 px-1.5 py-0.5 text-[10px] font-medium text-amber-300 ring-1 ring-amber-800/60">
                                    <AlertTriangle className="size-2.5" aria-hidden />
                                    soft
                                  </span>
                                ) : (
                                  <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-red-950/70 px-1.5 py-0.5 text-[10px] font-medium text-red-300 ring-1 ring-red-800/60">
                                    <XCircle className="size-2.5" aria-hidden />
                                    fail
                                  </span>
                                )
                              ) : (
                                <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
                                  pending
                                </span>
                              )}
                              <span className="shrink-0 rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] text-sky-300 ring-1 ring-zinc-800">
                                {kindLabel(spec.kind)}
                              </span>
                              <span className="min-w-0 flex-1 truncate font-medium text-zinc-200" title={spec.label || assertionTargetSummary(spec)}>
                                {spec.label || assertionTargetSummary(spec)}
                              </span>
                              <button
                                id={`${id}-assertion-${index}-soft`}
                                type="button"
                                title={spec.soft ? "Soft check (warn only). Click to make required." : "Hard gate (fail on mismatch). Click to make soft."}
                                className={cn(
                                  "shrink-0 rounded px-1.5 py-0.5 text-[10px] ring-1 transition-colors",
                                  spec.soft
                                    ? "bg-amber-950/60 text-amber-300 ring-amber-800/60 hover:bg-amber-950"
                                    : "bg-zinc-900 text-zinc-400 ring-zinc-800 hover:text-zinc-200",
                                )}
                                onClick={() =>
                                  saveAssertions(
                                    assertions.map((item) => (item.id === spec.id ? { ...item, soft: !item.soft } : item)),
                                  )
                                }
                              >
                                {spec.soft ? "soft" : "hard"}
                              </button>
                              <IconButton
                                id={`${id}-assertion-${index}-run`}
                                label="Run this check"
                                className="size-5 text-zinc-400 hover:text-sky-300"
                                disabled={runningChecks}
                                onClick={() => triggerRunAssertions(spec)}
                              >
                                <Play className="size-2.5" aria-hidden />
                              </IconButton>
                              <IconButton
                                id={`${id}-assertion-${index}-delete`}
                                label="Delete assertion"
                                className="size-5 text-zinc-500 hover:text-red-400"
                                onClick={() => saveAssertions(assertions.filter((item) => item.id !== spec.id))}
                              >
                                <Trash2 className="size-2.5" aria-hidden />
                              </IconButton>
                            </div>
                            <div className="truncate text-[10px] text-zinc-500">{assertionTargetSummary(spec)}</div>
                            {result && (result.detail || result.actual) ? (
                              <div className={cn("truncate text-[10px]", result.passed ? "text-emerald-400/80" : isSoft ? "text-amber-300/90" : "text-red-300/90")}>
                                {result.detail}
                                {result.actual ? `${result.detail ? " · " : ""}actual: ${result.actual}` : ""}
                              </div>
                            ) : null}
                          </li>
                        );
                      })}
                    </ul>
                  ) : (
                    <p id={`${id}-assertions-empty`} className="text-[11px] text-zinc-500">
                      Add deterministic assertions to verify page state or datasets.
                    </p>
                  )}

                  {adhocVerifications.length > 0 ? (
                    <div id={`${id}-assertions-adhoc`} className="flex flex-col gap-1 border-t border-zinc-800/70 pt-1.5">
                      <span className="text-[10px] font-medium uppercase tracking-wide text-zinc-500">Latest checks</span>
                      {adhocVerifications.map((result) => (
                        <div key={result.id} className="flex items-center gap-1.5 text-[11px]">
                          <span
                            className={cn(
                              "shrink-0 rounded px-1 py-0.5 text-[10px]",
                              result.passed
                                ? "bg-emerald-950/70 text-emerald-300"
                                : result.soft
                                  ? "bg-amber-950/70 text-amber-300"
                                  : "bg-red-950/70 text-red-300",
                            )}
                          >
                            {result.passed ? "pass" : result.soft ? "soft" : "fail"}
                          </span>
                          <span className="min-w-0 flex-1 truncate text-zinc-300" title={result.detail}>
                            {result.label || result.kind}: {result.detail}
                          </span>
                        </div>
                      ))}
                    </div>
                  ) : null}

                  <div id={`${id}-assertions-presets`} className="flex flex-wrap gap-1 pt-0.5">
                    {ASSERTION_PRESETS.map((preset) => (
                      <button
                        id={`${id}-assertions-preset-${preset.kind}`}
                        key={preset.kind}
                        type="button"
                        className={cn(
                          "inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] ring-1 transition-colors",
                          presetDraft?.kind === preset.kind
                            ? "bg-sky-950/70 text-sky-300 ring-sky-700/70"
                            : "bg-zinc-950 text-zinc-400 ring-zinc-800 hover:bg-zinc-800 hover:text-zinc-200",
                        )}
                        onClick={() => openPreset(preset.kind)}
                      >
                        <Plus className="size-2.5" aria-hidden />
                        {preset.label}
                      </button>
                    ))}
                  </div>

                  {presetDraft ? (
                    <form
                      id={`${id}-assertion-preset-form`}
                      className="flex flex-col gap-1.5 rounded bg-zinc-950/80 p-2 ring-1 ring-zinc-700/80"
                      onSubmit={(event) => {
                        event.preventDefault();
                        submitPreset();
                      }}
                    >
                      {presetDraft.kind === "urlMatch" ? (
                        <input
                          id={`${id}-preset-pattern`}
                          type="text"
                          className={cn(inputClassName, "h-7 py-1 text-xs")}
                          placeholder="URL wildcard pattern (e.g. *example.com/done*)"
                          value={presetDraft.pattern}
                          onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, pattern: event.target.value } : prev))}
                        />
                      ) : null}
                      {presetDraft.kind === "textPresent" || presetDraft.kind === "textAbsent" ? (
                        <input
                          id={`${id}-preset-text`}
                          type="text"
                          className={cn(inputClassName, "h-7 py-1 text-xs")}
                          placeholder={presetDraft.kind === "textPresent" ? "Text expected on page…" : "Text that must be absent…"}
                          value={presetDraft.text}
                          onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, text: event.target.value } : prev))}
                        />
                      ) : null}
                      {presetDraft.kind === "selectorCount" ? (
                        <div className="flex flex-col gap-1.5">
                          <input
                            id={`${id}-preset-selector`}
                            type="text"
                            className={cn(inputClassName, "h-7 py-1 font-mono text-xs")}
                            placeholder="CSS selector (e.g. table tbody tr)"
                            value={presetDraft.selector}
                            onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, selector: event.target.value } : prev))}
                          />
                          <div className="grid grid-cols-2 gap-1.5">
                            <input
                              id={`${id}-preset-min`}
                              type="number"
                              min={0}
                              className={cn(inputClassName, "h-7 py-1 text-xs")}
                              placeholder="Min count"
                              value={presetDraft.min}
                              onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, min: event.target.value } : prev))}
                            />
                            <input
                              id={`${id}-preset-max`}
                              type="number"
                              min={0}
                              className={cn(inputClassName, "h-7 py-1 text-xs")}
                              placeholder="Max (optional)"
                              value={presetDraft.max}
                              onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, max: event.target.value } : prev))}
                            />
                          </div>
                        </div>
                      ) : null}
                      {presetDraft.kind === "datasetSchema" ? (
                        <input
                          id={`${id}-preset-min-rows`}
                          type="number"
                          min={0}
                          className={cn(inputClassName, "h-7 py-1 text-xs")}
                          placeholder="Minimum dataset rows"
                          value={presetDraft.minRows}
                          onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, minRows: event.target.value } : prev))}
                        />
                      ) : null}
                      <div className="flex items-center justify-between gap-2 pt-0.5">
                        <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-400">
                          <input
                            id={`${id}-preset-soft`}
                            type="checkbox"
                            className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                            checked={presetDraft.soft}
                            onChange={(event) => setPresetDraft((prev) => (prev ? { ...prev, soft: event.target.checked } : prev))}
                          />
                          <span>Soft gate</span>
                        </label>
                        <div className="flex items-center gap-1">
                          <Button id={`${id}-preset-cancel`} size="xs" variant="ghost" onClick={() => setPresetDraft(null)}>
                            Cancel
                          </Button>
                          <Button id={`${id}-preset-submit`} size="xs" variant="primary" type="submit">
                            Add
                          </Button>
                        </div>
                      </div>
                    </form>
                  ) : null}
                </>
              ) : (
                <p id={`${id}-assertions-no-run`} className="text-[11px] text-zinc-500">
                  Select or start a run to manage verification assertions.
                </p>
              )}
            </div>

            {run && (onVerify || onSaveFlow) ? (
              <div id={`${id}-plan-actions`} className="flex flex-wrap gap-1.5 border-t border-zinc-800/80 pt-2.5">
                {onVerify ? (
                  <Button id={`${id}-plan-verify`} size="xs" variant="outline" onClick={onVerify}>
                    <ShieldCheck className="size-3 text-sky-400" aria-hidden />
                    Verify
                  </Button>
                ) : null}
                {onSaveFlow ? (
                  <Button
                    id={`${id}-plan-save-flow`}
                    size="xs"
                    variant="outline"
                    disabled={run.flowSteps <= 0}
                    title={run.flowSteps > 0 ? `Save ${run.flowSteps} recorded page actions as a reusable flow` : "No replayable page actions recorded yet"}
                    onClick={onSaveFlow}
                  >
                    <Workflow className="size-3 text-sky-400" aria-hidden />
                    Save as flow{run.flowSteps > 0 ? ` (${run.flowSteps})` : ""}
                  </Button>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : null}

        {tab === "sources" ? (
          <div id={`${id}-panel-sources`} role="tabpanel" aria-labelledby={`${id}-tab-sources`} className="flex flex-col gap-3">
            <div id={`${id}-sources-actions`} className="flex flex-wrap gap-1.5">
              <Button id={`${id}-sources-copy`} size="xs" variant="outline" disabled={sourceUrls.length === 0} onClick={copyCitations}>
                <Copy className="size-3" aria-hidden />
                Copy Markdown citations
              </Button>
            </div>

            {sourceGroups.length > 0 ? (
              <div id={`${id}-sources-groups`} className="flex flex-col gap-2">
                {sourceGroups.map((group, groupIndex) => (
                  <div id={`${id}-sources-group-${groupIndex}`} key={group.host} className="rounded-md bg-zinc-900/70 p-2 ring-1 ring-zinc-800">
                    <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-zinc-200">
                      <FavIcon id={`${id}-sources-group-${groupIndex}-favicon`} url={group.items[0].url} className="size-3.5" />
                      <span className="min-w-0 flex-1 truncate">{group.host}</span>
                      <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">{group.items.length}</span>
                    </div>
                    <ul className="flex flex-col gap-1">
                      {group.items.map((item, itemIndex) => {
                        const openable = isOpenableUrl(item.url);
                        return (
                          <li key={item.url} className="flex items-center gap-1.5 rounded px-1.5 py-1 hover:bg-zinc-800/70">
                            <span className="min-w-0 flex-1 truncate text-[11px] text-zinc-400" title={item.url}>
                              {item.path}
                            </span>
                            {item.isStart ? (
                              <span className="shrink-0 rounded bg-sky-950/70 px-1 py-0.5 text-[10px] text-sky-300 ring-1 ring-sky-900/60">
                                start
                              </span>
                            ) : null}
                            <Button
                              id={`${id}-sources-open-${groupIndex}-${itemIndex}`}
                              size="xs"
                              variant="ghost"
                              disabled={!openable}
                              title={openable ? `Open ${item.url} in a new tab` : item.url}
                              onClick={() => {
                                if (openable) {
                                  notifyAction("Opened in new tab", createTab(item.url));
                                }
                              }}
                            >
                              <ExternalLink className="size-3" aria-hidden />
                              Open tab
                            </Button>
                          </li>
                        );
                      })}
                    </ul>
                  </div>
                ))}
              </div>
            ) : (
              <p id={`${id}-sources-empty`} className="rounded-md bg-zinc-900/50 px-3 py-3 text-xs text-zinc-500 ring-1 ring-zinc-800/70">
                No source URLs recorded for this run yet.
              </p>
            )}

            <div id={`${id}-artifacts-section`} className="border-t border-zinc-800 pt-2.5">
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-300">
                  <Table2 className="size-3.5 text-sky-400" aria-hidden />
                  Run Artifacts
                </span>
                {runArtifacts.length > 0 ? (
                  <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                    {runArtifacts.length}
                  </span>
                ) : null}
              </div>
              {runArtifacts.length > 0 ? (
                <ul id={`${id}-artifacts-list`} className="flex flex-col gap-1.5">
                  {runArtifacts.map(({ stepIndex, artifact }, idx) => {
                    const KindIcon =
                      artifact.kind === "dataset"
                        ? Database
                        : artifact.kind === "table"
                          ? Table2
                          : artifact.kind === "json"
                            ? Braces
                            : FileText;
                    const rowCount = artifact.totalRows ?? artifact.rowsPreview?.length ?? (Array.isArray(artifact.data) ? artifact.data.length : null);
                    const colCount = artifact.columns?.length ?? null;
                    const hasCsv = !!artifact.datasetId || artifactToCsv(artifact) !== null;
                    return (
                      <li
                        id={`${id}-artifact-${idx}`}
                        key={`${stepIndex}-${artifact.title}-${idx}`}
                        className="flex flex-col gap-1.5 rounded-md bg-zinc-900/70 p-2 text-xs ring-1 ring-zinc-800"
                      >
                        <div className="flex items-start gap-2">
                          <KindIcon className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                          <div className="min-w-0 flex-1">
                            <div className="truncate font-medium text-zinc-200">{artifact.title || artifact.name || "Untitled artifact"}</div>
                            <div className="truncate text-[10px] text-zinc-500">
                              Step #{stepIndex + 1} · {artifact.kind}
                              {rowCount !== null ? ` · ${rowCount} ${rowCount === 1 ? "row" : "rows"}` : ""}
                              {colCount !== null && colCount > 0 ? ` · ${colCount} cols` : ""}
                              {artifact.mime ? ` · ${artifact.mime}` : ""}
                            </div>
                          </div>
                        </div>
                        {artifact.path ? (
                          <div className="truncate rounded bg-zinc-950/70 px-1.5 py-1 font-mono text-[10px] text-zinc-400" title={artifact.path}>
                            {artifact.path}
                          </div>
                        ) : artifact.preview ? (
                          <div className="line-clamp-2 rounded bg-zinc-950/70 px-1.5 py-1 text-[10px] text-zinc-400">
                            {artifact.preview}
                          </div>
                        ) : null}
                        <div className="flex flex-wrap gap-1">
                          {hasCsv ? (
                            <Button id={`${id}-artifact-${idx}-csv`} size="xs" variant="outline" onClick={() => copyArtifactCsv(artifact)}>
                              <Copy className="size-3" aria-hidden />
                              CSV
                            </Button>
                          ) : null}
                          <Button id={`${id}-artifact-${idx}-json`} size="xs" variant="outline" onClick={() => copyArtifactJson(artifact)}>
                            <Copy className="size-3" aria-hidden />
                            JSON
                          </Button>
                          {artifact.datasetId ? (
                            <Button
                              id={`${id}-artifact-${idx}-open`}
                              size="xs"
                              variant="ghost"
                              onClick={() => notifyAction("Opened dataset in Automations", openAutomations(`tab=datasets&dataset=${artifact.datasetId}`))}
                            >
                              <ExternalLink className="size-3" aria-hidden />
                              Open
                            </Button>
                          ) : artifact.path ? (
                            <Button
                              id={`${id}-artifact-${idx}-copy-path`}
                              size="xs"
                              variant="ghost"
                              onClick={() => notifyAction("Copied file path", copyText(artifact.path ?? ""))}
                            >
                              <Copy className="size-3" aria-hidden />
                              Path
                            </Button>
                          ) : (
                            <Button
                              id={`${id}-artifact-${idx}-scripting`}
                              size="xs"
                              variant="ghost"
                              onClick={() => notifyAction("Opened Scripting panel", toggleScriptingPanel(true))}
                            >
                              <ExternalLink className="size-3" aria-hidden />
                              Scripting
                            </Button>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <p id={`${id}-artifacts-empty`} className="text-[11px] text-zinc-500">
                  No artifacts captured in this run yet.
                </p>
              )}
            </div>

            <div id={`${id}-datasets-section`} className="border-t border-zinc-800 pt-2.5">
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-300">
                  <Database className="size-3.5 text-sky-400" aria-hidden />
                  Recent datasets
                </span>
                <Button
                  id={`${id}-datasets-open`}
                  size="xs"
                  variant="ghost"
                  onClick={() => notifyAction("Opened Automations", openAutomations("tab=datasets"))}
                >
                  Open in Automations
                </Button>
              </div>
              {datasets.length > 0 ? (
                <ul id={`${id}-datasets-list`} className="flex flex-col gap-1">
                  {datasets.map((dataset) => (
                    <li
                      key={dataset.id}
                      className="flex items-center gap-2 rounded-md bg-zinc-900/70 px-2.5 py-1.5 text-xs ring-1 ring-zinc-800"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="truncate font-medium text-zinc-200">{dataset.name || "Untitled dataset"}</div>
                        <div className="truncate text-[10px] text-zinc-500">
                          {dataset.rows} {dataset.rows === 1 ? "row" : "rows"} · {dataset.columns.length} cols
                          {dataset.source ? ` · ${hostOf(dataset.source)}` : ""}
                        </div>
                      </div>
                      <Button
                        id={`${id}-dataset-${dataset.id}-open`}
                        size="xs"
                        variant="outline"
                        onClick={() => notifyAction("Opened dataset in Automations", openAutomations(`tab=datasets&dataset=${dataset.id}`))}
                      >
                        Open
                      </Button>
                    </li>
                  ))}
                </ul>
              ) : (
                <p id={`${id}-datasets-empty`} className="text-[11px] text-zinc-500">
                  No extracted datasets yet.
                </p>
              )}
            </div>
          </div>
        ) : null}

        {tab === "flows" ? (
          <div id={`${id}-panel-flows`} role="tabpanel" aria-labelledby={`${id}-tab-flows`} className="flex flex-col gap-2.5">
            <div id={`${id}-flows-toolbar`} className="flex items-center gap-1.5">
              <div className="relative min-w-0 flex-1">
                <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-zinc-500" aria-hidden />
                <input
                  id={`${id}-flows-search`}
                  type="text"
                  className={cn(inputClassName, "h-7 py-1 pl-7 pr-6 text-xs")}
                  placeholder="Search saved flows…"
                  value={flowQuery}
                  onChange={(event) => setFlowQuery(event.target.value)}
                />
                {flowQuery ? (
                  <button
                    id={`${id}-flows-search-clear`}
                    type="button"
                    aria-label="Clear flow search"
                    className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-zinc-500 hover:text-zinc-200"
                    onClick={() => setFlowQuery("")}
                  >
                    <X className="size-3" aria-hidden />
                  </button>
                ) : null}
              </div>
              <Button id={`${id}-flows-import`} size="xs" variant="outline" onClick={() => setImportOpen(true)}>
                <FileUp className="size-3" aria-hidden />
                Import Bundle…
              </Button>
              <Button id={`${id}-flows-open-automations`} size="xs" variant="outline" onClick={() => void openAutomations()}>
                <ExternalLink className="size-3" aria-hidden />
                Open Automations
              </Button>
            </div>

            <div id={`${id}-flows-promote-row`} className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-zinc-900/60 px-2.5 py-2 ring-1 ring-zinc-800">
              <div className="min-w-0 flex-1">
                <div className="truncate text-xs font-medium text-zinc-200">Playbook &amp; schedule</div>
                <div className="truncate text-[10px] text-zinc-500">
                  {run ? `Turn Run #${run.id} into a flow, schedule, or bundle` : "Select a run to promote, schedule, or export"}
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                <Button
                  id={`${id}-flows-schedule`}
                  size="xs"
                  variant="outline"
                  disabled={!run}
                  onClick={() => setScheduleOpen(true)}
                >
                  <CalendarClock className="size-3" aria-hidden />
                  Schedule / Watch…
                </Button>
                <Button
                  id={`${id}-flows-export-run`}
                  size="xs"
                  variant="outline"
                  disabled={!run}
                  onClick={() => run && setExportSource({ runId: run.id })}
                >
                  <FileDown className="size-3" aria-hidden />
                  Export Bundle…
                </Button>
                <Button
                  id={`${id}-flows-promote`}
                  size="xs"
                  variant="primary"
                  disabled={!run && !onPromotePlaybook}
                  onClick={() => (onPromotePlaybook ? onPromotePlaybook() : setPromoteOpen(true))}
                >
                  <Workflow className="size-3" aria-hidden />
                  Promote Run to Playbook…
                </Button>
              </div>
            </div>

            {activeFlowRuns.length > 0 ? (
              <div id={`${id}-replay-debugger`} className="flex flex-col gap-2">
                {activeFlowRuns.map((flowRun) => {
                  const bp = flowRun.pendingBreakpoint;
                  const busy = stepControlBusy === flowRun.id;
                  return (
                    <div
                      id={`${id}-replay-debugger-${flowRun.id}`}
                      key={flowRun.id}
                      className="flex flex-col gap-2 rounded-md border border-sky-800/70 bg-sky-950/25 p-2.5 text-xs"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5">
                          {flowRun.status === "paused" ? (
                            <Pause className="size-3.5 shrink-0 text-amber-400" aria-hidden />
                          ) : (
                            <Play className="size-3.5 shrink-0 animate-pulse text-sky-400" aria-hidden />
                          )}
                          <span className="truncate font-semibold text-zinc-100">{flowRun.flowName}</span>
                        </div>
                        <div className="flex shrink-0 items-center gap-1">
                          {flowRun.mode ? (
                            <span className="rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-300 ring-1 ring-zinc-700">
                              {flowRun.mode}
                            </span>
                          ) : null}
                          <span
                            className={cn(
                              "rounded px-1.5 py-0.5 text-[10px] font-medium",
                              flowRun.status === "paused" ? "bg-amber-950/80 text-amber-200 ring-1 ring-amber-800/70" : "bg-sky-950/80 text-sky-200 ring-1 ring-sky-800/70",
                            )}
                          >
                            {flowRun.status}
                          </span>
                        </div>
                      </div>

                      <div className="truncate text-[11px] text-zinc-300">
                        {flowRun.current != null ? `Step ${flowRun.current + 1}: ` : ""}
                        {flowRun.currentLabel || "Executing…"}
                      </div>

                      {bp ? (
                        <div id={`${id}-replay-bp-${flowRun.id}`} className="flex flex-col gap-1 rounded bg-zinc-950/80 p-2 ring-1 ring-amber-800/60">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <ShieldAlert className="size-3.5 shrink-0 text-amber-400" aria-hidden />
                            <span className={cn("rounded px-1.5 py-0.5 text-[10px] font-medium ring-1", riskBadgeTone(bp.risk || bp.kind))}>
                              {bp.risk || bp.kind}
                            </span>
                            <span className="min-w-0 flex-1 truncate font-medium text-zinc-100">{bp.label}</span>
                          </div>
                          {bp.reason ? <div className="text-[11px] text-zinc-400">{bp.reason}</div> : null}
                          <div className="flex items-center gap-2 text-[10px] text-zinc-500">
                            <span>Step #{bp.index + 1}</span>
                            {bp.locatorBy ? <span>locator: {bp.locatorBy}</span> : null}
                            <span className={bp.dryOk ? "text-emerald-400" : "text-amber-300"}>{bp.dryOk ? "target ok" : "needs check"}</span>
                          </div>
                        </div>
                      ) : null}

                      <div id={`${id}-replay-controls-${flowRun.id}`} className="flex flex-wrap gap-1">
                        <Button
                          id={`${id}-replay-${flowRun.id}-next`}
                          size="xs"
                          variant="primary"
                          disabled={busy}
                          onClick={() => handleFlowStepControl(flowRun.id, "next")}
                        >
                          <StepForward className="size-3" aria-hidden />
                          Step Next
                        </Button>
                        <Button
                          id={`${id}-replay-${flowRun.id}-continue`}
                          size="xs"
                          variant="secondary"
                          disabled={busy}
                          onClick={() => handleFlowStepControl(flowRun.id, "continue")}
                        >
                          <Play className="size-3" aria-hidden />
                          Continue
                        </Button>
                        <Button
                          id={`${id}-replay-${flowRun.id}-skip`}
                          size="xs"
                          variant="outline"
                          disabled={busy}
                          onClick={() => handleFlowStepControl(flowRun.id, "skip")}
                        >
                          <SkipForward className="size-3" aria-hidden />
                          Skip
                        </Button>
                        <Button
                          id={`${id}-replay-${flowRun.id}-abort`}
                          size="xs"
                          variant="destructiveOutline"
                          disabled={busy}
                          onClick={() => handleFlowStepControl(flowRun.id, "abort")}
                        >
                          <Square className="size-3" aria-hidden />
                          Abort
                        </Button>
                      </div>
                    </div>
                  );
                })}
              </div>
            ) : null}

            {flows.length > 0 ? (
              <ul id={`${id}-flows-list`} className="flex flex-col gap-1.5">
                {flows.map((flow) => {
                  const enabledSteps = flow.steps.filter((step) => !step.disabled).length;
                  const breakOnRisk = breakOnRiskByFlow[flow.id] ?? false;
                  return (
                    <li
                      id={`${id}-flow-${flow.id}`}
                      key={flow.id}
                      className="flex flex-col gap-1.5 rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-medium text-zinc-100">{flow.name}</div>
                          {flow.description ? (
                            <p className="mt-0.5 line-clamp-2 text-[11px] text-zinc-400">{flow.description}</p>
                          ) : null}
                        </div>
                        <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                          {enabledSteps} {enabledSteps === 1 ? "step" : "steps"}
                        </span>
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <Button
                          id={`${id}-flow-${flow.id}-run`}
                          size="xs"
                          variant="primary"
                          onClick={() =>
                            notifyAction(
                              `Running flow “${flow.name}”`,
                              runFlow(flow.id, activeTabId ?? undefined, breakOnRisk ? { mode: "run", breakOnRisk: true } : undefined),
                            )
                          }
                        >
                          <Play className="size-3" aria-hidden />
                          Run in current tab
                        </Button>
                        <Button
                          id={`${id}-flow-${flow.id}-dry-run`}
                          size="xs"
                          variant="outline"
                          onClick={() =>
                            notifyAction(
                              `Dry-run “${flow.name}”`,
                              runFlow(flow.id, activeTabId ?? undefined, { mode: "dryRun", breakOnRisk }),
                            )
                          }
                        >
                          <FlaskConical className="size-3 text-sky-400" aria-hidden />
                          Dry-run
                        </Button>
                        <Button
                          id={`${id}-flow-${flow.id}-step`}
                          size="xs"
                          variant="outline"
                          onClick={() =>
                            notifyAction(
                              `Step-through “${flow.name}”`,
                              runFlow(flow.id, activeTabId ?? undefined, { mode: "step", breakOnRisk }),
                            )
                          }
                        >
                          <StepForward className="size-3 text-sky-400" aria-hidden />
                          Step-through
                        </Button>
                        <Button
                          id={`${id}-flow-${flow.id}-agent`}
                          size="xs"
                          variant="outline"
                          disabled={!onRunPrompt}
                          onClick={() => onRunPrompt?.(`/flow ${flow.name}`)}
                        >
                          <Sparkles className="size-3 text-sky-400" aria-hidden />
                          Ask agent to run
                        </Button>
                        <Button
                          id={`${id}-flow-${flow.id}-export`}
                          size="xs"
                          variant="outline"
                          onClick={() => setExportSource({ flowId: flow.id })}
                        >
                          <FileDown className="size-3" aria-hidden />
                          Export Bundle…
                        </Button>
                      </div>
                      <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-400">
                        <input
                          id={`${id}-flow-${flow.id}-break-risk`}
                          type="checkbox"
                          className="size-3.5 rounded border-zinc-700 bg-zinc-950 accent-sky-500"
                          checked={breakOnRisk}
                          onChange={(event) =>
                            setBreakOnRiskByFlow((previous) => ({
                              ...previous,
                              [flow.id]: event.target.checked,
                            }))
                          }
                        />
                        <span>Break on risky actions</span>
                      </label>
                    </li>
                  );
                })}
              </ul>
            ) : (
              <p id={`${id}-flows-empty`} className="rounded-md bg-zinc-900/50 px-3 py-3 text-xs text-zinc-500 ring-1 ring-zinc-800/70">
                {flowQuery.trim() ? `No flows match “${flowQuery.trim()}”.` : "No saved flows yet. Record one or save a run's actions as a flow."}
              </p>
            )}
          </div>
        ) : null}

        {tab === "telemetry" ? (
          <div id={`${id}-panel-telemetry`} role="tabpanel" aria-labelledby={`${id}-tab-telemetry`} className="flex flex-col gap-2.5">
            {run ? (
              <>
                <div id={`${id}-telemetry-status`} className="flex items-center justify-between gap-2 rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
                  <div className="flex items-center gap-2">
                    <span className={cn("size-2 rounded-full", STATUS_TONE[run.status], active && run.status === "running" && "animate-pulse")} />
                    <div>
                      <div className="text-xs font-medium text-zinc-100">{STATUS_TEXT[run.status]}</div>
                      <div className="text-[11px] text-zinc-500">
                        Elapsed {formatElapsed(elapsedMs)} · {run.source.toUpperCase()}
                        {modelName ? ` · ${modelName}` : ""}
                      </div>
                    </div>
                  </div>
                  {run.tabId ? (
                    <Button id={`${id}-telemetry-show-tab`} size="xs" variant="ghost" onClick={() => onShowTab(run.tabId)}>
                      Show tab
                    </Button>
                  ) : null}
                </div>

                <div id={`${id}-telemetry-steps`} className="rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
                  <div className="mb-1 flex items-center justify-between text-[11px]">
                    <span className="flex items-center gap-1.5 text-zinc-400">
                      <span>Step progress</span>
                      {run.hardStop ? (
                        <span className="rounded bg-amber-950/70 px-1 py-0.5 text-[9px] font-medium uppercase text-amber-300 ring-1 ring-amber-800/60">
                          hard stop
                        </span>
                      ) : null}
                    </span>
                    <span className="font-medium tabular-nums text-zinc-200">
                      {run.actions}
                      {run.maxSteps > 0 ? ` / ${run.maxSteps} (${stepPct}%)` : " actions"}
                    </span>
                  </div>
                  {run.maxSteps > 0 ? (
                    <div className="h-1.5 overflow-hidden rounded-full bg-zinc-800">
                      <div
                        className={cn("h-full rounded-full transition-[width]", stepPct >= 95 ? "bg-red-500" : stepPct >= 80 ? "bg-amber-400" : "bg-sky-500")}
                        style={{ width: `${stepPct}%` }}
                      />
                    </div>
                  ) : null}
                </div>

                <div id={`${id}-telemetry-tokens`} className="rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
                  <div className="mb-1.5 flex items-center justify-between text-[11px]">
                    <span className="text-zinc-400">Token usage</span>
                    <span className="font-medium tabular-nums text-zinc-200">
                      {formatTokens(totalTokens)}
                      {run.budget > 0 ? ` / ${formatTokens(run.budget)} (${budgetPct}%)` : " · no budget limit"}
                    </span>
                  </div>
                  {run.budget > 0 ? (
                    <div className="mb-2 h-1.5 overflow-hidden rounded-full bg-zinc-800">
                      <div
                        className={cn("h-full rounded-full transition-[width]", budgetPct >= 95 ? "bg-red-500" : budgetPct >= 85 ? "bg-amber-400" : "bg-emerald-500")}
                        style={{ width: `${budgetPct}%` }}
                      />
                    </div>
                  ) : null}
                  {costCap > 0 ? (
                    <div id={`${id}-telemetry-cost-budget`} className="mb-2">
                      <div className="mb-1 flex items-center justify-between text-[11px]">
                        <span className="text-zinc-400">Cost budget</span>
                        <span className="font-medium tabular-nums text-zinc-200">
                          {cost !== null ? formatCost(cost) : "$0.00"} / ${costCap.toFixed(2)} ({costPct}%)
                        </span>
                      </div>
                      <div className="h-1.5 overflow-hidden rounded-full bg-zinc-800">
                        <div
                          className={cn("h-full rounded-full transition-[width]", costPct >= 95 ? "bg-red-500" : costPct >= 85 ? "bg-amber-400" : "bg-emerald-500")}
                          style={{ width: `${costPct}%` }}
                        />
                      </div>
                    </div>
                  ) : null}
                  <div className="grid grid-cols-3 gap-2 text-[11px]">
                    <div className="rounded bg-zinc-950/70 px-2 py-1 ring-1 ring-zinc-800/80">
                      <div className="text-[10px] text-zinc-500">Input</div>
                      <div className="font-medium tabular-nums text-zinc-200">{run.tokensIn.toLocaleString()}</div>
                    </div>
                    <div className="rounded bg-zinc-950/70 px-2 py-1 ring-1 ring-zinc-800/80">
                      <div className="text-[10px] text-zinc-500">Output</div>
                      <div className="font-medium tabular-nums text-zinc-200">{run.tokensOut.toLocaleString()}</div>
                    </div>
                    <div className="rounded bg-zinc-950/70 px-2 py-1 ring-1 ring-zinc-800/80">
                      <div className="text-[10px] text-zinc-500">Est. cost</div>
                      <div className={cn("font-medium tabular-nums", cost !== null ? "text-emerald-400" : "text-zinc-500")}>
                        {cost !== null ? formatCost(cost) : "—"}
                      </div>
                    </div>
                  </div>
                </div>

                {access ? (
                  <div id={`${id}-telemetry-permissions`} className="rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
                    <div className="mb-1 flex items-center justify-between text-[11px]">
                      <span className="text-zinc-400">Active permissions</span>
                      <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] uppercase tracking-wide text-zinc-300">
                        {run.autonomy}
                      </span>
                    </div>
                    <div className="text-xs text-zinc-200">{accessSummary(access)}</div>
                    <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[10px]">
                      <span
                        className={cn(
                          "inline-flex items-center gap-1 rounded px-1.5 py-0.5 ring-1",
                          access.passwordAutofill
                            ? "bg-amber-950/50 text-amber-200 ring-amber-800/60"
                            : "bg-zinc-950 text-zinc-500 ring-zinc-800",
                        )}
                      >
                        {access.passwordAutofill ? <CheckCircle2 className="size-3" aria-hidden /> : null}
                        Password autofill: {access.passwordAutofill ? "On" : "Off"}
                      </span>
                      {run.allowedRisks?.length ? (
                        <span className="rounded bg-zinc-950 px-1.5 py-0.5 text-zinc-400 ring-1 ring-zinc-800">
                          Allowed risks: {run.allowedRisks.join(", ")}
                        </span>
                      ) : null}
                    </div>
                  </div>
                ) : null}
              </>
            ) : (
              <p id={`${id}-telemetry-empty`} className="rounded-md bg-zinc-900/50 px-3 py-3 text-xs text-zinc-500 ring-1 ring-zinc-800/70">
                Select or start a run to inspect live telemetry.
              </p>
            )}

            <div id={`${id}-telemetry-audit`} className="flex flex-col gap-1.5 rounded-md bg-zinc-900/70 p-2.5 ring-1 ring-zinc-800">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <Activity className="size-3.5 text-sky-400" aria-hidden />
                  <span className="text-xs font-medium text-zinc-200">Live Audit Feed</span>
                  {auditEntries.length > 0 ? (
                    <span className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400">
                      {auditEntries.length}
                    </span>
                  ) : null}
                </div>
                <IconButton
                  id={`${id}-telemetry-audit-refresh`}
                  label="Refresh audit log"
                  className="size-6 text-zinc-400 hover:text-zinc-200"
                  disabled={auditLoading}
                  onClick={() => void refreshAuditLog()}
                >
                  <RefreshCw className={cn("size-3", auditLoading && "animate-spin")} aria-hidden />
                </IconButton>
              </div>
              {auditEntries.length > 0 ? (
                <ul id={`${id}-telemetry-audit-list`} className="flex flex-col gap-1 p-0.5">
                  {auditEntries.map((entry, idx) => (
                    <li
                      id={`${id}-audit-${idx}`}
                      key={entry.imageId ?? `${entry.at}-${entry.action}-${idx}`}
                      className={cn(
                        "relative flex shrink-0 flex-col gap-0.5 rounded bg-zinc-950/70 px-2 py-1.5 text-[11px] ring-1 ring-zinc-800/80",
                        entry.imageId && "hover:bg-zinc-800 focus-within:ring-sky-400",
                      )}
                    >
                      <div className="flex items-center gap-1.5">
                        <span className="shrink-0 font-mono text-[10px] tabular-nums text-zinc-500">
                          {formatClock(entry.at)}
                        </span>
                        <span className="shrink-0 rounded bg-zinc-900 px-1 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-800">
                          {entry.source}
                        </span>
                        <span className={cn("shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ring-1", auditPillTone(entry.action, entry.detail))}>
                          {entry.action}
                        </span>
                        {entry.url ? (
                          <span className="min-w-0 flex-1 truncate text-right text-[10px] text-zinc-500" title={entry.url}>
                            {hostOf(entry.url)}
                          </span>
                        ) : null}
                        {entry.imageId ? (
                          <button
                            id={`${id}-audit-${idx}-view`}
                            type="button"
                            aria-haspopup="dialog"
                            aria-label={`View ${entry.action} screenshot at ${formatClock(entry.at)}`}
                            title="View what the agent saw"
                            className="ml-auto inline-flex shrink-0 cursor-pointer items-center gap-1 text-[10px] font-medium text-sky-300 outline-none after:absolute after:inset-0"
                            onClick={() => setAuditImage(entry)}
                          >
                            <ImageIcon id={`${id}-audit-${idx}-icon`} className="size-3" aria-hidden />
                            View
                          </button>
                        ) : null}
                      </div>
                      {entry.detail ? (
                        <div className="line-clamp-2 text-[10px] text-zinc-300">{entry.detail}</div>
                      ) : null}
                    </li>
                  ))}
                </ul>
              ) : (
                <p id={`${id}-telemetry-audit-empty`} className="text-[11px] text-zinc-500">
                  No automation audit events recorded yet.
                </p>
              )}
              {auditImage?.imageId && (
                <AgentAuditImage
                  id={`${id}-audit-image`}
                  key={auditImage.imageId}
                  entry={auditImage}
                  onClose={() => setAuditImage(null)}
                />
              )}
            </div>
          </div>
        ) : null}
      </div>

      {!onPromotePlaybook && promoteOpen && run ? (
        <AgentPlaybookModal
          id={`${id}-playbook-modal`}
          open={promoteOpen}
          runId={run.id}
          tabId={activeTabId ?? run.tabId ?? null}
          onClose={() => setPromoteOpen(false)}
          onNotice={onNotice}
        />
      ) : null}

      {run ? (
        <AgentScheduleDialog
          id={`${id}-schedule-dialog`}
          open={scheduleOpen}
          runId={run.id}
          runGoal={run.goal}
          onClose={() => setScheduleOpen(false)}
          onNotice={onNotice}
        />
      ) : null}

      {exportSource ? (
        <AgentPlaybookExportModal
          id={`${id}-playbook-export-modal`}
          open
          source={exportSource}
          onClose={() => setExportSource(null)}
          onNotice={onNotice}
        />
      ) : null}

      <AgentPlaybookImportModal
        id={`${id}-playbook-import-modal`}
        open={importOpen}
        onClose={() => setImportOpen(false)}
        onNotice={onNotice}
      />
    </section>
  );
}
