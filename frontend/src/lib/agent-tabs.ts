import type { AgentRun, TabInfo } from "@type/browser";
import { isActiveRun } from "./use-agent-run";

export function agentWindowName(tab: TabInfo) {
  return !tab.window || tab.window === "main" ? "Main window" : `Window ${tab.window.replace(/^main-/, "")}`;
}

/** Internal pages and other windows' private tabs are never offered as targets. */
export function agentSiteTabs(tabs: TabInfo[], owner: string) {
  return tabs.filter((tab) => /^(https?:|file:)/i.test(tab.url) && (!tab.ephemeral || tab.window === owner));
}

/** Only live strip entries appear here. A permission or mention alone isn't agent activity. */
export function inspectorTabGroups(tabs: TabInfo[], run: AgentRun | null, runs: AgentRun[], search: string) {
  const task = run ? [run, ...runs.filter((item) => item.parent === run.id)] : [];
  const opened = new Set(task.flatMap((item) => item.openedTabIds ?? []));
  const working = new Map(task.filter(isActiveRun).map((item) => [item.tabId, item]));
  const needle = search.trim().toLowerCase();
  const current: TabInfo[] = [];
  const created: TabInfo[] = [];
  const windows = new Map<string, TabInfo[]>();
  for (const tab of tabs) {
    const name = agentWindowName(tab);
    const description = tab.ephemeral ? "InPrivate tab" : `${tab.title} ${tab.url}`;
    if (needle && !`${description} ${name}`.toLowerCase().includes(needle)) continue;
    if (working.has(tab.id)) {
      if (tab.id === run?.tabId) current.unshift(tab);
      else current.push(tab);
    } else if (opened.has(tab.id)) {
      created.push(tab);
    } else {
      const group = windows.get(name) ?? [];
      group.push(tab);
      windows.set(name, group);
    }
  }
  return { working, taskTabs: [...current, ...created], windows };
}
