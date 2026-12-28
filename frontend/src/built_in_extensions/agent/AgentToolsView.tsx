import { useCallback, useEffect, useRef, useState } from "react";
import { Download, FileText, Plus, Upload, Workflow, Braces } from "lucide-react";
import type { AgentToolRecipe, TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { agentSaveTools, agentTools, chooseSavePath, writeTextFile } from "@/lib/browser-client";
import { importRecipes, newRecipe } from "@/lib/agent-tool-recipes";
import { cn } from "@/lib/cn";
import { AgentToolEditor } from "./AgentToolEditor";

type Props = { tabs: TabInfo[]; activeTabId?: number };
const kinds = { page: "Page extraction", transform: "Data transform", flow: "Saved flow" };
const icons = { page: FileText, transform: Braces, flow: Workflow };

export function AgentToolsView({ tabs, activeTabId }: Props) {
  const [tools, setTools] = useState<AgentToolRecipe[] | null>(null);
  const [editor, setEditor] = useState<{ index: number; recipe: AgentToolRecipe } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const file = useRef<HTMLInputElement>(null);

  const perform = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await work();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }, []);

  const reload = useCallback(() => perform(async () => {
    setTools(await agentTools());
    setEditor(null);
  }), [perform]);
  useEffect(() => { void reload(); }, [reload]);

  async function commit(next: AgentToolRecipe[], message: string) {
    if (!tools) return;
    setTools(await agentSaveTools(tools, next));
    setEditor(null);
    setNotice(message);
  }

  function edit(index: number) {
    setError("");
    setNotice("");
    setEditor({ index, recipe: tools?.[index] ?? newRecipe() });
  }

  function exportLibrary() {
    void perform(async () => {
      const path = await chooseSavePath("agent-tools.json", "Agent tools", ["json"]);
      if (!path) return;
      await writeTextFile(path, JSON.stringify({ version: 1, tools }, null, 2) + "\n");
      setNotice("Exported recipe definitions. Saved flows are referenced by ID.");
    });
  }

  return (
    <section id="agent-tools" className="@container mx-auto min-h-0 w-full max-w-[968px] flex-1 space-y-3 overflow-y-auto p-3 text-xs text-zinc-200">
      <div id="agent-tools-heading" className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="agent-tools-title" className="text-base font-semibold">{editor ? editor.index < 0 ? "New tool" : "Edit tool" : "Tools"}</h2>
        {!editor && tools && (
          <div id="agent-tools-actions" className="flex flex-wrap items-center gap-1.5">
            <input id="agent-tools-file" ref={file} type="file" accept=".json,application/json" className="hidden" onChange={(event) => {
              const selected = event.target.files?.[0];
              event.target.value = "";
              if (!selected) return;
              void perform(async () => {
                if (selected.size > 512_000) throw new Error("Choose a tool library under 512 KB.");
                const added = importRecipes(await selected.text(), tools);
                await commit([...tools, ...added], "Imported " + added.length + " disabled tools. Review before enabling. Duplicate names get a numeric suffix.");
              });
            }} />
            <Button id="agent-tools-import" size="sm" variant="outline" disabled={busy} onClick={() => file.current?.click()}><Upload size={14} />Import</Button>
            <Button id="agent-tools-export" size="sm" variant="outline" disabled={busy || !tools.length} onClick={exportLibrary}><Download size={14} />Export</Button>
            <Button id="agent-tools-new" size="sm" variant="primary" disabled={busy || tools.length >= 32} onClick={() => edit(-1)}><Plus size={14} />New tool</Button>
          </div>
        )}
      </div>
      {error && <div id="agent-tools-error" role="alert" className="flex flex-wrap items-center gap-2 rounded-md bg-red-950/40 p-2 text-red-300">
        {error}
        <Button id="agent-tools-reload" size="xs" disabled={busy} onClick={reload}>{editor ? "Discard and reload" : "Reload"}</Button>
      </div>}
      {notice && <p id="agent-tools-notice" role="status" className="text-emerald-400">{notice}</p>}
      {!editor && (
        <article id="agent-tool-download" className="space-y-2 rounded-lg border border-zinc-800 bg-zinc-900/70 p-3">
          <div id="agent-tool-download-heading" className="flex flex-wrap items-center gap-2">
            <Download size={15} className="text-sky-400" aria-hidden />
            <h3 className="font-mono text-sm text-zinc-100">download_file</h3>
            <span className="rounded bg-sky-500/10 px-1.5 py-0.5 text-sky-300">Built-in</span>
            <span className="ml-auto text-zinc-400">Requires Filesystem access</span>
          </div>
          <p id="agent-tool-download-description" className="leading-5 text-zinc-300">
            Ask an agent to download a public file by URL, optionally specifying a filename.
            Files up to 512 MiB go straight to Windows Downloads.
          </p>
          <p id="agent-tool-download-help" className="leading-5 text-zinc-400">
            For signed-in exports, ask the agent to click the site’s download button.
            Expand Downloads on the Agent Card to find these files and reports written with <code>save_file</code>.
          </p>
        </article>
      )}
      {!tools && busy && <p id="agent-tools-loading" role="status">Loading tools…</p>}
      {tools && (editor ? (
        <AgentToolEditor
          initial={editor.recipe} editing={editor.index >= 0} tabs={tabs} activeTabId={activeTabId} busy={busy}
          onCancel={() => { setEditor(null); setError(""); }}
          onSave={(draft) => void perform(async () => {
            const next = [...tools];
            next[editor.index < 0 ? next.length : editor.index] = draft;
            await commit(next, "Saved custom_" + draft.name + ".");
          })}
          onDelete={() => void perform(() => commit(tools.filter((_, i) => i !== editor.index), "Tool removed."))}
        />
      ) : (
        <>
          <h3 id="agent-custom-tools-title" className="text-sm font-semibold">Custom tools</h3>
          <p id="agent-tools-summary" className="text-zinc-400">{tools.filter(t => t.enabled).length} of {tools.length} enabled · Agents see permitted tools on their next turn.</p>
          {!tools.length && <p id="agent-tools-empty" className="rounded-lg border border-dashed border-zinc-700 p-6 text-center">Create a page extractor, transform data or connect a saved flow.</p>}
          <div id="agent-tools-list" className="grid gap-2 @2xl:grid-cols-2">
            {tools.map((tool, index) => {
              const Icon = icons[tool.kind] ?? FileText;
              const id = "agent-tool-" + index;
              return (
                <article id={id} key={tool.name} className="flex min-w-0 flex-col gap-2 rounded-lg border border-zinc-800 bg-zinc-900/70 p-3">
                  <div id={id + "-heading"} className="flex items-center gap-2 text-zinc-400">
                    <Icon size={15} className="text-sky-400" />{kinds[tool.kind]}
                    <button id={id + "-toggle"} type="button" role="switch" aria-checked={tool.enabled} aria-label={"Enable " + tool.name}
                      disabled={busy} onClick={() => void perform(() => commit(tools.map(t => t === tool ? { ...t, enabled: !t.enabled } : t), ""))}
                      className={cn("ml-auto rounded-full px-2 py-0.5 font-medium", tool.enabled ? "bg-emerald-500/10 text-emerald-400" : "bg-zinc-800 text-zinc-400")}>
                      {tool.enabled ? "Enabled" : "Disabled"}
                    </button>
                  </div>
                  <h3 id={id + "-name"} className="break-all font-mono text-sm text-zinc-100">custom_{tool.name}</h3>
                  <p id={id + "-description"} className="flex-1 break-words leading-5 text-zinc-400">{tool.description}</p>
                  <div id={id + "-footer"} className="flex items-center justify-between gap-2 border-t border-zinc-800 pt-2">
                    <span id={id + "-scope"} className="truncate text-zinc-400">{tool.site || (tool.kind === "transform" ? "Input only" : "All permitted sites")}</span>
                    <Button id={id + "-edit"} size="sm" variant="outline" className="shrink-0" disabled={busy} onClick={() => edit(index)}>Edit and test</Button>
                  </div>
                </article>
              );
            })}
          </div>
        </>
      ))}
    </section>
  );
}
