import { useMemo, type RefObject } from "react";
import { isAgentSetting } from "./settings-route";
import {
  activateTab,
  clearSiteCache,
  debugToggleHud,
  createEphemeralTab,
  createTab,
  groupBySite,
  navigate,
  openDevtools,
  openPopup,
  restoreClosed,
  saveSettings,
  sendUiCommand,
  sleepOtherTabs,
  startFlowRecording,
  toggleAgentPanel,
  toggleAutomationPanel,
  toggleScriptingPanel,
  toggleConsolePanel,
  zoomTab,
} from "@/lib/browser-client";
import { useRecentlyClosed, type WindowTabsState } from "@/lib/use-browser";
import { BUILTIN_TOOLS } from "@/built_in_extensions/builtin";
import { builtinToolEnabled } from "@/lib/toolbar-pin";
import { siteKey } from "@/built_in_extensions/page-controls/site";
import { tabParams } from "@/built_in_extensions/shared";
import { SETTINGS_INDEX } from "@features/Settings/settings-index";
import { SETTINGS_SECTIONS } from "@/features/Settings/settings-sections";
import type { ClosedEntry, BrowserSettings, PopupKind, TabInfo } from "@type/browser";
import type { Hit } from "@/types/Palette";

function closedLabel(entry: ClosedEntry) {
  if (entry.kind === "group") {
    return `Reopen group ${entry.group?.name.trim() || "without a name"} (${entry.tabs.length} tabs)`;
  }
  if (entry.kind === "batch") {
    return `Reopen ${entry.tabs.length} tabs`;
  }
  return `Reopen ${entry.tabs[0]?.title || entry.tabs[0]?.url || "tab"}`;
}

/** Whether selecting this address bar suggestion opens a popup. */
function toolOpensPopup(id: string, hasTab: boolean) {
  switch (id) {
    case "agent":
    case "automations":
    case "record-flow":
    case "scripting":
    case "console":
    case "debug-hud":
    case "clear-cache":
      return false;
    case "network-speed":
      return true;
    default:
      return hasTab;
  }
}

/** Reuse a tab only for the settings page that owns this row. */
async function openSetting(tabs: TabInfo[], id: string) {
  const page = isAgentSetting(id) ? "ce://agent-ai-settings" : "ce://settings";
  const url = `${page}?focus=${encodeURIComponent(id)}`;
  const open = tabs.find((tab) => tab.url.split("?")[0] === page);
  if (open) {
    await activateTab(open.id);
    return navigate(open.id, url);
  }
  return createTab(url);
}

