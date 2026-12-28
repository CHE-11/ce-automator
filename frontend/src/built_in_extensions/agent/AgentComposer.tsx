import { useCallback, useEffect, useRef, useState, type DragEvent, type KeyboardEvent, type ClipboardEvent } from "react";
import {
  AppWindow,
  AtSign,
  BookOpen,
  Bug,
  Columns2,
  Crosshair,
  Database,
  FileText,
  Paperclip,
  Plus,
  SendHorizontal,
  Slash,
  Table2,
  Terminal,
  Workflow,
  X,
} from "lucide-react";
import type {
  AgentAccess,
  AgentAttachment,
  DesktopProgramRef,
  AgentPickedTarget,
  DatasetInfo,
  Flow,
  TabInfo,
} from "@type/browser";
import { FavIcon } from "@/components/FavIcon";
import { IconButton } from "@/components/IconButton";
import { agentWindowName } from "@/lib/agent-tabs";
import { commandMatches, type AgentCommand, type ComposerMode } from "@/lib/agent-commands";
import {
  agentCaptureDiagnostics,
  automationsSnapshot,
  getDataset,
  listDesktopPrograms,
  onAutomationsChanged,
  pickAgentFiles,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";
import { useDismiss } from "@/lib/use-dismiss";
import { inputClassName } from "./agent-styles";

/** Unsent text per run, kept while the panel is open. */
const drafts = new Map<string, string>();

const PROMPT_LIBRARY_KEY = "ce-agent-prompt-library";

const PLACEHOLDERS: Record<ComposerMode, string> = {
  start: "What should the agent do? @ adds a tab, / shows commands",
  reply: "Tell the agent something…",
  followup: "Ask a follow-up…",
};

const MAX_ATTACHMENTS = 6;
const IMAGE_EXT = /\.(png|jpe?g|webp|gif)$/i;
const TEXT_EXT = /\.(txt|md|json|csv|log|html?|css|jsx?|tsx?)$/i;

type PromptStarter = {
  id: string;
  title: string;
  prompt: string;
};

const BUILTIN_PROMPTS: PromptStarter[] = [
  { id: "starter-summarize", title: "Summarize this page", prompt: "/summarize" },
  { id: "starter-extract", title: "Extract table or list", prompt: "/extract " },
  { id: "starter-plan", title: "Plan & execute task", prompt: "/plan " },
  { id: "starter-flow", title: "Run a saved flow", prompt: "/flow " },
];

type Props = {
  mode: ComposerMode;
  draftKey: string;
  disabled?: boolean;
  /** When false, image paste/attach is blocked (text files still ok). */
  allowImages?: boolean;
  /** Tabs that `@` can point the agent at. */
  tabs?: TabInfo[];
  /** Earlier tasks, newest first, for the up arrow. */
  history?: string[];
  onSubmit: (
    text: string,
    contextTabs: number[],
    attachments: AgentAttachment[],
    pinnedTargets?: AgentPickedTarget[],
    programs?: DesktopProgramRef[],
  ) => void;
  /** Populates and focuses the textarea when `key` changes. */
  prefill?: { text: string; key: number } | null;
  access?: AgentAccess;
  /** Desktop use is allowed in Settings and turned on for this task. */
  canMentionPrograms?: boolean;
  onOpenPrompt?: (prompt: string) => void;
  /** Opens the multi-model arena, seeded with the current draft text. */
  onOpenArena?: (draftText: string) => void;
  activeTabId?: number | null;
  pickMentionedTab?: boolean;
  onPickTarget?: (tabId: number, mode: "element" | "list") => Promise<AgentPickedTarget | null>;
  onFlashTarget?: (tabId: number, target: AgentPickedTarget) => void;
  /** Clears the shown chat and focuses this input. */
  onNewTask?: () => void;
};

type Mention =
  | { kind: "tab"; id: number; token: string }
  | { kind: "program"; id: string; token: string; program: DesktopProgramRef };

type MentionItem =
  | { kind: "console"; id: "console" }
  | { kind: "category"; id: "dataset" | "tab" | "program"; prefix: string; label: string; hint: string }
  | { kind: "tab"; id: string; tab: TabInfo }
  | { kind: "program"; id: string; program: DesktopProgramRef }
  | { kind: "dataset"; id: string; dataset: DatasetInfo };

type TargetChoice = {
  mode: "element" | "list";
  label: string;
  hint: string;
};

const TARGET_CHOICES: TargetChoice[] = [
  { mode: "element", label: "Pick element on page", hint: "Click a button, input, or card to pin its selector." },
  { mode: "list", label: "Pick list/table on page", hint: "Click repeating rows or a table to extract or target." },
];

type Menu =
  | { kind: "command"; items: AgentCommand[] }
  | { kind: "flow"; items: Flow[] }
  | { kind: "mention"; items: MentionItem[]; at: number; caret: number }
  | { kind: "target"; items: TargetChoice[]; hashAt: number; caret: number };

function loadPromptLibrary(): PromptStarter[] {
  try {
    const raw = localStorage.getItem(PROMPT_LIBRARY_KEY);
    if (!raw) {
      return [];
    }
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) {
      return [];
    }
    const items: PromptStarter[] = [];
    for (let i = 0; i < parsed.length; i += 1) {
      const entry = parsed[i];
      if (typeof entry === "string") {
        const trimmed = entry.trim();
        if (trimmed) {
          items.push({ id: `saved-${i}`, title: trimmed.slice(0, 48), prompt: trimmed });
        }
        continue;
      }
      if (entry && typeof entry === "object") {
        const record = entry as Record<string, unknown>;
        const prompt = typeof record.prompt === "string" ? record.prompt : typeof record.text === "string" ? record.text : "";
        if (!prompt.trim()) {
          continue;
        }
        const title =
          (typeof record.title === "string" && record.title.trim()) ||
          (typeof record.name === "string" && record.name.trim()) ||
          (typeof record.label === "string" && record.label.trim()) ||
          prompt.trim().slice(0, 48);
        const id = typeof record.id === "string" && record.id ? record.id : `saved-${i}`;
        items.push({ id, title, prompt });
      }
    }
    return items;
  } catch {
    return [];
  }
}

function removeMentionToken(source: string, token: string) {
  const index = source.indexOf(token);
  if (index < 0) {
    return source;
  }
  const before = source.slice(0, index);
  const after = source.slice(index + token.length);
  if (before.endsWith(" ") && after.startsWith(" ")) {
    return `${before}${after.slice(1)}`;
  }
  if (!before && after.startsWith(" ")) {
    return after.slice(1);
  }
  return `${before}${after}`;
}

function mentionToken(tab: TabInfo) {
  const title = (tab.title || tab.url).replace(/\s+/g, " ").trim().slice(0, 40);
  return `@${title}`;
}

function programLabel(program: DesktopProgramRef) {
  const name = program.name.trim() || program.exe.replace(/\.exe$/i, "");
  return name.replace(/\s+/g, " ").trim();
}

function programToken(program: DesktopProgramRef) {
  return `@${programLabel(program).slice(0, 40)}`;
}

function programDomId(exe: string) {
  return exe.toLowerCase().replace(/[^a-z0-9]+/g, "-") || "program";
}

