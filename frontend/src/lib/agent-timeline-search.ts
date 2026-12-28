import type { AgentStep, AgentStepKind } from "@type/browser";
import type { AgentTimelineFilter } from "@/built_in_extensions/agent/agent-timeline-filter";

export function matchesTimelineFilter(filter: AgentTimelineFilter, kind: AgentStepKind) {
  if (filter === "chat") {
    return kind === "user" || kind === "think" || kind === "answer";
  }
  if (filter === "actions") {
    return kind === "action" || kind === "tool" || kind === "approved";
  }
  if (filter === "problems") {
    return kind === "error" || kind === "blocked";
  }
  return true;
}

/** Preserve original indices for editing, rating, and forking search results. */
export function searchTimeline(steps: AgentStep[], filter: AgentTimelineFilter, query: string) {
  const needle = query.trim().toLowerCase();
  if (!needle) return null;
  return steps
    .map((step, index) => ({ step, index }))
    .filter(({ step }) => matchesTimelineFilter(filter, step.kind) &&
      (step.text.toLowerCase().includes(needle) || step.detail.toLowerCase().includes(needle)));
}
