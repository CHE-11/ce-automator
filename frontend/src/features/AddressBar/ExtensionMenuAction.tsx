import { useEffect, useRef } from "react";
import { ToolbarIcon } from "@/built_in_extensions";
import { builtinTool } from "@/built_in_extensions/builtin";
import {
  showNotice,
  toggleAgentPanel, toggleAutomationPanel, toggleConsolePanel,
  toggleScriptingPanel,
} from "@/lib/browser-client";
import { builtinToolEnabled } from "@/lib/toolbar-pin";
import type { BrowserSettings, TabInfo } from "@type/browser";

type Props = {
  action: { id: string };
  settings: BrowserSettings | null;
  activeTab: TabInfo | undefined;
  pinned: boolean;
};

const panelTools = new Map([
  ["agent", toggleAgentPanel],
  ["automations", toggleAutomationPanel],
  ["console", toggleConsolePanel],
  ["scripting", toggleScriptingPanel],
]);

export function ExtensionMenuAction({ action, settings, activeTab, pinned }: Props) {
  const handled = useRef<Props["action"] | null>(null);
  const fallback = !pinned && builtinTool(action.id) && builtinToolEnabled(settings, action.id)
    && !panelTools.has(action.id);
  const slot = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const anchor = document.getElementById("address-extensions-page");
    if (!anchor || handled.current === action) return;
    handled.current = action;
    const { id } = action;
    if (!builtinTool(id) || !builtinToolEnabled(settings, id)) return;
    const panel = panelTools.get(id);
    if (panel) {
      void panel(true);
      return;
    }

    // Keep the tool's own tab checks, popup parameters and action listeners.
    const entry = document.getElementById(`address-tool-${id}`)
      ?? document.getElementById(`address-field-tool-${id}`)
      ?? document.getElementById(`tools-tool-${id}`);
    const target = entry ?? slot.current;
    const button = target?.querySelector<HTMLButtonElement>("button.chrome-toolbar-button");
    if (!target || !button || button.disabled) {
      void showNotice("This tool is unavailable on the current page.");
      return;
    }
    target.dataset.overflowAnchor = anchor.closest<HTMLElement>("[data-overflow-anchor]")?.dataset.overflowAnchor ?? anchor.id;
    try {
      button.click();
    } finally {
      delete target.dataset.overflowAnchor;
    }
  }, [action, settings, activeTab]);

  return fallback ? (
    <span id="extension-menu-tool" hidden ref={slot}>
      <ToolbarIcon key={action.id} id={action.id} activeTab={activeTab} settings={settings} />
    </span>
  ) : null;
}
