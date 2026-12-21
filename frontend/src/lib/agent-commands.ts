import type { AgentAutonomy, AssertionSpec } from "@type/browser";

/** `start` begins a task, `reply` talks to a running one, `followup` continues a finished one. */
export type ComposerMode = "start" | "reply" | "followup";

export type AgentCommand = {
  name: string;
  usage: string;
  hint: string;
  modes: ComposerMode[];
};

const ALL: ComposerMode[] = ["start", "reply", "followup"];

export const AGENT_COMMANDS: AgentCommand[] = [
  { name: "plan", usage: "/plan <task>", hint: "Plan the steps first, then work through them.", modes: ["start", "followup"] },
  { name: "background", usage: "/background <task>", hint: "Work in a new background tab and notify when done.", modes: ["start"] },
  { name: "full", usage: "/full <task>", hint: "Run this task on full auto.", modes: ["start"] },
  { name: "extract", usage: "/extract <what>", hint: "Pull rows from this page into a dataset.", modes: ["start", "followup"] },
  { name: "flow", usage: "/flow <name>", hint: "Run one of your saved flows.", modes: ["start", "followup"] },
  { name: "summarize", usage: "/summarize", hint: "Summarize this page and list the key facts.", modes: ["start", "followup"] },
  { name: "research", usage: "/research <topic>", hint: "Research across sources and summarize with citations.", modes: ["start", "followup"] },
  { name: "compare", usage: "/compare <what>", hint: "Compare options across tabs or sites.", modes: ["start", "followup"] },
  { name: "autofill", usage: "/autofill <site or task>", hint: "Log in using password manager autofill.", modes: ["start", "followup"] },
  { name: "debug", usage: "/debug [issue]", hint: "Attach console errors & failed network requests and debug this page.", modes: ["start", "followup"] },
  { name: "verify", usage: "/verify <check | url:... | text:... | !text:...>", hint: "Verify the page state or run deterministic url:/text:/!text: checks.", modes: ["reply", "followup"] },
  { name: "remember", usage: "/remember <note>", hint: "Save a note the agent reads in later runs.", modes: ALL },
  { name: "memory", usage: "/memory", hint: "Open what the agent remembers.", modes: ALL },
  { name: "arena", usage: "/arena <prompt>", hint: "Race the same prompt across models or tabs and pick a winner.", modes: ["start", "followup"] },
  { name: "teach", usage: "/teach <goal>", hint: "Record your actions in the browser to teach the agent a reusable skill.", modes: ["start", "followup"] },
];

export type ParsedInput =
  | { kind: "task"; goal: string; instructions?: string; background?: boolean; autonomy?: AgentAutonomy }
  | { kind: "debug"; text: string }
  | { kind: "verify_deterministic"; spec: AssertionSpec }
  | { kind: "remember"; text: string }
  | { kind: "memory" }
  | { kind: "teach"; goal: string }
  | { kind: "arena"; prompt: string }
  | { kind: "message"; text: string };

function verifyAssertionId(prefix: string, value: string): string {
  const slug = value
    .slice(0, 24)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
  return `verify-${prefix}-${slug || "check"}`;
}

/** Parses deterministic `/verify` prefixes (`url:`, `text:`, `!text:`) into an `AssertionSpec`. */
export function parseVerifyAssertionSpec(rest: string): AssertionSpec | null {
  const trimmed = rest.trim();
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("url:")) {
    const pattern = trimmed.slice(4).trim();
    if (!pattern) {
      return null;
    }
    return {
      id: verifyAssertionId("url", pattern),
      label: `URL matches ${pattern}`,
      kind: "urlMatch",
      pattern,
      mode: "wildcard",
    };
  }
  if (lower.startsWith("!text:")) {
    const text = trimmed.slice(6).trim();
    if (!text) {
      return null;
    }
    return {
      id: verifyAssertionId("notext", text),
      label: `Text absent: ${text}`,
      kind: "textAbsent",
      text,
    };
  }
  if (lower.startsWith("text:")) {
    const text = trimmed.slice(5).trim();
    if (!text) {
      return null;
    }
    return {
      id: verifyAssertionId("text", text),
      label: `Text present: ${text}`,
      kind: "textPresent",
      text,
    };
  }
  return null;
}

/** The commands that match what is typed after `/`, for the composer's list. */
export function commandMatches(text: string, mode: ComposerMode) {
  const match = /^\/(\w*)$/.exec(text);
  if (!match) {
    return [];
  }
  return AGENT_COMMANDS.filter((command) => command.modes.includes(mode) && command.name.startsWith(match[1].toLowerCase()));
}

/** What a submitted line asks for. Plain text, and unknown commands, pass through unchanged. */
export function parseAgentInput(text: string, mode: ComposerMode): ParsedInput {
  const plain: ParsedInput = mode === "start" ? { kind: "task", goal: text } : { kind: "message", text };
  const match = /^\/(\w+)\s*([\s\S]*)$/.exec(text.trim());
  if (!match) {
    return plain;
  }
  const name = match[1].toLowerCase();
  const rest = match[2].trim();
  const command = AGENT_COMMANDS.find((item) => item.name === name);
  if (!command || !command.modes.includes(mode)) {
    return plain;
  }
  const work = (goal: string, instructions: string): ParsedInput =>
    mode === "start" ? { kind: "task", goal, instructions } : { kind: "message", text: `${goal}. ${instructions}` };
  switch (name) {
    case "memory":
      return { kind: "memory" };
    case "teach":
      return { kind: "teach", goal: rest };
    case "arena":
      return { kind: "arena", prompt: rest };
    case "remember":
      return rest ? { kind: "remember", text: rest } : { kind: "memory" };
    case "debug":
      return { kind: "debug", text: rest };
    case "plan":
      return rest ? work(rest, "Start by calling update_plan with the steps, and keep it current as you work.") : plain;
    case "background":
      return rest ? { kind: "task", goal: rest, background: true } : plain;
    case "full":
      return rest ? { kind: "task", goal: rest, autonomy: "full" } : plain;
    case "extract":
      return work(
        `Extract ${rest || "the main list or table"} from this page`,
        "Use the extract tool to save the rows as a dataset. Scroll or page through the list if there is more. Then summarize what you saved.",
      );
    case "flow":
      return rest
        ? work(`Run my "${rest}" flow`, "Call list_flows, run the saved flow that best matches with run_flow, and report the result.")
        : work("Show my saved flows", "Call list_flows and list them.");
    case "summarize":
      return work(`Summarize this page${rest ? ` with a focus on ${rest}` : ""}`, "List the key facts.");
    case "research":
      return work(
        rest ? `Research ${rest}` : "Research the topic on this page",
        "Consult multiple credible sources, cross-check key details, and summarize your findings with citations and source URLs.",
      );
    case "compare":
      return work(
        `Compare ${rest || "the options across open tabs or sites"}`,
        "Inspect the relevant tabs or sites, compare key attributes side by side, and highlight notable tradeoffs.",
      );
    case "autofill":
      return work(
        rest ? `Log in using password manager autofill for ${rest}` : "Log in on this page using password manager autofill",
        "Use password manager autofill without reading or exposing passwords. Pause and ask if MFA, captcha, or a security prompt needs user input.",
      );
    case "verify": {
      const spec = parseVerifyAssertionSpec(rest);
      if (spec) {
        return { kind: "verify_deterministic", spec };
      }
      return work(
        rest ? `Verify that ${rest}` : "Verify the current page state against expectations",
        "Check the visible page content, URL, form/UI state, and any errors or warnings, then report clearly what passes or fails.",
      );
    }
    default:
      return plain;
  }
}