export function useOmniboxCommands(
  snapshot: WindowTabsState,
  settings: BrowserSettings | null,
  anchor?: RefObject<HTMLElement | null>,
) {
  const closed = useRecentlyClosed();
  const active = snapshot.tabs.find((tab) => tab.id === snapshot.activeId);

  return useMemo<Hit[]>(() => {
    const openHere = (kind: PopupKind, params: string) =>
      openPopup(kind, anchor?.current ?? { x: 0, y: 0 }, { params });

    const actions: Hit[] = [
      { id: "new-tab", title: "New tab", hint: "Ctrl+T", group: "Action", run: () => createTab() },
      { id: "ephemeral", title: "New ephemeral tab", hint: "InPrivate", group: "Action", run: () => createEphemeralTab() },
      { id: "tab-search", title: "Search tabs", hint: "Ctrl+Shift+A", group: "Action", replacesPopup: true, run: () => sendUiCommand("tab-search") },
      { id: "shortcut-sheet", title: "Keyboard shortcut cheat sheet", hint: "Ctrl+/", group: "Action", replacesPopup: true, run: () => sendUiCommand("shortcut-sheet") },
      { id: "group-by-site", title: "Group tabs by site", hint: "Tab groups", group: "Action", run: () => groupBySite() },
      { id: "bookmarks", title: "Bookmarks", hint: "ce://bookmarks", group: "Action", run: () => createTab("ce://bookmarks") },
      { id: "downloads", title: "Downloads", hint: "ce://downloads", group: "Action", run: () => createTab("ce://downloads") },
      { id: "history", title: "History", hint: "ce://history", group: "Action", run: () => createTab("ce://history") },
      { id: "settings", title: "Settings", hint: "ce://settings", group: "Action", run: () => openSetting(snapshot.windowTabs, "settings-profiles") },
      { id: "styles", title: "Styles", hint: "ce://styles", group: "Action", run: () => createTab("ce://styles") },
      { id: "extensions", title: "Extensions", hint: "ce://extensions", group: "Action", run: () => createTab("ce://extensions") },
      { id: "scripts", title: "Scripts", hint: "ce://scripts", group: "Action", keywords: "scripting css javascript typescript python", run: () => createTab("ce://scripts") },
      { id: "permissions", title: "Permissions", hint: "ce://permissions", group: "Action", run: () => createTab("ce://permissions") },
      { id: "shortcuts", title: "Keyboard shortcuts", hint: "ce://shortcuts", group: "Action", run: () => createTab("ce://shortcuts") },
      { id: "storage", title: "Site storage", hint: "ce://storage", group: "Action", run: () => createTab("ce://storage") },
      { id: "find", title: "Find in page", hint: "Ctrl+F", group: "Action", run: () => sendUiCommand("find") },
      { id: "find-all", title: "Find in all tabs", hint: "Ctrl+Shift+F", group: "Action", run: () => sendUiCommand("find-all") },
      { id: "agent", title: "Agent", hint: "ce://agent", group: "Action", keywords: "ai chat automate browser task", run: () => createTab("ce://agent") },
      { id: "agent-panel", title: "Agent panel", hint: "Ctrl+Shift+Y", group: "Action", keywords: "ai automate browser task sidebar", run: () => toggleAgentPanel(true) },
      { id: "automations-panel", title: "Automations panel", hint: "Beside the page", group: "Action", keywords: "flows record macros", run: () => toggleAutomationPanel(true) },
      { id: "scripting-panel", title: "Scripting", hint: "Beside the page", group: "Action", keywords: "javascript typescript python css console editor", run: () => toggleScriptingPanel(true) },
      { id: "console-panel", title: "Console", hint: "Ctrl+Shift+J", group: "Action", keywords: "javascript repl devtools evaluate log", run: () => toggleConsolePanel(true) },
      { id: "automations", title: "Automations", hint: "ce://automations", group: "Action", keywords: "flows macros schedule datasets rpa", run: () => createTab("ce://automations") },
      {
        id: "vertical",
        title: settings?.tabLayout === "vertical" ? "Horizontal tabs" : "Vertical tabs",
        hint: "Tab layout",
        group: "Action",
        run: async () => {
          if (settings) {
            await saveSettings({ ...settings, tabLayout: settings.tabLayout === "vertical" ? "horizontal" : "vertical" });
          }
        },
      },
    ];
    if (active) {
      actions.push(
        { id: "devtools", title: "Developer tools", hint: "F12", group: "Action", run: () => openDevtools(active.id) },
        { id: "zoom-in", title: "Zoom in", hint: "Ctrl++", group: "Action", run: () => zoomTab(active.id, "in") },
        { id: "zoom-out", title: "Zoom out", hint: "Ctrl+-", group: "Action", run: () => zoomTab(active.id, "out") },
        { id: "zoom-reset", title: "Reset zoom", hint: "Ctrl+0", group: "Action", run: () => zoomTab(active.id, "reset") },
        { id: "sleep-others", title: "Sleep other tabs", hint: "Free memory", group: "Action", keywords: "suspend", run: () => sleepOtherTabs(active.id) },
        { id: "record-flow", title: "Record a flow", hint: "Opens beside the page", group: "Action", keywords: "macro automation rpa", run: () => startFlowRecording(active.id) },
      );
    }
    const tabs: Hit[] = snapshot.windowTabs.map((tab) => {
      return {
        id: `tab-${tab.id}`,
        title: tab.title || tab.url,
        hint: "Switch to tab",
        keywords: tab.url,
        iconUrl: tab.url,
        iconSrc: tab.favicon,
        group: "Tab",
        run: () => activateTab(tab.id),
      };
    });
    const reopen: Hit[] = (closed ?? []).slice(0, 10).map((entry) => ({
      id: `closed-${entry.id}`,
      title: closedLabel(entry),
      hint: "Recently closed",
      keywords: entry.tabs.map((tab) => `${tab.title} ${tab.url}`).join(" "),
      group: "Recently closed",
      run: () => restoreClosed(entry.id),
    }));
    const sectionTitle = (id: string) => SETTINGS_SECTIONS.find((section) => section.id === id)?.title ?? "Settings";
    const settingsHits: Hit[] = SETTINGS_INDEX.map((entry) => ({
      id: `setting-${entry.id}`,
      title: entry.label,
      hint: `Settings, ${sectionTitle(entry.section)}`,
      keywords: entry.keywords,
      group: "Setting",
      run: () => openSetting(snapshot.windowTabs, entry.id),
    }));
    const tools: Hit[] = BUILTIN_TOOLS.filter((tool) => builtinToolEnabled(settings, tool.id) && (active || tool.dev || tool.anywhere)).map((tool) => ({
      id: `tool-${tool.id}`,
      title: tool.name,
      hint: tool.description,
      group: "Tool" as const,
      replacesPopup: toolOpensPopup(tool.id, !!active),
      run: () => {
        if (tool.id === "debug-hud") {
          return debugToggleHud();
        }
        if (tool.id === "agent") return toggleAgentPanel(true);
        if (tool.id === "automations") return toggleAutomationPanel(true);
        if (tool.id === "console") return toggleConsolePanel(true);
        if (tool.id === "scripting") return toggleScriptingPanel(true);
        if (tool.id === "record-flow" && active) return startFlowRecording(active.id);
        if (tool.id === "network-speed") {
          return openHere(tool.id, "");
        }
        if (!active) {
          return;
        }
        if (tool.id === "clear-cache") {
          return clearSiteCache(active.id);
        }
        if (tool.id === "network") {
          return openHere("network", `id=${active.id}`);
        }
        const params =
          tool.id === "page-controls" ? `${tabParams(active)}&host=${encodeURIComponent(siteKey(active.url))}` : tabParams(active);
        return openHere(tool.id as PopupKind, params);
      },
    }));
    return [...actions, ...tabs, ...reopen, ...settingsHits, ...tools];
  }, [active, anchor, closed, settings, snapshot.windowTabs]);
}