function programMatches(program: DesktopProgramRef, needle: string) {
  if (!needle) {
    return true;
  }
  const name = programLabel(program).toLowerCase();
  const exe = program.exe.toLowerCase();
  return name.includes(needle) || exe.includes(needle) || exe.replace(/\.exe$/, "").includes(needle);
}

function isTerminalProgram(exe: string) {
  const lower = exe.toLowerCase();
  return lower === "cmd.exe" || lower === "powershell.exe" || lower === "pwsh.exe";
}

function safeSlug(name: string, fallback: string) {
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 40);
  return slug || fallback;
}

function findMenu(
  text: string,
  caret: number,
  mode: ComposerMode,
  tabs: TabInfo[],
  flows: Flow[] | null,
  canPickTarget: boolean,
  hasActiveTab: boolean,
  datasets: DatasetInfo[] | null,
  mentions: Mention[],
  programs: DesktopProgramRef[],
): Menu | null {
  if (mode !== "reply") {
    const flowMatch = /^\/flow(?:\s+([^\n]*))?$/i.exec(text);
    if (flowMatch && flows && flows.length > 0) {
      const needle = (flowMatch[1] ?? "").trim().toLowerCase();
      const items = flows
        .filter((flow) => !needle || flow.name.toLowerCase().includes(needle) || flow.description.toLowerCase().includes(needle))
        .slice(0, 8);
      if (items.length > 0) {
        return { kind: "flow", items };
      }
    }
  }
  const commands = commandMatches(text, mode);
  if (commands.length > 0) {
    return { kind: "command", items: commands };
  }
  const before = text.slice(0, caret);
  if (canPickTarget) {
    const hashAt = before.lastIndexOf("#");
    if (hashAt >= 0 && (hashAt === 0 || /\s/.test(before[hashAt - 1]))) {
      const query = before.slice(hashAt + 1);
      if (!/\s|\n/.test(query) && query.length <= 24) {
        const needle = query.toLowerCase();
        const items = TARGET_CHOICES.filter(
          (choice) => !needle || choice.label.toLowerCase().includes(needle) || choice.mode.includes(needle),
        );
        if (items.length > 0) {
          return { kind: "target", items, hashAt, caret };
        }
      }
    }
  }
  const at = before.lastIndexOf("@");
  if (at < 0 || (at > 0 && !/\s/.test(before[at - 1]))) {
    return null;
  }
  if (mentions.some((mention) => before.slice(at).startsWith(`${mention.token} `))) {
    return null;
  }
  const query = before.slice(at + 1);
  if (/\s{2}|\n/.test(query) || query.length > 40) {
    return null;
  }
  const needle = query.toLowerCase();
  const datasetList = datasets ?? [];
  const items: MentionItem[] = [];

  if (needle === "dataset" || needle.startsWith("dataset:") || needle.startsWith("dataset ")) {
    const sub = needle.replace(/^dataset[:\s]*/, "").trim();
    for (const ds of datasetList) {
      if (!sub || ds.name.toLowerCase().includes(sub) || ds.source.toLowerCase().includes(sub)) {
        items.push({ kind: "dataset", id: ds.id, dataset: ds });
      }
    }
    return items.length > 0 ? { kind: "mention", items: items.slice(0, 8), at, caret } : null;
  }

  if (needle.startsWith("tab:") || needle.startsWith("tab ")) {
    const sub = needle.replace(/^tab[:\s]*/, "").trim();
    for (const tab of tabs) {
      if (!sub || tab.title.toLowerCase().includes(sub) || tab.url.toLowerCase().includes(sub) || agentWindowName(tab).toLowerCase().includes(sub)) {
        items.push({ kind: "tab", id: String(tab.id), tab });
      }
    }
    return items.length > 0 ? { kind: "mention", items, at, caret } : null;
  }

  if (programs.length > 0 && (needle === "program" || needle.startsWith("program:") || needle.startsWith("program "))) {
    const sub = needle.replace(/^program[:\s]*/, "").trim();
    for (const program of programs) {
      if (programMatches(program, sub)) {
        items.push({ kind: "program", id: program.exe.toLowerCase(), program });
      }
    }
    return items.length > 0 ? { kind: "mention", items: items.slice(0, 8), at, caret } : null;
  }

  if (hasActiveTab && (!needle || "console".includes(needle) || "diagnostics".includes(needle) || "errors".includes(needle))) {
    items.push({ kind: "console", id: "console" });
  }
  if (tabs.length && "tab".startsWith(needle)) {
    items.push({
      kind: "category",
      id: "tab",
      prefix: "@tab:",
      label: "tab",
      hint: "Browse open tabs by title, URL, or window",
    });
  }
  if (!needle || "dataset".startsWith(needle)) {
    items.push({
      kind: "category",
      id: "dataset",
      prefix: "@dataset:",
      label: "dataset",
      hint: datasetList.length > 0 ? `Attach one of ${datasetList.length} extracted datasets` : "Browse datasets",
    });
  }
  if (programs.length > 0 && (!needle || "program".startsWith(needle))) {
    items.push({
      kind: "category",
      id: "program",
      prefix: "@program:",
      label: "program",
      hint: "Any program. A mention allows one that Permissions has off or hidden",
    });
  }
  if (needle) {
    for (const program of programs) {
      if (programMatches(program, needle)) {
        items.push({ kind: "program", id: program.exe.toLowerCase(), program });
      }
    }
  }
  for (const tab of tabs) {
    if (!needle || tab.title.toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle) || agentWindowName(tab).toLowerCase().includes(needle)) {
      items.push({ kind: "tab", id: String(tab.id), tab });
      if (items.length >= 9) {
        break;
      }
    }
  }
  if (needle) {
    for (const ds of datasetList) {
      if (ds.name.toLowerCase().includes(needle)) {
        items.push({ kind: "dataset", id: ds.id, dataset: ds });
      }
    }
  }
  return items.length > 0 ? { kind: "mention", items: items.slice(0, 10), at, caret } : null;
}

