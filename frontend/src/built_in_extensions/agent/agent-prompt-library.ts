import type { AgentAccess, AgentAutonomy } from "@type/browser";
import { withDefaults } from "@/lib/agent-access";

export type PromptCategory = "Research" | "Extract" | "Automate" | "Verify" | "Custom";

export type PromptTemplate = {
  id: string;
  title: string;
  category: PromptCategory;
  prompt: string;
  autonomy?: AgentAutonomy;
  /** Permissions to apply when this prompt is filled or run. Omitted prompts keep the current ones. */
  access?: AgentAccess;
  description: string;
  builtIn?: boolean;
};

const STORAGE_KEY = "ce-agent-prompt-library";

const VALID_CATEGORIES = new Set<PromptCategory>(["Research", "Extract", "Automate", "Verify", "Custom"]);
const VALID_AUTONOMIES = new Set<AgentAutonomy>(["ask", "auto", "full"]);

export const BUILT_IN_PROMPTS: PromptTemplate[] = [
  {
    id: "summarize-page",
    title: "Summarize Page",
    category: "Research",
    description: "Distill the current page into key takeaways, claims, and action items.",
    prompt: "Summarize this page concisely, listing the core takeaways, important numbers or dates, and any next steps.",
    autonomy: "auto",
    builtIn: true,
  },
  {
    id: "extract-structured-table",
    title: "Extract Structured Table",
    category: "Extract",
    description: "Pull repeating items or table rows from this page into a clean dataset.",
    prompt: "Extract the main list or table on this page into a structured dataset, scrolling or paginating if needed, and summarize the saved rows.",
    autonomy: "auto",
    builtIn: true,
  },
  {
    id: "deep-multi-source-research",
    title: "Deep Multi-Source Research",
    category: "Research",
    description: "Cross-check a topic across multiple tabs and summarize with source links.",
    prompt: "Research the main topic on this page across multiple credible sources, cross-check key facts, and summarize with citations and URLs.",
    autonomy: "auto",
    builtIn: true,
  },
  {
    id: "compare-open-tabs",
    title: "Compare Open Tabs",
    category: "Research",
    description: "Compare pricing, specs, or details across currently open browser tabs.",
    prompt: "Inspect my open tabs, compare the main options side by side on key criteria, and recommend the best fit with tradeoffs.",
    autonomy: "auto",
    builtIn: true,
  },
  {
    id: "audit-links-errors",
    title: "Audit Links & Errors",
    category: "Verify",
    description: "Check the page for broken links, missing assets, layout issues, or visible errors.",
    prompt: "Audit this page for broken links, failed media, error banners, and unexpected console or UI states, then report every issue found.",
    autonomy: "auto",
    builtIn: true,
  },
  {
    id: "sign-in-with-autofill",
    title: "Sign In With Autofill",
    category: "Automate",
    description: "Use password manager autofill to sign in safely without exposing credentials.",
    prompt: "Locate the sign-in form on this site and log in using password manager autofill. Pause for me if MFA or a security challenge appears.",
    autonomy: "ask",
    builtIn: true,
  },
  {
    id: "fill-form-carefully",
    title: "Fill Form Carefully",
    category: "Automate",
    description: "Populate form fields accurately and ask for approval before final submission.",
    prompt: "Inspect all fields in the current form, fill them accurately using the context available, and ask for confirmation before submitting.",
    autonomy: "ask",
    builtIn: true,
  },
  {
    id: "monitor-verify-page",
    title: "Monitor / Verify Page",
    category: "Verify",
    description: "Confirm expected page state, status badges, or post-action results.",
    prompt: "Verify the current page state, confirm whether expected content and status indicators are present, and list any discrepancies.",
    autonomy: "ask",
    builtIn: true,
  },
];

function sanitizePrompt(raw: unknown): PromptTemplate | null {
  if (!raw || typeof raw !== "object") {
    return null;
  }
  const candidate = raw as Record<string, unknown>;
  if (typeof candidate.id !== "string" || typeof candidate.title !== "string" || typeof candidate.prompt !== "string") {
    return null;
  }
  const id = candidate.id.trim();
  const title = candidate.title.trim();
  const prompt = candidate.prompt.trim();
  if (!id || !title || !prompt) {
    return null;
  }
  const category = VALID_CATEGORIES.has(candidate.category as PromptCategory)
    ? (candidate.category as PromptCategory)
    : "Custom";
  const autonomy = VALID_AUTONOMIES.has(candidate.autonomy as AgentAutonomy)
    ? (candidate.autonomy as AgentAutonomy)
    : undefined;
  const description = typeof candidate.description === "string" ? candidate.description.trim() : "";
  const access = snapshotAccess(candidate.access);

  return {
    id,
    title,
    category,
    prompt,
    ...(autonomy ? { autonomy } : {}),
    ...(access ? { access } : {}),
    description,
    builtIn: false,
  };
}

/** A permissions snapshot for a saved prompt. Tab picks are left out; those ids do not last. */
export function snapshotAccess(raw: unknown): AgentAccess | undefined {
  if (!raw || typeof raw !== "object") {
    return undefined;
  }
  const value = raw as Partial<AgentAccess>;
  if (value.sites !== "site" && value.sites !== "browser") {
    return undefined;
  }
  const access = withDefaults(value);
  return {
    ...access,
    allowedTabs: [],
    allowedPrograms: (access.allowedPrograms ?? []).map(({ name, exe, path, hidden }) => ({
      name,
      exe,
      path,
      ...(hidden ? { hidden: true } : {}),
    })),
  };
}

function writeSavedPrompts(items: PromptTemplate[]) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
  } catch {
    // Ignore storage quota or private-mode failures.
  }
}

function createPromptId() {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return `custom-${crypto.randomUUID()}`;
  }
  return `custom-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

/** Load user-saved prompt templates from localStorage. */
export function loadSavedPrompts(): PromptTemplate[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) {
      return [];
    }
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) {
      return [];
    }
    return parsed.map(sanitizePrompt).filter((item): item is PromptTemplate => item !== null);
  } catch {
    return [];
  }
}

/** Create or update a custom prompt template in localStorage and return the updated list. */
export function savePromptTemplate(item: Omit<PromptTemplate, "id" | "builtIn"> & { id?: string }): PromptTemplate[] {
  const existing = loadSavedPrompts();
  const targetId = item.id?.trim() || createPromptId();
  const access = snapshotAccess(item.access);
  const normalized: PromptTemplate = {
    id: targetId,
    title: item.title.trim(),
    category: VALID_CATEGORIES.has(item.category) ? item.category : "Custom",
    prompt: item.prompt.trim(),
    ...(item.autonomy && VALID_AUTONOMIES.has(item.autonomy) ? { autonomy: item.autonomy } : {}),
    ...(access ? { access } : {}),
    description: item.description.trim(),
    builtIn: false,
  };

  if (!normalized.title || !normalized.prompt) {
    return existing;
  }

  const index = existing.findIndex((entry) => entry.id === targetId);
  const next =
    index >= 0
      ? existing.map((entry, idx) => (idx === index ? normalized : entry))
      : [normalized, ...existing];

  writeSavedPrompts(next);
  return next;
}

/** Remove a saved prompt template by ID from localStorage and return the updated list. */
export function deletePromptTemplate(id: string): PromptTemplate[] {
  const next = loadSavedPrompts().filter((item) => item.id !== id);
  writeSavedPrompts(next);
  return next;
}
