import { useEffect, useState } from "react";
import type { AgentTabFrame } from "@type/browser";
import { agentTabFrame } from "./browser-client";

/** Start the next capture only after the previous one finishes. */
export function useAgentTabFrame(tabId: number, enabled: boolean) {
  const [frame, setFrame] = useState<AgentTabFrame | null>(null);
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    setFrame(null);
    setError("");
    if (!enabled) return;

    let disposed = false;
    let pending = false;
    let timer: number | undefined;
    const capture = async () => {
      if (disposed || pending || document.hidden) return;
      pending = true;
      try {
        const next = await agentTabFrame(tabId);
        if (disposed || document.hidden) return;
        setFrame(next);
        setError("");
        timer = window.setTimeout(capture, 250);
      } catch (reason) {
        if (disposed || document.hidden) return;
        setFrame(null);
        setError(typeof reason === "string" && reason ? reason : "Could not capture this tab.");
      } finally {
        pending = false;
      }
    };
    const visibilityChanged = () => {
      window.clearTimeout(timer);
      if (document.hidden) setFrame(null);
      else void capture();
    };
    document.addEventListener("visibilitychange", visibilityChanged);
    void capture();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", visibilityChanged);
    };
  }, [tabId, enabled, attempt]);

  return { frame, error, retry: () => setAttempt((value) => value + 1) };
}