function stamp() {
  return `att-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function stripDataUrl(dataUrl: string) {
  const comma = dataUrl.indexOf(",");
  return comma >= 0 ? dataUrl.slice(comma + 1) : dataUrl;
}

function isImageFile(file: File) {
  return file.type.startsWith("image/") || IMAGE_EXT.test(file.name);
}

function isTextFile(file: File) {
  return file.type.startsWith("text/") || file.type === "application/json" || TEXT_EXT.test(file.name);
}

async function fileToAttachment(file: File): Promise<AgentAttachment | null> {
  if (isImageFile(file)) {
    const dataUrl = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result ?? ""));
      reader.onerror = () => reject(new Error("Could not read that image."));
      reader.readAsDataURL(file);
    });
    return {
      id: stamp(),
      kind: "image",
      name: file.name || "image.png",
      mediaType: file.type || "image/png",
      data: stripDataUrl(dataUrl),
    };
  }
  if (isTextFile(file)) {
    const text = await file.text();
    return {
      id: stamp(),
      kind: "text",
      name: file.name || "file.txt",
      mediaType: file.type || "text/plain",
      data: text,
    };
  }
  return null;
}

function previewSrc(attachment: AgentAttachment) {
  if (attachment.kind !== "image") {
    return null;
  }
  if (attachment.data.startsWith("data:")) {
    return attachment.data;
  }
  return `data:${attachment.mediaType || "image/png"};base64,${attachment.data}`;
}

export function AgentComposer({
  mode,
  draftKey,
  disabled,
  allowImages = true,
  tabs = [],
  history = [],
  onSubmit,
  prefill = null,
  access,
  canMentionPrograms = false,
  onOpenPrompt,
  onOpenArena,
  activeTabId = null,
  pickMentionedTab = false,
  onPickTarget,
  onFlashTarget,
  onNewTask,
}: Props) {
  const input = useRef<HTMLTextAreaElement | null>(null);
  const resizeOrigin = useRef<{ y: number; height: number } | null>(null);
  const [inputHeight, setInputHeight] = useState<number>();

  function resizeInput(height: number) {
    setInputHeight(Math.max(80, Math.min(height, window.innerHeight * 0.5)));
  }
  const fileInput = useRef<HTMLInputElement | null>(null);
  const promptMenuRoot = useRef<HTMLDivElement | null>(null);
  const targetMenuRoot = useRef<HTMLDivElement | null>(null);
  const lastPrefillKey = useRef<number | null>(null);
  const automationsFetching = useRef(false);
  const [text, setTextState] = useState(() => drafts.get(draftKey) ?? "");
  const [attachments, setAttachments] = useState<AgentAttachment[]>([]);
  const [pinnedTargets, setPinnedTargets] = useState<(AgentPickedTarget & { sourceTabId: number })[]>([]);
  const [pickingMode, setPickingMode] = useState<"element" | "list" | null>(null);
  const [capturingDiagnostics, setCapturingDiagnostics] = useState(false);
  const [targetMenuOpen, setTargetMenuOpen] = useState(false);
  const [attachNote, setAttachNote] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const [caret, setCaret] = useState(0);
  const [mentions, setMentions] = useState<Mention[]>([]);
  const [highlight, setHighlight] = useState(0);
  const [menuClosed, setMenuClosed] = useState(false);
  const [recall, setRecall] = useState(-1);
  const [flows, setFlows] = useState<Flow[] | null>(null);
  const [datasets, setDatasets] = useState<DatasetInfo[] | null>(null);
  const [promptMenuOpen, setPromptMenuOpen] = useState(false);
  const [savedPrompts, setSavedPrompts] = useState<PromptStarter[]>(() => loadPromptLibrary());
  const closePromptMenu = useCallback(() => setPromptMenuOpen(false), []);
  const closeTargetMenu = useCallback(() => setTargetMenuOpen(false), []);
  useDismiss(promptMenuRoot, promptMenuOpen, closePromptMenu);
  useDismiss(targetMenuRoot, targetMenuOpen, closeTargetMenu);

  const mentionedTabs = mentions.flatMap((mention) =>
    mention.kind === "tab" && text.includes(mention.token) ? [mention.id] : [],
  );
  const resolvedTabId = pickMentionedTab ? mentionedTabs[0] ?? activeTabId : activeTabId;
  const missingMention = pickMentionedTab && mentionedTabs.some((id) => !tabs.some((tab) => tab.id === id));
  const canPickTarget = !!onPickTarget && !disabled;
  const [programCatalog, setProgramCatalog] = useState<DesktopProgramRef[] | null>(null);
  useEffect(() => {
    if (!canMentionPrograms) {
      setProgramCatalog(null);
      return;
    }
    let live = true;
    void listDesktopPrograms()
      .then((programs) => {
        if (live) {
          setProgramCatalog(programs);
        }
      })
      .catch(() => {
        if (live) {
          setProgramCatalog([]);
        }
      });
    return () => {
      live = false;
    };
  }, [canMentionPrograms]);
  const programMentions = canMentionPrograms
    ? [...(programCatalog ?? access?.allowedPrograms ?? [])]
        .filter((program) => program.exe && program.path)
        .sort((left, right) => Number(!!right.hidden) - Number(!!left.hidden) || programLabel(left).localeCompare(programLabel(right)))
    : [];
  const permittedPrograms = new Set((access?.allowedPrograms ?? []).map((program) => program.exe.toLowerCase()));
  const menu =
    menuClosed || disabled
      ? null
      : findMenu(
          text,
          caret,
          mode,
          tabs,
          flows,
          canPickTarget,
          resolvedTabId !== null,
          datasets,
          mentions,
          programMentions,
        );
  const menuSize = menu?.items.length ?? 0;
  const active = menuSize > 0 ? Math.min(highlight, menuSize - 1) : 0;
  const hasImages = attachments.some((item) => item.kind === "image");
  const activeMentions = mentions.filter((mention) => text.includes(mention.token));

  const setText = useCallback(
    (value: string) => {
      setTextState(value);
      drafts.set(draftKey, value);
    },
    [draftKey],
  );

  const focusAt = useCallback((position: number) => {
    window.requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(position, position);
      setCaret(position);
    });
  }, []);

  useEffect(() => {
    if (!prefill || prefill.key === lastPrefillKey.current) {
      return;
    }
    lastPrefillKey.current = prefill.key;
    setText(prefill.text);
    setMenuClosed(false);
    setHighlight(0);
    setRecall(-1);
    focusAt(prefill.text.length);
  }, [prefill, setText, focusAt]);

  const wantsAutomations = (mode !== "reply" && text.startsWith("/")) || text.includes("@");
  useEffect(() => {
    if (!wantsAutomations || (flows !== null && datasets !== null) || automationsFetching.current) {
      return;
    }
    automationsFetching.current = true;
    let live = true;
    void automationsSnapshot()
      .then((snapshot) => {
        if (live) {
          setFlows(snapshot.flows);
          setDatasets(snapshot.datasets);
        }
      })
      .catch(() => {
        if (live) {
          setFlows([]);
          setDatasets([]);
        }
      })
      .finally(() => {
        automationsFetching.current = false;
      });
    return () => {
      live = false;
    };
  }, [wantsAutomations, flows, datasets]);

  const hasAutomationsLoaded = flows !== null || datasets !== null;
  useEffect(() => {
    if (!hasAutomationsLoaded) {
      return;
    }
    let unlisten: (() => void) | undefined;
    void onAutomationsChanged((snapshot) => {
      setFlows(snapshot.flows);
      setDatasets(snapshot.datasets);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [hasAutomationsLoaded]);


  const upsertAttachment = useCallback((item: AgentAttachment) => {
    setAttachments((previous) => {
      const existingIndex = previous.findIndex((entry) => entry.name === item.name);
      if (existingIndex >= 0) {
        const next = [...previous];
        next[existingIndex] = item;
        return next;
      }
      if (previous.length >= MAX_ATTACHMENTS) {
        setAttachNote(`Attach at most ${MAX_ATTACHMENTS} files.`);
        return previous;
      }
      return [...previous, item];
    });
  }, []);

  const attachDiagnostics = async () => {
    if (disabled || capturingDiagnostics) {
      return;
    }
    if (resolvedTabId === null) {
      setAttachNote("No active tab to capture diagnostics from.");
      return;
    }
    setAttachNote(null);
    setCapturingDiagnostics(true);
    try {
      const diag = await agentCaptureDiagnostics(resolvedTabId);
      upsertAttachment({
        id: stamp(),
        kind: "text",
        name: "console-diagnostics.json",
        mediaType: "application/json",
        data: JSON.stringify(diag, null, 2),
      });
    } catch (reason: unknown) {
      setAttachNote(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setCapturingDiagnostics(false);
    }
  };


  const attachDataset = async (dataset: DatasetInfo) => {
    setAttachNote(null);
    try {
      const full = await getDataset(dataset.id);
      upsertAttachment({
        id: stamp(),
        kind: "text",
        name: `dataset-${safeSlug(full.name || dataset.name, "dataset")}.json`,
        mediaType: "application/json",
        data: JSON.stringify(full, null, 2),
      });
    } catch (reason: unknown) {
      setAttachNote(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const addAttachments = async (files: FileList | File[]) => {
    const list = Array.from(files);
    if (list.length === 0) {
      return;
    }
    setAttachNote(null);
    const next = [...attachments];
    for (const file of list) {
      if (next.length >= MAX_ATTACHMENTS) {
        setAttachNote(`Attach at most ${MAX_ATTACHMENTS} files.`);
        break;
      }
      if (isImageFile(file) && !allowImages) {
        setAttachNote("This model may not accept images. Pick a vision model, or attach a text file.");
        continue;
      }
      try {
        const item = await fileToAttachment(file);
        if (!item) {
          setAttachNote(`Unsupported file: ${file.name || "attachment"}`);
          continue;
        }
        next.push(item);
      } catch (reason: unknown) {
        setAttachNote(String(reason));
      }
    }
    setAttachments(next);
  };

  const pickFiles = async () => {
    if (disabled) {
      return;
    }
    setAttachNote(null);
    try {
      const picked = await pickAgentFiles();
      if (picked.length === 0) {
        return;
      }
      const next = [...attachments];
      for (const item of picked) {
        if (next.length >= MAX_ATTACHMENTS) {
          setAttachNote(`Attach at most ${MAX_ATTACHMENTS} files.`);
          break;
        }
        if (item.kind === "image" && !allowImages) {
          setAttachNote("This model may not accept images. Pick a vision model, or attach a text file.");
          continue;
        }
        next.push(item);
      }
      setAttachments(next);
    } catch (reason: unknown) {
      setAttachNote(String(reason));
    }
  };

  const triggerTargetPick = async (pickMode: "element" | "list") => {
    if (!onPickTarget || disabled || pickingMode) {
      return;
    }
    setTargetMenuOpen(false);
    if (resolvedTabId == null || missingMention) {
      setAttachNote("Choose an open page with @ or Permissions before picking a target.");
      return;
    }
    setAttachNote(null);
    setPickingMode(pickMode);
    try {
      const picked = await onPickTarget(resolvedTabId, pickMode);
      if (picked) {
        setPinnedTargets((previous) => [...previous.filter((entry) => entry.id !== picked.id), { ...picked, sourceTabId: resolvedTabId }]);
      }
    } catch (reason: unknown) {
      setAttachNote(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setPickingMode(null);
      input.current?.focus({ preventScroll: true });
    }
  };

  const send = () => {
    const value = text.trim();
    if ((!value && attachments.length === 0 && pinnedTargets.length === 0) || disabled) {
      return;
    }
    if (hasImages && !allowImages) {
      setAttachNote("Remove images or pick a vision model before sending.");
      return;
    }
    if (missingMention || pinnedTargets.some((target) => target.sourceTabId !== resolvedTabId)) {
      setAttachNote("The selected tab changed. Remove unavailable mentions or pick the target again.");
      return;
    }
    const mentionedPrograms = mentions.flatMap((mention) =>
      mention.kind === "program" && value.includes(mention.token) ? [mention.program] : [],
    );
    onSubmit(value, [...new Set(mentionedTabs)], attachments, pinnedTargets.map(({ sourceTabId, ...target }) => target), mentionedPrograms);
    setText("");
    setAttachments([]);
    setPinnedTargets([]);
    setAttachNote(null);
    setMentions([]);
    setRecall(-1);
  };

  const pick = (index: number) => {
    if (!menu) {
      return;
    }
    if (menu.kind === "command") {
      const command = menu.items[index];
      const next = `/${command.name} `;
      setText(next);
      setMenuClosed(false);
      setHighlight(0);
      focusAt(next.length);
      return;
    }
    if (menu.kind === "flow") {
      const flow = menu.items[index];
      const next = `/flow ${flow.name}`;
      setText(next);
      setMenuClosed(true);
      focusAt(next.length);
      return;
    }
    if (menu.kind === "target") {
      const choice = menu.items[index];
      const next = `${text.slice(0, menu.hashAt)}${text.slice(menu.caret)}`;
      setText(next);
      setMenuClosed(true);
      focusAt(menu.hashAt);
      void triggerTargetPick(choice.mode);
      return;
    }
    const item = menu.items[index];
    if (item.kind === "console") {
      const next = `${text.slice(0, menu.at)}${text.slice(menu.caret)}`;
      setText(next);
      setMenuClosed(true);
      focusAt(menu.at);
      void attachDiagnostics();
      return;
    }
    if (item.kind === "category") {
      const next = `${text.slice(0, menu.at)}${item.prefix}${text.slice(menu.caret)}`;
      setText(next);
      setMenuClosed(false);
      setHighlight(0);
      focusAt(menu.at + item.prefix.length);
      return;
    }
    if (item.kind === "dataset") {
      const next = `${text.slice(0, menu.at)}${text.slice(menu.caret)}`;
      setText(next);
      setMenuClosed(true);
      focusAt(menu.at);
      void attachDataset(item.dataset);
      return;
    }
    if (item.kind === "program") {
      const token = programToken(item.program);
      const next = `${text.slice(0, menu.at)}${token} ${text.slice(menu.caret)}`;
      setText(next);
      setMentions((previous) => [
        ...previous.filter((mention) => !(mention.kind === "program" && mention.id === item.id)),
        { kind: "program", id: item.id, token, program: item.program },
      ]);
      focusAt(menu.at + token.length + 1);
      return;
    }
    const tab = item.tab;
    const name = mentionToken(tab);
    const token = tabs.some((other) => other.id !== tab.id && mentionToken(other) === name)
      ? `${name} [${agentWindowName(tab)}, tab ${tab.id}]`
      : name;
    const next = `${text.slice(0, menu.at)}${token} ${text.slice(menu.caret)}`;
    setText(next);
    setMentions((previous) => [
      ...previous.filter((mention) => !(mention.kind === "tab" && mention.id === tab.id)),
      { kind: "tab", id: tab.id, token },
    ]);
    focusAt(menu.at + token.length + 1);
  };

  const removeMention = (mention: Mention) => {
    setMentions((previous) => previous.filter((entry) => entry.kind !== mention.kind || entry.id !== mention.id));
    const next = removeMentionToken(text, mention.token);
    setText(next);
    focusAt(next.length);
  };

  const applyPromptStarter = (prompt: string) => {
    setPromptMenuOpen(false);
    setText(prompt);
    setMenuClosed(false);
    setHighlight(0);
    setRecall(-1);
    focusAt(prompt.length);
    onOpenPrompt?.(prompt);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (menu && menuSize > 0) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        setHighlight((active + (event.key === "ArrowDown" ? 1 : menuSize - 1)) % menuSize);
        return;
      }
      if (event.key === "Enter" || event.key === "Tab") {
        event.preventDefault();
        pick(active);
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setMenuClosed(true);
        return;
      }
    }
    if ((event.key === "ArrowUp" || event.key === "ArrowDown") && history.length > 0 && (!text || (recall >= 0 && text === history[recall]))) {
      event.preventDefault();
      const next = event.key === "ArrowUp" ? Math.min(history.length - 1, recall + 1) : recall - 1;
      setRecall(next);
      setText(next >= 0 ? history[next] : "");
      return;
    }
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      send();
    }
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = event.clipboardData?.files;
    const items = event.clipboardData?.items;
    const imageFiles: File[] = [];
    if (files && files.length > 0) {
      for (const file of Array.from(files)) {
        if (isImageFile(file) || isTextFile(file)) {
          imageFiles.push(file);
        }
      }
    } else if (items) {
      for (const item of Array.from(items)) {
        if (item.kind === "file") {
          const file = item.getAsFile();
          if (file && (isImageFile(file) || isTextFile(file))) {
            imageFiles.push(file);
          }
        }
      }
    }
    if (imageFiles.length === 0) {
      return;
    }
    event.preventDefault();
    void addAttachments(imageFiles);
  };

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setDragging(false);
    if (disabled) {
      return;
    }
    void addAttachments(event.dataTransfer.files);
  };

  return (
    <div id="agent-composer" className="flex flex-col gap-1.5">
      {attachments.length > 0 ? (
        <div id="agent-composer-chips" className="flex flex-wrap gap-1.5">
          {attachments.map((item) => {
            const src = previewSrc(item);
            return (
              <div
                id={`agent-composer-chip-${item.id}`}
                key={item.id}
                className="flex max-w-full items-center gap-1.5 rounded-md bg-zinc-900 px-1.5 py-1 ring-1 ring-zinc-700"
              >
                {src ? (
                  <img id={`agent-composer-chip-${item.id}-thumb`} src={src} alt="" className="size-8 rounded object-cover" />
                ) : (
                  <FileText id={`agent-composer-chip-${item.id}-icon`} className="size-3.5 shrink-0 text-zinc-400" aria-hidden />
                )}
                <span id={`agent-composer-chip-${item.id}-name`} className="max-w-36 truncate text-[11px] text-zinc-300">
                  {item.name}
                </span>
                <button
                  id={`agent-composer-chip-${item.id}-remove`}
                  type="button"
                  className="flex size-5 items-center justify-center rounded text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                  aria-label={`Remove ${item.name}`}
                  onClick={() => setAttachments((previous) => previous.filter((entry) => entry.id !== item.id))}
                >
                  <X id={`agent-composer-chip-${item.id}-remove-icon`} className="size-3" aria-hidden />
                </button>
              </div>
            );
          })}
        </div>
      ) : null}
      {activeMentions.length > 0 ? (
        <div id="agent-composer-mentions" className="flex flex-wrap items-center gap-1 text-[10px] text-zinc-400">
          <span className="flex items-center gap-1 text-zinc-500">
            <AtSign id="agent-composer-mentions-icon" className="size-3" aria-hidden />
            {activeMentions.every((mention) => mention.kind === "program")
              ? "Programs:"
              : activeMentions.every((mention) => mention.kind === "tab")
                ? "Context tabs:"
                : "Context:"}
          </span>
          {activeMentions.map((mention) => {
            const tab = mention.kind === "tab" ? tabs.find((item) => item.id === mention.id) : undefined;
            const chipId =
              mention.kind === "program"
                ? `agent-composer-mention-program-${programDomId(mention.id)}`
                : `agent-composer-mention-tab-${mention.id}`;
            return (
              <span
                id={chipId}
                key={`${mention.kind}-${mention.id}`}
                className="inline-flex max-w-44 items-center gap-1 rounded-md bg-zinc-900 px-1.5 py-0.5 text-[11px] text-zinc-200 ring-1 ring-zinc-700"
              >
                {mention.kind === "program" ? (
                  isTerminalProgram(mention.id) ? (
                    <Terminal id={`${chipId}-icon`} className="size-3 shrink-0 text-amber-300" aria-hidden />
                  ) : (
                    <AppWindow id={`${chipId}-icon`} className="size-3 shrink-0 text-sky-400" aria-hidden />
                  )
                ) : tab ? (
                  <FavIcon id={`${chipId}-icon`} url={tab.url} src={tab.favicon} className="size-3 shrink-0" />
                ) : (
                  <AtSign id={`${chipId}-icon`} className="size-3 shrink-0 text-sky-400" aria-hidden />
                )}
                <span id={`${chipId}-label`} className="truncate">
                  {mention.token.slice(1)}
                </span>
                <button
                  id={`${chipId}-remove`}
                  type="button"
                  aria-label={`Remove ${mention.token.slice(1)}`}
                  className="flex size-3.5 shrink-0 items-center justify-center rounded text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                  onClick={() => removeMention(mention)}
                >
                  <X className="size-2.5" aria-hidden />
                </button>
              </span>
            );
          })}
        </div>
      ) : null}
      {pinnedTargets.length > 0 ? (
        <div id="agent-composer-targets" className="flex flex-wrap items-center gap-1.5">
          {pinnedTargets.map((target) => {
            const isList = target.mode === "list";
            const rowCount = target.previewRows?.length ?? 0;
            const canFlash = !!onFlashTarget && !!target.target;
            return (
              <div
                id={`agent-composer-target-${target.id}`}
                key={target.id}
                className="flex max-w-full items-center gap-1.5 rounded-md bg-zinc-900 px-1.5 py-1 ring-1 ring-sky-800/70"
              >
                <button
                  id={`agent-composer-target-${target.id}-flash`}
                  type="button"
                  disabled={!canFlash}
                  title={canFlash ? "Click to highlight element on page" : target.label}
                  className={cn(
                    "flex min-w-0 items-center gap-1.5 text-left",
                    canFlash && "cursor-pointer hover:text-sky-300",
                  )}
                  onClick={() => canFlash && onFlashTarget?.(target.sourceTabId, target)}
                >
                  {target.thumb ? (
                    <img
                      id={`agent-composer-target-${target.id}-thumb`}
                      src={target.thumb}
                      alt=""
                      className="size-7 shrink-0 rounded object-cover ring-1 ring-zinc-700"
                    />
                  ) : isList ? (
                    <Table2 id={`agent-composer-target-${target.id}-icon`} className="size-3.5 shrink-0 text-sky-400" aria-hidden />
                  ) : (
                    <Crosshair id={`agent-composer-target-${target.id}-icon`} className="size-3.5 shrink-0 text-sky-400" aria-hidden />
                  )}
                  <span className="min-w-0">
                    <span id={`agent-composer-target-${target.id}-label`} className="block max-w-44 truncate text-[11px] font-medium text-zinc-200">
                      #{target.label || (isList ? "list" : "target")}
                    </span>
                    {isList && rowCount > 0 ? (
                      <span className="block text-[10px] text-zinc-500">{rowCount} preview rows</span>
                    ) : null}
                  </span>
                </button>
                <button
                  id={`agent-composer-target-${target.id}-remove`}
                  type="button"
                  className="flex size-5 shrink-0 items-center justify-center rounded text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                  aria-label={`Remove target ${target.label}`}
                  onClick={() => setPinnedTargets((previous) => previous.filter((entry) => entry.id !== target.id))}
                >
                  <X id={`agent-composer-target-${target.id}-remove-icon`} className="size-3" aria-hidden />
                </button>
              </div>
            );
          })}
        </div>
      ) : null}
      {pickingMode ? (
        <div
          id="agent-composer-picking"
          role="status"
          className="flex items-center gap-2 rounded-md bg-sky-950/50 px-2.5 py-1.5 text-[11px] text-sky-200 ring-1 ring-sky-700/70 animate-pulse"
        >
          <Crosshair id="agent-composer-picking-icon" className="size-3.5 shrink-0 text-sky-400" aria-hidden />
          <span>
            {pickingMode === "list"
              ? "Click a repeating list or table on the active tab…"
              : "Click an element on the active tab to pin it…"}
          </span>
        </div>
      ) : null}
      {hasImages && !allowImages ? (
        <p id="agent-composer-vision-block" role="status" className="rounded-md bg-amber-950/40 px-2 py-1.5 text-[11px] text-amber-200 ring-1 ring-amber-900/60">
          Attached images need a vision model. Remove them or change the model.
        </p>
      ) : null}
      {attachNote ? (
        <p id="agent-composer-attach-note" role="status" className="text-[11px] text-amber-200">
          {attachNote}
        </p>
      ) : null}
      <div
        id="agent-composer-box"
        className={cn("relative", dragging && "rounded-md ring-1 ring-sky-600")}
        onDragEnter={(event) => {
          event.preventDefault();
          if (!disabled) {
            setDragging(true);
          }
        }}
        onDragOver={(event) => event.preventDefault()}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
      >
        {menu && menuSize > 0 ? (
          <ul
            id="agent-composer-menu"
            role="listbox"
            aria-label={
              menu.kind === "command"
                ? "Commands"
                : menu.kind === "flow"
                  ? "Saved flows"
                  : menu.kind === "target"
                    ? "Pick page target"
                    : "Context mentions"
            }
            className="absolute inset-x-0 bottom-full z-30 mb-1 max-h-56 overflow-y-auto rounded-md bg-zinc-900 p-1 shadow-xl ring-1 ring-zinc-700"
          >
            {menu.kind === "command"
              ? menu.items.map((command, index) => (
                  <li id={`agent-composer-menu-${command.name}`} key={command.name} role="option" aria-selected={index === active}>
                    <button
                      id={`agent-composer-menu-${command.name}-button`}
                      type="button"
                      className={cn("flex w-full items-start gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                      onMouseDown={(event) => event.preventDefault()}
                      onMouseEnter={() => setHighlight(index)}
                      onClick={() => pick(index)}
                    >
                      <Slash id={`agent-composer-menu-${command.name}-icon`} className="mt-0.5 size-3 shrink-0 text-sky-400" aria-hidden />
                      <span id={`agent-composer-menu-${command.name}-body`} className="min-w-0">
                        <span id={`agent-composer-menu-${command.name}-usage`} className="block font-mono text-[11px] text-zinc-100">
                          {command.usage}
                        </span>
                        <span id={`agent-composer-menu-${command.name}-hint`} className="block text-[11px] text-zinc-500">
                          {command.hint}
                        </span>
                      </span>
                    </button>
                  </li>
                ))
              : menu.kind === "flow"
                ? menu.items.map((flow, index) => (
                    <li id={`agent-composer-menu-flow-${flow.id}`} key={flow.id} role="option" aria-selected={index === active}>
                      <button
                        id={`agent-composer-menu-flow-${flow.id}-button`}
                        type="button"
                        className={cn("flex w-full items-start gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                        onMouseDown={(event) => event.preventDefault()}
                        onMouseEnter={() => setHighlight(index)}
                        onClick={() => pick(index)}
                      >
                        <Workflow id={`agent-composer-menu-flow-${flow.id}-icon`} className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                        <span id={`agent-composer-menu-flow-${flow.id}-body`} className="min-w-0 flex-1">
                          <span id={`agent-composer-menu-flow-${flow.id}-name`} className="flex items-center justify-between gap-2 text-xs text-zinc-100">
                            <span className="truncate font-medium">{flow.name}</span>
                            <span className="shrink-0 text-[10px] text-zinc-500">{flow.steps.length} steps</span>
                          </span>
                          {flow.description ? (
                            <span id={`agent-composer-menu-flow-${flow.id}-desc`} className="block truncate text-[11px] text-zinc-500">
                              {flow.description}
                            </span>
                          ) : null}
                        </span>
                      </button>
                    </li>
                  ))
                : menu.kind === "target"
                  ? menu.items.map((choice, index) => (
                      <li id={`agent-composer-menu-target-${choice.mode}`} key={choice.mode} role="option" aria-selected={index === active}>
                        <button
                          id={`agent-composer-menu-target-${choice.mode}-button`}
                          type="button"
                          className={cn("flex w-full items-start gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                          onMouseDown={(event) => event.preventDefault()}
                          onMouseEnter={() => setHighlight(index)}
                          onClick={() => pick(index)}
                        >
                          {choice.mode === "list" ? (
                            <Table2 id={`agent-composer-menu-target-${choice.mode}-icon`} className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                          ) : (
                            <Crosshair id={`agent-composer-menu-target-${choice.mode}-icon`} className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                          )}
                          <span className="min-w-0">
                            <span className="block text-xs font-medium text-zinc-100">{choice.label}</span>
                            <span className="block text-[11px] text-zinc-500">{choice.hint}</span>
                          </span>
                        </button>
                      </li>
                    ))
                  : menu.items.map((item, index) => {
                    if (item.kind === "console") {
                      return (
                        <li id="agent-composer-menu-console" key="console" role="option" aria-selected={index === active}>
                          <button
                            id="agent-composer-menu-console-button"
                            type="button"
                            className={cn("flex w-full items-start gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                            onMouseDown={(event) => event.preventDefault()}
                            onMouseEnter={() => setHighlight(index)}
                            onClick={() => pick(index)}
                          >
                            <Terminal id="agent-composer-menu-console-icon" className="mt-0.5 size-3.5 shrink-0 text-amber-400" aria-hidden />
                            <span className="min-w-0 flex-1">
                              <span className="flex items-center justify-between gap-2 text-xs font-medium text-zinc-100">
                                <span>@console</span>
                                <span className="shrink-0 text-[10px] text-zinc-500">Diagnostics</span>
                              </span>
                              <span className="block truncate text-[11px] text-zinc-500">
                                Attach console errors, failed network requests & tech stack
                              </span>
                            </span>
                          </button>
                        </li>
                      );
                    }
                    if (item.kind === "category") {
                      return (
                        <li id={`agent-composer-menu-cat-${item.id}`} key={`cat-${item.id}`} role="option" aria-selected={index === active}>
                          <button
                            id={`agent-composer-menu-cat-${item.id}-button`}
                            type="button"
                            className={cn("flex w-full items-start gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                            onMouseDown={(event) => event.preventDefault()}
                            onMouseEnter={() => setHighlight(index)}
                            onClick={() => pick(index)}
                          >
                            {item.id === "program" || item.id === "tab" ? (
                              <AppWindow id={`agent-composer-menu-cat-${item.id}-icon`} className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                            ) : (
                              <Database id={`agent-composer-menu-cat-${item.id}-icon`} className="mt-0.5 size-3.5 shrink-0 text-teal-400" aria-hidden />
                            )}
                            <span className="min-w-0 flex-1">
                              <span className="flex items-center justify-between gap-2 text-xs font-medium text-zinc-100">
                                <span>{item.prefix}</span>
                                <span className="shrink-0 text-[10px] text-zinc-500">Category</span>
                              </span>
                              <span className="block truncate text-[11px] text-zinc-500">{item.hint}</span>
                            </span>
                          </button>
                        </li>
                      );
                    }
                    if (item.kind === "dataset") {
                      return (
                        <li id={`agent-composer-menu-dataset-${item.id}`} key={`dataset-${item.id}`} role="option" aria-selected={index === active}>
                          <button
                            id={`agent-composer-menu-dataset-${item.id}-button`}
                            type="button"
                            className={cn("flex w-full items-center gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                            onMouseDown={(event) => event.preventDefault()}
                            onMouseEnter={() => setHighlight(index)}
                            onClick={() => pick(index)}
                          >
                            <Database className="size-3.5 shrink-0 text-teal-400" aria-hidden />
                            <span className="min-w-0 flex-1 truncate text-xs text-zinc-100">{item.dataset.name}</span>
                            <span className="shrink-0 text-[10px] text-zinc-500">{item.dataset.rows} rows</span>
                          </button>
                        </li>
                      );
                    }
                    if (item.kind === "program") {
                      const programId = programDomId(item.program.exe);
                      const label = programLabel(item.program);
                      return (
                        <li id={`agent-composer-menu-program-${programId}`} key={`program-${item.id}`} role="option" aria-selected={index === active}>
                          <button
                            id={`agent-composer-menu-program-${programId}-button`}
                            type="button"
                            className={cn("flex w-full items-center gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                            onMouseDown={(event) => event.preventDefault()}
                            onMouseEnter={() => setHighlight(index)}
                            onClick={() => pick(index)}
                          >
                            {isTerminalProgram(item.program.exe) ? (
                              <Terminal id={`agent-composer-menu-program-${programId}-icon`} className="size-3.5 shrink-0 text-amber-300" aria-hidden />
                            ) : (
                              <AppWindow id={`agent-composer-menu-program-${programId}-icon`} className="size-3.5 shrink-0 text-sky-400" aria-hidden />
                            )}
                            <span id={`agent-composer-menu-program-${programId}-title`} className="min-w-0 flex-1 truncate text-xs text-zinc-100">
                              {label}
                            </span>
                            {item.program.hidden || !permittedPrograms.has(item.program.exe.toLowerCase()) ? (
                              <span id={`agent-composer-menu-program-${programId}-allow`} className="shrink-0 text-[10px] text-amber-300">
                                Allow
                              </span>
                            ) : null}
                            <span className="shrink-0 text-[10px] text-zinc-500">{item.program.exe}</span>
                          </button>
                        </li>
                      );
                    }
                    const tab = item.tab;
                    return (
                      <li id={`agent-composer-menu-tab-${tab.id}`} key={`tab-${tab.id}`} role="option" aria-selected={index === active}>
                        <button
                          id={`agent-composer-menu-tab-${tab.id}-button`}
                          type="button"
                          className={cn("flex w-full items-center gap-2 rounded px-2 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                          onMouseDown={(event) => event.preventDefault()}
                          onMouseEnter={() => setHighlight(index)}
                          onClick={() => pick(index)}
                        >
                          <FavIcon id={`agent-composer-menu-tab-${tab.id}-icon`} url={tab.url} src={tab.favicon} className="size-3.5" />
                          <span id={`agent-composer-menu-tab-${tab.id}-title`} className="min-w-0 flex-1 truncate text-xs text-zinc-100">
                            {tab.title || tab.url}
                          </span>
                          <span id={`agent-composer-menu-tab-${tab.id}-window`} className="shrink-0 text-[10px] text-zinc-500">
                            {agentWindowName(tab)}
                          </span>
                        </button>
                      </li>
                    );
                  })}
          </ul>
        ) : null}
        {promptMenuOpen ? (
          <div
            ref={promptMenuRoot}
            id="agent-composer-prompts-popover"
            role="dialog"
            aria-label="Prompt library"
            data-agent-popover
            className="absolute bottom-full right-0 z-30 mb-1 max-h-64 w-72 max-w-[calc(100vw-2rem)] overflow-y-auto rounded-lg bg-zinc-900 p-1.5 shadow-2xl ring-1 ring-zinc-700"
          >
            <div id="agent-composer-prompts-header" className="mb-1 flex items-center justify-between px-1.5 py-0.5">
              <span className="text-[11px] font-semibold text-zinc-200">Prompt library</span>
              <span className="text-[10px] text-zinc-500">{savedPrompts.length > 0 ? `${savedPrompts.length} saved` : "Starters"}</span>
            </div>
            {savedPrompts.length > 0 ? (
              <div id="agent-composer-prompts-saved" className="mb-1.5 flex flex-col gap-0.5">
                <div className="px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide text-zinc-500">Saved</div>
                {savedPrompts.map((item) => (
                  <button
                    id={`agent-composer-prompt-${item.id}`}
                    key={item.id}
                    type="button"
                    className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-zinc-800"
                    onClick={() => applyPromptStarter(item.prompt)}
                  >
                    <span className="truncate text-xs font-medium text-zinc-100">{item.title}</span>
                    <span className="truncate text-[10px] text-zinc-500">{item.prompt}</span>
                  </button>
                ))}
              </div>
            ) : null}
            <div id="agent-composer-prompts-builtins" className="flex flex-col gap-0.5">
              {savedPrompts.length > 0 ? (
                <div className="border-t border-zinc-800 px-1.5 pt-1 text-[10px] font-medium uppercase tracking-wide text-zinc-500">Quick starters</div>
              ) : null}
              {BUILTIN_PROMPTS.map((item) => (
                <button
                  id={`agent-composer-prompt-${item.id}`}
                  key={item.id}
                  type="button"
                  className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-zinc-800"
                  onClick={() => applyPromptStarter(item.prompt)}
                >
                  <span className="truncate text-xs font-medium text-zinc-100">{item.title}</span>
                  <span className="truncate font-mono text-[10px] text-zinc-500">{item.prompt}</span>
                </button>
              ))}
            </div>
          </div>
        ) : null}
        {targetMenuOpen ? (
          <div
            ref={targetMenuRoot}
            id="agent-composer-target-popover"
            role="dialog"
            aria-label="Pick element or list"
            data-agent-popover
            className="absolute bottom-full right-16 z-30 mb-1 w-64 max-w-[calc(100vw-2rem)] rounded-lg bg-zinc-900 p-1.5 shadow-2xl ring-1 ring-zinc-700"
          >
            <div className="mb-1 px-1.5 py-0.5 text-[11px] font-semibold text-zinc-200">Pin page target (#)</div>
            <div className="flex flex-col gap-0.5">
              {TARGET_CHOICES.map((choice) => (
                <button
                  id={`agent-composer-target-choice-${choice.mode}`}
                  key={choice.mode}
                  type="button"
                  className="flex w-full items-start gap-2 rounded px-2 py-1.5 text-left hover:bg-zinc-800"
                  onClick={() => void triggerTargetPick(choice.mode)}
                >
                  {choice.mode === "list" ? (
                    <Table2 className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                  ) : (
                    <Crosshair className="mt-0.5 size-3.5 shrink-0 text-sky-400" aria-hidden />
                  )}
                  <span className="min-w-0">
                    <span className="block text-xs font-medium text-zinc-100">{choice.label}</span>
                    <span className="block text-[10px] text-zinc-500">{choice.hint}</span>
                  </span>
                </button>
              ))}
            </div>
          </div>
        ) : null}
        <button
          id="agent-composer-resize"
          type="button"
          aria-label="Resize chat input"
          aria-controls="agent-composer-input"
          title="Drag or use arrow keys to resize. Double-click to reset."
          className="absolute -top-1.5 left-1/2 flex h-3 w-20 -translate-x-1/2 cursor-ns-resize touch-none items-center justify-center text-zinc-600 hover:text-zinc-300 focus-visible:text-zinc-300"
          onPointerDown={(event) => {
            if (!input.current || event.button !== 0 || !event.isPrimary) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            resizeOrigin.current = { y: event.clientY, height: input.current.offsetHeight };
          }}
          onPointerMove={(event) => {
            const origin = resizeOrigin.current;
            if (origin && event.currentTarget.hasPointerCapture(event.pointerId)) {
              resizeInput(origin.height + origin.y - event.clientY);
            }
          }}
          onLostPointerCapture={() => { resizeOrigin.current = null; }}
          onDoubleClick={() => setInputHeight(undefined)}
          onKeyDown={(event) => {
            if (!input.current || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
            event.preventDefault();
            resizeInput(input.current.offsetHeight + (event.key === "ArrowUp" ? 24 : -24));
          }}
        >
          <span id="agent-composer-grip" className="h-1 w-10 rounded-full bg-current" />
        </button>
        <textarea
          id="agent-composer-input"
          ref={input}
          className={cn(inputClassName, "min-h-20 max-h-[50vh] resize-none pb-12")}
          style={{ height: inputHeight }}
          rows={3}
          value={text}
          disabled={disabled}
          placeholder={
            mode === "start" && canMentionPrograms
              ? "What should the agent do? @ adds a tab or program, / shows commands"
              : PLACEHOLDERS[mode]
          }
          onChange={(event) => {
            setText(event.target.value);
            setCaret(event.target.selectionStart);
            setMenuClosed(false);
            setHighlight(0);
          }}
          onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
          onKeyDown={onKeyDown}
          onPaste={onPaste}
        />
        <input
          id="agent-composer-file-input"
          ref={fileInput}
          type="file"
          className="hidden"
          multiple
          accept="image/png,image/jpeg,image/webp,image/gif,.txt,.md,.json,.csv,.log,.html,.htm,.css,.js,.ts,.tsx,.jsx"
          onChange={(event) => {
            if (event.target.files) {
              void addAttachments(event.target.files);
            }
            event.target.value = "";
          }}
        />
        <div id="agent-composer-tools" className="absolute inset-x-1 bottom-1 grid grid-cols-[1fr_auto_1fr] items-center pb-[3px]">
          <div id="agent-composer-tools-start" className="flex items-center">
            {onOpenArena ? (
              <IconButton
                id="agent-composer-arena"
                label="Arena: compare models or tabs"
                className="size-7"
                disabled={disabled}
                onClick={() => onOpenArena(text.trim())}
              >
                <Columns2 id="agent-composer-arena-icon" aria-hidden />
              </IconButton>
            ) : null}
            <IconButton
              id="agent-composer-prompts"
              label="Prompt library"
              className="size-7"
              active={promptMenuOpen}
              disabled={disabled}
              onClick={() => {
                if (!promptMenuOpen) {
                  setSavedPrompts(loadPromptLibrary());
                }
                setPromptMenuOpen((open) => !open);
              }}
            >
              <BookOpen id="agent-composer-prompts-icon" aria-hidden />
            </IconButton>
            {onPickTarget ? (
              <IconButton
                id="agent-composer-target-picker"
                label="Pick element or list on page (#)"
                className="size-7"
                active={targetMenuOpen || !!pickingMode}
                disabled={disabled || !!pickingMode}
                onClick={() => setTargetMenuOpen((open) => !open)}
              >
                <Crosshair id="agent-composer-target-picker-icon" aria-hidden />
              </IconButton>
            ) : null}
            <IconButton
              id="agent-composer-diagnostics"
              label="Attach page diagnostics (@console)"
              className="size-7"
              active={capturingDiagnostics}
              disabled={disabled || resolvedTabId === null || capturingDiagnostics}
              onClick={() => void attachDiagnostics()}
            >
              <Bug id="agent-composer-diagnostics-icon" aria-hidden />
            </IconButton>
            <IconButton
              id="agent-composer-attach"
              label="Attach files"
              className="size-7"
              disabled={disabled || attachments.length >= MAX_ATTACHMENTS}
              onClick={() => void pickFiles()}
            >
              <Paperclip id="agent-composer-attach-icon" aria-hidden />
            </IconButton>
          </div>
          <div id="agent-composer-tools-center" className="flex justify-center">
            {onNewTask ? (
              <button
                id="agent-composer-new"
                type="button"
                title="New chat"
                aria-label="New chat"
                disabled={disabled}
                className={cn(
                  "inline-flex h-7 items-center gap-1 rounded-full px-2 text-xs text-zinc-300 hover:bg-zinc-800 hover:text-zinc-100 disabled:pointer-events-none disabled:opacity-35",
                  focusRing,
                )}
                onClick={onNewTask}
              >
                <Plus id="agent-composer-new-icon" className="size-3.5" aria-hidden />
                <span id="agent-composer-new-label">New chat</span>
              </button>
            ) : null}
          </div>
          <div id="agent-composer-tools-end" className="flex justify-end">
            <IconButton
              id="agent-composer-send"
              label={mode === "start" ? "Start (Enter)" : "Send (Enter)"}
              className="size-7"
              disabled={disabled || (!text.trim() && attachments.length === 0 && pinnedTargets.length === 0) || (hasImages && !allowImages)}
              onClick={send}
            >
              <SendHorizontal id="agent-composer-send-icon" aria-hidden />
            </IconButton>
          </div>
        </div>
      </div>
    </div>
  );
}
