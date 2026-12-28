import { useEffect, useState } from "react";
import type { AgentToolRecipe, AgentToolTest, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { agentTestTool } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";

type Props = {
  recipe: AgentToolRecipe;
  valid: boolean;
  tabs: TabInfo[];
  activeTabId?: number;
  flowName?: string;
  testing: boolean;
  onTesting: (busy: boolean) => void;
};

export function AgentToolTestPanel({ recipe, valid, tabs, activeTabId, flowName, testing, onTesting }: Props) {
  const [target, setTarget] = useState<number | undefined>(activeTabId);
  const [input, setInput] = useState("");
  const [offset, setOffset] = useState(0);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState(false);
  const isFlow = recipe.kind === "flow";
  const needsTab = recipe.kind !== "transform" || !!recipe.site;
  const choices = tabs.filter(tab => /^https?:/.test(tab.url) && tab.loaded && !tab.sleeping);
  const selected = choices.find(t => t.id === target);
  const field = cn(inputClassName, "mt-1 text-xs");

  useEffect(() => {
    setResult(null);
    setError("");
    setConfirm(false);
  }, [recipe, target, input, offset, selected?.url]);

  useEffect(() => { setInput(""); setOffset(0); }, [recipe.kind]);

  async function test() {
    if (isFlow && !confirm) {
      setConfirm(true);
      return;
    }
    setResult(null);
    setError("");
    onTesting(true);
    try {
      const args: AgentToolTest["args"] = isFlow ? { vars: JSON.parse(input.trim() || "{}") }
        : recipe.kind === "page" ? { offset } : { input };
      const output = await agentTestTool({ recipe, args, tabId: needsTab ? selected?.id ?? null : null, confirmFlow: isFlow && confirm });
      setResult(output || "No matching lines.");
    } catch (reason) {
      setError(String(reason));
    } finally {
      onTesting(false);
      setConfirm(false);
    }
  }

  return (
    <fieldset id="agent-tool-test-panel" disabled={testing} className="flex min-w-0 flex-col gap-2.5 rounded-lg border border-zinc-800 bg-zinc-900/60 p-3">
      <h3 id="agent-tool-test-heading" className="text-sm font-medium">Test recipe</h3>
      {needsTab && (
        <label id="agent-tool-tab-label" className="min-w-0">Target tab
          <select id="agent-tool-tab" className={field} value={selected?.id ?? ""} onChange={e => setTarget(Number(e.target.value))}>
            <option id="agent-tool-tab-empty" value="">{choices.length ? "Select a tab" : "Open a permitted web page to test"}</option>
            {choices.map(tab => <option id={"agent-tool-tab-" + tab.id} key={tab.id} value={tab.id}>{tab.ephemeral ? "InPrivate" : tab.title || tab.url} · #{tab.id}</option>)}
          </select>
        </label>
      )}
      {recipe.kind === "page" ? (
        <label id="agent-tool-offset-label">Character offset
          <input id="agent-tool-offset" className={cn(field, "ml-2 w-28")} type="number" min={0} max={2000000} value={offset} onChange={e => setOffset(Number(e.target.value))} />
        </label>
      ) : (
        <label id="agent-tool-input-label">{isFlow ? "Flow variables (JSON object of strings)" : "Sample input"}
          <textarea id="agent-tool-input" className={cn(field, "font-mono")} rows={4} maxLength={64000}
            placeholder={isFlow ? '{"query":"example"}' : "Paste text or JSON here"} value={input} onChange={e => setInput(e.target.value)} />
        </label>
      )}
      {confirm && <p id="agent-tool-confirm" role="alert" className="text-amber-300">Run “{flowName}” on tab #{selected?.id}? This performs the saved actions and can change data.</p>}
      <Button id="agent-tool-test" size="sm" className="self-start" variant={confirm ? "destructive" : "outline"} onClick={test} disabled={!valid || testing || (needsTab && !selected)}>
        {testing ? "Running…" : confirm ? "Confirm and run flow" : "Test tool"}
      </Button>
      {error && <p id="agent-tool-test-error" role="alert" className="break-words text-red-300">{error}</p>}
      {result !== null && <pre id="agent-tool-output" role="status" className="max-h-96 select-text overflow-auto whitespace-pre-wrap break-words rounded-md bg-zinc-950 p-3 leading-5 text-zinc-200">{result}</pre>}
    </fieldset>
  );
}
