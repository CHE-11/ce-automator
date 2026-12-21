import { useState } from "react";
import type { AgentMemoryItem } from "@type/browser";
import { agentMemoryDelete, agentMemorySave } from "./browser-client";
import { useAgentMemoryItems } from "./use-browser";

function errorOf(reason: unknown) {
  return typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Something went wrong.";
}

/** The agent's notes and the edits the memory view offers. */
export function useAgentMemory() {
  const { items, loaded } = useAgentMemoryItems();
  const [error, setError] = useState<string | null>(null);

  const guard = (action: Promise<unknown>) => {
    setError(null);
    return action.then(
      () => true,
      (reason: unknown) => {
        setError(errorOf(reason));
        return false;
      },
    );
  };

  return {
    items,
    loaded,
    error,
    add: (
      text: string,
      site: string,
      pinned: boolean,
      category: AgentMemoryItem["category"] = "",
      extra?: { trigger?: string; source?: string; disabled?: boolean },
    ) =>
      guard(
        agentMemorySave({
          id: "",
          text,
          site,
          pinned,
          created: 0,
          used: 0,
          category,
          sourceUrl: "",
          sourceRun: 0,
          expires: 0,
          trigger: extra?.trigger ?? "",
          source: extra?.source ?? "user",
          rating: 0,
          successCount: 0,
          failCount: 0,
          disabled: extra?.disabled ?? false,
        }),
      ),
    update: (item: AgentMemoryItem) =>
      guard(
        agentMemorySave({
          ...item,
          category: item.category ?? "",
          sourceUrl: item.sourceUrl ?? "",
          sourceRun: item.sourceRun ?? 0,
          expires: item.expires ?? 0,
          trigger: item.trigger ?? "",
          source: item.source ?? "",
          rating: item.rating ?? 0,
          successCount: item.successCount ?? 0,
          failCount: item.failCount ?? 0,
          disabled: item.disabled ?? false,
        }),
      ),
    togglePin: (item: AgentMemoryItem) =>
      guard(
        agentMemorySave({
          ...item,
          category: item.category ?? "",
          sourceUrl: item.sourceUrl ?? "",
          sourceRun: item.sourceRun ?? 0,
          expires: item.expires ?? 0,
          trigger: item.trigger ?? "",
          source: item.source ?? "",
          rating: item.rating ?? 0,
          successCount: item.successCount ?? 0,
          failCount: item.failCount ?? 0,
          disabled: item.disabled ?? false,
          pinned: !item.pinned,
        }),
      ),
    toggleDisabled: (item: AgentMemoryItem) =>
      guard(
        agentMemorySave({
          ...item,
          category: item.category ?? "",
          sourceUrl: item.sourceUrl ?? "",
          sourceRun: item.sourceRun ?? 0,
          expires: item.expires ?? 0,
          trigger: item.trigger ?? "",
          source: item.source ?? "",
          rating: item.rating ?? 0,
          successCount: item.successCount ?? 0,
          failCount: item.failCount ?? 0,
          disabled: !item.disabled,
        }),
      ),
    remove: (id: string) => guard(agentMemoryDelete(id)),
  };
}
