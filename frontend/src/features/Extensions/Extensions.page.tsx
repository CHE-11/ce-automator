import { PageShell } from "@/components/PageShell";
import { cn } from "@/lib/cn";
import { saveBuiltinEnabled, saveToolbarPlacement } from "@/lib/toolbar-pin";
import { useSettings } from "@/lib/use-browser";
import type { ToolbarPlacement } from "@type/browser";
import { useState } from "react";
import { builtinTool } from "../../built_in_extensions/builtin";
import { BuiltInExtensionsTable } from "./BuiltInExtensionsTable";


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

  return (
    <PageShell
      id="extensions-page"
      page="extensions"
      title="Extensions"
    >
      <div id="extensions-page-content" className="mx-auto flex max-w-6xl flex-col gap-6 pb-10">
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
