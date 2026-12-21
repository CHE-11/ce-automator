import { PageShell } from "@/components/PageShell";
import { Toggle } from "@/components/Toggle";
import { saveSettings } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { saveBuiltinEnabled, saveToolbarPlacement } from "@/lib/toolbar-pin";
import { toolbarSide, toolbarSidePatch } from "@/lib/toolbar-side";
import { useSettings } from "@/lib/use-browser";
import type { ToolbarPlacement, ToolbarSide } from "@type/browser";
import { useState } from "react";
import { builtinTool } from "../../built_in_extensions/builtin";
import { BuiltInExtensionsTable } from "./BuiltInExtensionsTable";
import { ExtensionsToolbarSideControl } from "./ExtensionsToolbarSideControl";


export function ExtensionsPage() {
  const settings = useSettings();
  const [status, setStatus] = useState<{ tone: "info" | "error"; text: string } | null>(null);
  const act = (action: Promise<unknown>) => {
    action.catch((reason: unknown) => setStatus({ tone: "error", text: String(reason) }));
  };


  const setPlacement = (id: string, placement: ToolbarPlacement) => {
    if (settings) {
      act(saveToolbarPlacement(settings, id, placement));
    }
  };

  const setToolbarLabels = (verticalToolbarLabels: boolean) => {
    if (settings) {
      act(saveSettings({ ...settings, verticalToolbarLabels }));
    }
  };

  const setToolbarSide = (side: ToolbarSide) => {
    if (settings) {
      act(saveSettings({ ...settings, ...toolbarSidePatch(side) }));
    }
  };

  return (
    <PageShell
      id="extensions-page"
      page="extensions"
      title="Extensions"
    >
      <div id="extensions-page-content" className="mx-auto flex max-w-6xl flex-col gap-6 pb-10">
        <section id="extensions-page-toolbar" className="flex flex-col gap-4 rounded-lg border border-zinc-800 bg-zinc-900 p-4">
          <div id="extensions-page-toolbar-heading">
            <h2 id="extensions-page-toolbar-title" className="text-sm font-semibold">
              Toolbar
            </h2>
            <p id="extensions-page-toolbar-hint" className="mt-1 text-xs text-zinc-400">
              <kbd id="extensions-page-toolbar-shortcut" className="font-sans text-zinc-300">
                Ctrl+Shift+T
              </kbd>{" "}
              shows or hides it.
            </p>
          </div>
          <div id="extensions-page-toolbar-layout" className="flex items-center justify-between gap-4">
            <div id="extensions-page-toolbar-layout-text" className="min-w-0">
              <p id="extensions-page-toolbar-layout-label" className="text-sm">
                Side
              </p>
              <p id="extensions-page-toolbar-layout-hint" className="text-xs text-zinc-400">
                Top sits above the bookmarks bar. Right, left and bottom sit on that edge of the page.
              </p>
            </div>
            <ExtensionsToolbarSideControl
              id="extensions-page-toolbar-side"
              value={toolbarSide(settings)}
              disabled={!settings}
              onChange={setToolbarSide}
            />
          </div>
          <div id="extensions-page-toolbar-labels" className="flex items-center justify-between gap-4">
            <div id="extensions-page-toolbar-labels-text" className="min-w-0">
              <p id="extensions-page-toolbar-labels-label" className="text-sm">
                Show labels
              </p>
              <p id="extensions-page-toolbar-labels-hint" className="text-xs text-zinc-400">
                A short name under each icon.
              </p>
            </div>
            <Toggle
              id="extensions-page-toolbar-labels-toggle"
              aria-labelledby="extensions-page-toolbar-labels-label"
              checked={settings?.verticalToolbarLabels ?? false}
              disabled={!settings}
              onChange={setToolbarLabels}
            />
          </div>
        </section>

        {status ? (
          <div
            id="extensions-page-status"
            className={cn(
              "rounded-md border px-3 py-2 text-sm",
              status?.tone === "info" ? "border-zinc-800 bg-zinc-900 text-zinc-300" : "border-red-900 bg-red-950 text-red-300",
            )}
          >
            {status.text}
          </div>
        ) : null}
        <BuiltInExtensionsTable
          loaded={!!settings}
          settings={settings}
          onPlacement={setPlacement}
          onEnabled={(id, enabled) => {
            if (builtinTool(id)) {
              if (settings) {
                act(saveBuiltinEnabled(settings, id, enabled));
              }
              return;
            }
          }}
        />

      </div>
    </PageShell>
  );
}
