import { useState } from "react";
import { Button } from "@/components/Button";
import { runPageScript } from "@/lib/browser-client";
import { openScriptDraft } from "@/lib/scripting-draft";
import { useTabs } from "@/lib/use-browser";
import { siteKey } from "../page-controls/site";

export function AgentScriptActions({ id, source }: { id: string; source: string }) {
  const tabs = useTabs();
  const tab = tabs.windowTabs.find((item) => item.id === tabs.activeId);
  const domain = siteKey(tab?.url);
  const [busy, setBusy] = useState(false);
  const [output, setOutput] = useState("");

  async function run() {
    if (!tab || !domain || busy) return;
    setBusy(true);
    setOutput("");
    try {
      const result = await runPageScript(tab.id, "javascript", source);
      const lines = result.logs.map((log) => log.text);
      lines.push(result.error ?? result.value ?? "Finished");
      setOutput(lines.join("\n"));
    } catch (error) {
      setOutput(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div id={`${id}-actions`} className="mt-1 flex flex-wrap items-center gap-1">
      <Button id={`${id}-run`} size="xs" variant="ghost" disabled={busy || !domain} onClick={run}>
        {busy ? "Running…" : "Run JavaScript"}
      </Button>
      <Button id={`${id}-open-scripting`} size="xs" variant="ghost"
        onClick={() => void openScriptDraft(source).catch((error) => setOutput(String(error)))}>
        Open in Scripting
      </Button>
      <span id={`${id}-target`} className="truncate text-[11px] text-zinc-400">
        {domain || "Open a website to run JavaScript."}
      </span>
      {output && (
        <pre id={`${id}-output`} role="status" className="max-h-40 w-full overflow-auto whitespace-pre-wrap text-xs">
          {output}
        </pre>
      )}
    </div>
  );
}
