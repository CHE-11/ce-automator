// Executed by startup-bench.ps1 only in a disposable, PID-checked debug guest.
import { emitTo } from "@tauri-apps/api/event";
import * as api from "../src/lib/browser-client";

export async function exercise(cycles) {
  const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
  const results = {};
  const initial = await api.listTabs();
  const main = snapshot => snapshot.windows.find(w => w.label === "main");
  const original = main(initial).activeId;
  const others = initial.tabs.filter(t => t.id !== original && t.url === "ce://history");
  if (others.length !== 4) throw Error("Expected a five-tab history fixture");
  const [a, b] = others.map(tab => tab.id);
  async function verify(name, condition) {
    const started = performance.now();
    try {
      while (!await condition()) {
        if (performance.now() - started > 4000) throw Error("Timed out");
        await pause(40);
      }
      results[name] = true;
    } catch (error) {
      results[name] = String(error);
    }
  }
  const tab = async id => (await api.listTabs()).tabs.find(t => t.id === id);
  const shown = async () => (await api.debugWebviews()).filter(v => v.kind === "tab" && !v.parked);
  const active = async id => main(await api.listTabs()).activeId === id &&
    (await shown()).some(v => v.tabId === id && v.width > 0 && v.height > 0);
  async function measure(name, action, ready) {
    const start = performance.now();
    await action();
    await verify(name, ready);
    if (results[name] === true) results[name + "Ms"] = Math.round(performance.now() - start);
  }
  const before = await tab(a);
  await measure(before.loaded ? "loaded" : "lazy", () => api.activateTab(a), () => active(a));
  await api.activateTab(original);
  await api.sleepTab(a);
  await verify("sleep", async () => (await tab(a))?.sleeping);
  await measure("wake", () => api.activateTab(a), async () => await active(a) && !(await tab(a)).sleeping);
  const added = await api.createTab("ce://history", false);
  await verify("newPage", () => active(added));
  await api.closeTab(added);
  await verify("closed", async () => !await tab(added));
  const reopened = await api.reopenClosedTab();
  await verify("reopened", async () => !!reopened && !!await tab(reopened));
  if (reopened) await api.closeTab(reopened);
  await api.pinTab(a);
  await verify("pinned", async () => (await tab(a))?.pinned);
  await api.unpinTab(a);
  await api.moveTab(b, 0);
  await verify("moved", async () => (await api.listTabs()).tabs[0].id === b);
  const group = await api.createGroup([a, b]);
  await verify("grouped", async () => (await tab(b))?.groupId === group);
  await api.ungroup(group);
  await api.activateTab(original);
  const home = main(initial).workspace;
  const workspace = await api.createWorkspace("Performance test", "blue");
  await api.moveTabsToWorkspace([b], workspace);
  await api.switchWorkspace(workspace);
  await verify("workspace", () => active(b));
  await api.switchWorkspace(home);
  await verify("returnWorkspace", () => active(original));
  await api.moveTabsToWorkspace([b], home);
  await verify("moveHome", async () => (await tab(b))?.workspace === home);
  if (results.moveHome === true) await api.deleteWorkspace(workspace);
  await api.splitWith(a);
  await verify("split", async () => (await shown()).length === 2);
  await api.swapSplit();
  await api.exitSplit();
  await verify("single", async () => (await shown()).length === 1);
  const maximized = await api.isWindowMaximized();
  await api.toggleMaximizeWindow();
  await verify("resize", async () => (await api.isWindowMaximized()) !== maximized);
  await api.toggleMaximizeWindow();
  await verify("restored", async () => (await api.isWindowMaximized()) === maximized);
  // Simulate the settings notification in this guest only. Saving settings
  // would also register Windows file associations for the dev executable.
  const settings = await api.getSettings();
  const preview = changes => emitTo("ui", "settings-changed", { ...settings, ...changes });
  const pages = () => document.getElementById("browser-pages").getBoundingClientRect();
  const mode = () => document.documentElement.dataset.mode;
  const matchesPage = async () => {
    const view = (await shown()).find(v => v.tabId === original);
    const rect = pages();
    if (!view || rect.width < 1 || rect.height < 1) return false;
    return [1, devicePixelRatio].some(scale => Math.abs(view.width - rect.width * scale) <= 2 &&
      Math.abs(view.height - rect.height * scale) <= 2);
  };
  try {
    await preview({ tabLayout: "vertical", verticalTabsCollapsed: false, showBookmarksBar: false, colorMode: "light" });
    await verify("verticalLight", () => mode() === "light" && !!document.getElementById("vertical-tabs") &&
      !document.getElementById("bookmarks-bar") && pages().left > 0);
    await verify("verticalBounds", matchesPage);
    const width = pages().width;
    await preview({ tabLayout: "vertical", verticalTabsCollapsed: true, showBookmarksBar: false, colorMode: "light" });
    await verify("collapsed", () => pages().width > width);
    await preview({ tabLayout: "horizontal", showBookmarksBar: true, colorMode: "dark", theme: "dracula" });
    await verify("horizontalDark", () => mode() === "dark" && document.documentElement.dataset.theme === "dracula" &&
      !!document.getElementById("tab-strip") && !!document.getElementById("bookmarks-bar"));
    await verify("horizontalBounds", matchesPage);
  } finally {
    await preview({});
  }
  await verify("find", async () => (await api.findInPage(original, "History")).count > 0);
  await api.clearFind(original);
  await api.openDevtools(original);
  await verify("devtools", async () => !!main(await api.listTabs()).devtools);
  if (results.devtools === true) {
    await api.openDevtools(original);
    await verify("undocked", async () => !main(await api.listTabs()).devtools);
  }
  for (const kind of ["history", "reading", "history"]) {
    const anchor = document.getElementById("address-history") ?? document.getElementById("browser-header");
    const label = results[kind] ? kind + "Repeat" : kind;
    try {
      await measure(label, () => api.openPopup(kind, anchor), async () =>
        (await api.debugWebviews()).some(view => view.kind === "popup" && !view.parked && view.windowVisible));
    } finally {
      await api.closePopup();
      await verify(label + "Closed", async () =>
        !(await api.debugWebviews()).some(view => view.kind === "popup" && !view.parked && view.windowVisible));
    }
  }
  const delayed = await api.createTab("ce://newtab", false);
  await api.activateTab(original);
  await pause(350);
  await verify("delayedSelection", () => active(original));
  if (delayed !== original && !initial.tabs.some(t => t.id === delayed)) await api.closeTab(delayed);
  for (const id of [a, b, original, a, original]) await api.activateTab(id);
  await verify("finalSelection", async () => await active(original) && (await shown()).length === 1);
  const windows = (await api.listTabs()).windows.map(w => w.label);
  await api.openInWindow("ce://history");
  const second = async () => (await api.listTabs()).windows.find(w => !windows.includes(w.label));
  await verify("secondWindow", async () => !!(await second())?.activeId);
  const other = (await second())?.activeId;
  if (other) {
    await api.activateTab(a);
    await api.activateTab(other);
    await api.activateTab(original);
    await verify("independentWindows", async () => await active(original) &&
      (await second())?.activeId === other && (await shown()).some(v => v.tabId === other));
    await api.closeTab(other);
    await verify("windowClosed", async () => !await second());
  }
  for (let i = 0; i < cycles; i++) {
    const id = await api.createTab("ce://history", false);
    await verify("cycleCreated", () => active(id));
    await api.navigate(id, "ce://downloads");
    await verify("cycleNavigated", async () => {
      const info = await tab(id);
      return info?.url === "ce://downloads" && !info.loading;
    });
    await api.activateTab(original);
    await api.closeTab(id);
    await verify("cycleClosed", async () => await active(original) &&
      !(await api.debugWebviews()).some(view => view.tabId === id));
    if ([results.cycleCreated, results.cycleNavigated, results.cycleClosed].some(r => r !== true)) break;
    results.cycles = i + 1;
  }
  return results;
}
