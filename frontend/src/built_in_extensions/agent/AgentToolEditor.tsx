import { useEffect, useState } from "react";
import type { AgentToolRecipe, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { automationsSnapshot } from "@/lib/browser-client";
import { newRecipe, operations } from "@/lib/agent-tool-recipes";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";
import { AgentToolTestPanel } from "./AgentToolTestPanel";

type Props = {
  initial: AgentToolRecipe;
  tabs: TabInfo[];
  activeTabId?: number;
  editing: boolean;
  busy: boolean;
  onCancel: () => void;
  onSave: (recipe: AgentToolRecipe) => void;
  onDelete: () => void;
};

const field = cn(inputClassName, "mt-1 text-xs");

export function AgentToolEditor({ initial, tabs, activeTabId, editing, busy, onCancel, onSave, onDelete }: Props) {
  const [draft, setDraft] = useState(initial);
  const [deleting, setDeleting] = useState(false);
  const [testing, setTesting] = useState(false);
  const [flows, setFlows] = useState<{ id: string; name: string }[]>([]);
  const [flowError, setFlowError] = useState("");
  const flow = flows.find(f => f.id === draft.flowId);
  const valid = /^[a-z][a-z0-9_]{0,55}$/.test(draft.name) && !!draft.description.trim()
    && (draft.kind !== "flow" || !!flow) && (draft.operation !== "filter" || !!draft.filter.trim());

  useEffect(() => {
    if (draft.kind !== "flow") return;
    let active = true;
    setFlowError("");
    void automationsSnapshot().then(snapshot => {
      if (active) setFlows(snapshot.flows.map(({ id, name }) => ({ id, name })));
    }).catch(error => { if (active) setFlowError(String(error)); });
    return () => { active = false; };
  }, [draft.kind]);

  function update(patch: Partial<AgentToolRecipe>) {
    setDraft(current => ({ ...current, ...patch }));
    setDeleting(false);
  }

  return (
    <div id="agent-tool-editor" className="space-y-3">
      <fieldset id="agent-tool-fields" disabled={busy || testing} className="grid min-w-0 gap-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-3 @xl:grid-cols-2">
        <label id="agent-tool-name-label" className="min-w-0">Tool name
          <input id="agent-tool-name" className={field} placeholder="extract_docs" maxLength={56} value={draft.name}
            onChange={e => update({ name: e.target.value })} />
          <span id="agent-tool-call-name" className="mt-1 block break-all text-zinc-400">
            {/^[a-z][a-z0-9_]{0,55}$/.test(draft.name) ? "Agent calls custom_" + draft.name : "Start with a lowercase letter. Use a–z, digits and underscores."}
          </span>
        </label>
        <label id="agent-tool-kind-label">Recipe type
          <select id="agent-tool-kind" className={field} value={draft.kind} onChange={e => {
            const { name, description, enabled, site } = draft;
            update({ ...newRecipe(e.target.value as AgentToolRecipe["kind"]), name, description, enabled, site });
          }}>
            <option id="agent-kind-page" value="page">Page extraction</option>
            <option id="agent-kind-transform" value="transform">Data transform</option>
            <option id="agent-kind-flow" value="flow">Saved flow</option>
          </select>
        </label>
        <label id="agent-tool-description-label" className="@xl:col-span-2">When should the agent use this tool?
          <textarea id="agent-tool-description" className={field} rows={2} maxLength={500} placeholder="Describe the task, input and expected result." value={draft.description} onChange={e => update({ description: e.target.value })} />
        </label>
        {draft.kind === "flow" ? (
          <label id="agent-tool-flow-label">Saved flow
            <select id="agent-tool-flow" className={field} value={flow?.id ?? ""} onChange={e => update({ flowId: e.target.value })}>
              <option id="agent-tool-no-flow" value="">{draft.flowId && !flow ? "Relink missing flow" : "Select a saved flow"}</option>
              {flows.map((f, index) => <option id={"agent-flow-" + index} key={f.id} value={f.id}>{f.name}</option>)}
            </select>
            <span id="agent-tool-flow-help" className="mt-1 block text-amber-300">{flowError || "Runs in the current tab with browser data permission. Describe required variables above."}</span>
          </label>
        ) : (
          <label id="agent-tool-operation-label">Operation
            <select id="agent-tool-operation" className={field} value={draft.operation} onChange={e => update({ operation: e.target.value as AgentToolRecipe["operation"] })}>
              {Object.entries(operations[draft.kind]).map(([key, title]) => <option id={"agent-operation-" + key} key={key} value={key}>{title}</option>)}
            </select>
          </label>
        )}
        <label id="agent-tool-site-label">Allowed hostname (optional)
          <input id="agent-tool-site" className={field} placeholder="docs.example.com" value={draft.site} onChange={e => update({ site: e.target.value.trim().toLowerCase() })} />
          <span id="agent-tool-site-help" className="mt-1 block text-zinc-400">Exact match. Leave blank for all permitted sites.</span>
        </label>
        {draft.kind === "page" && (
          <>
            <label id="agent-tool-selector-label">Content selector
              <input id="agent-tool-selector" className={field} placeholder="Auto · main, article or body" value={draft.selector} onChange={e => update({ selector: e.target.value })} />
            </label>
            <label id="agent-tool-exclude-label">Exclude selectors
              <input id="agent-tool-exclude" className={field} placeholder="nav, aside, footer" value={draft.exclude} onChange={e => update({ exclude: e.target.value })} />
            </label>
            {draft.operation === "markdown" && (
              <div id="agent-tool-markdown" className="flex flex-wrap gap-4 @xl:col-span-2">
                {(["includeLinks", "includeImages", "includeTables"] as const).map(key => (
                  <label id={"agent-tool-label-" + key} key={key} className="flex items-center gap-1.5">
                    <input id={"agent-tool-" + key} type="checkbox" checked={draft[key]} onChange={e => update({ [key]: e.target.checked })} />
                    {key.slice(7)}
                  </label>
                ))}
              </div>
            )}
          </>
        )}
        {draft.operation === "filter" && <label id="agent-tool-filter-label">Keep lines containing (case sensitive)
          <input id="agent-tool-filter" className={field} value={draft.filter} onChange={e => update({ filter: e.target.value })} />
        </label>}
        <label id="agent-tool-enabled-label" className="flex items-center gap-2 border-t border-zinc-800 pt-3 @xl:col-span-2">
          <input id="agent-tool-enabled" type="checkbox" checked={draft.enabled} onChange={e => update({ enabled: e.target.checked })} />
          Enable for agents
        </label>
      </fieldset>
      <AgentToolTestPanel recipe={draft} valid={valid && !busy} tabs={tabs} activeTabId={activeTabId} flowName={flow?.name} testing={testing} onTesting={setTesting} />
      <div id="agent-tool-controls" className="flex flex-wrap items-center justify-end gap-2">
        {editing && <Button id="agent-tool-delete" className="mr-auto" variant="destructiveOutline" size="sm" disabled={busy || testing}
          onClick={() => deleting ? onDelete() : setDeleting(true)}>{deleting ? "Confirm removal" : "Remove tool"}</Button>}
        <Button id="agent-tool-cancel" size="sm" variant="ghost" disabled={busy || testing} onClick={onCancel}>Cancel</Button>
        <Button id="agent-tool-save" size="sm" variant="primary" disabled={!valid || busy || testing} onClick={() => onSave(draft)}>Save tool</Button>
      </div>
    </div>
  );
}
