import type { RefObject } from "react";
import type { BrowserSettings, SplitView, TabInfo, ToolbarSide } from "@type/browser";
import type { WindowTabsState } from "@/lib/use-browser";
import { DevtoolsDivider } from "@/components/DevtoolsDivider";
import { PageFailure } from "@/components/PageFailure";
import { SplitDivider } from "@/components/SplitDivider";
import { VerticalTabs } from "../Tabs/VerticalTabs";
import { PageLoading, pagePending, useShownPages } from "./PageLoading";
import { ExtensionsToolbar } from "../Extensions/ExtensionsToolbar";
import { ViewportBar } from "../DevTools/DevTools_ViewportBar";
import { ViewportHandles } from "../DevTools/DevTools_ViewportHandles";
import { PanelDock } from "@/components/PanelDock";
import { dockedPanels, pagesColumnStyle } from "../DevTools/page-column";

type BrowserBodyProps = {
  snapshot: WindowTabsState;
  settings: BrowserSettings | null;
  vertical: boolean;
  sidebarRef: RefObject<HTMLElement | null>;
  toolbarRef: RefObject<HTMLElement | null>;
  activeTab: TabInfo | undefined;
  split: SplitView | null;
  splitShown: boolean;
  showToolStrip: boolean;
  toolSide: ToolbarSide;
};

export function BrowserBody({
  snapshot,
  settings,
  vertical,
  sidebarRef,
  toolbarRef,
  activeTab,
  split,
  splitShown,
  showToolStrip,
  toolSide,
}: BrowserBodyProps) {
  const devtools = snapshot.devtools;
  const panels = dockedPanels(snapshot.sidePanels);
  const pagesColumn = pagesColumnStyle(panels, devtools?.visible ? devtools.ratio : null);
  // The device bar belongs to the tab whose DevTools is open. Other tabs stay full size.
  const showViewportBar = devtools != null && (devtools.visible || snapshot.viewport != null);
  const shown = useShownPages(snapshot.tabs);
  return (
    <div id="browser-body" className="flex min-h-0 flex-1 pt-[var(--chrome-top-slack,0px)]">
      {vertical && settings && !snapshot.fullscreen ? (
        <VerticalTabs ref={sidebarRef} snapshot={snapshot} settings={settings} />
      ) : null}
      {showToolStrip && toolSide === "left" ? (
        <ExtensionsToolbar ref={toolbarRef} side="left" activeTab={activeTab} settings={settings} />
      ) : null}
      <div id="browser-page-area" className="relative flex min-w-0 flex-1 items-center justify-center bg-zinc-950">
        {snapshot.fullscreen ? null : <PanelDock panels={snapshot.sidePanels} />}
        <div id="browser-pages" className="absolute inset-y-0" style={pagesColumn}>
          {showViewportBar ? (
            <ViewportBar
              width={snapshot.viewport?.width ?? 0}
              height={snapshot.viewport?.height ?? 0}
              cutout={snapshot.viewport?.cutout ?? true}
              homeBar={snapshot.viewport?.homeBar ?? true}
              installed={snapshot.viewport?.installed ?? false}
              keyboard={snapshot.viewport?.keyboard ?? false}
              devtoolsTabId={devtools ? snapshot.activeId : null}
            />
          ) : null}
          {showViewportBar && snapshot.viewport && snapshot.viewport.width > 0 && snapshot.viewport.height > 0 ? (
            <ViewportHandles
              width={snapshot.viewport.width}
              height={snapshot.viewport.height}
              cutout={snapshot.viewport.cutout}
              homeBar={snapshot.viewport.homeBar}
              installed={snapshot.viewport.installed}
              keyboard={snapshot.viewport.keyboard}
            />
          ) : null}
          {splitShown && split
            ? [
                { id: split.left, style: { left: 0, width: `calc(${split.ratio * 100}% - 3px)` } },
                { id: split.right, style: { right: 0, width: `calc(${(1 - split.ratio) * 100}% - 3px)` } },
              ].map(({ id, style }) => {
                const tab = snapshot.tabs.find((item) => item.id === id);
                if (tab?.failure) {
                  return <PageFailure key={id} tab={tab} failure={tab.failure} className="absolute inset-y-0" style={style} />;
                }
                if (pagePending(tab, shown)) {
                  return <PageLoading key={id} tab={tab} className="absolute inset-y-0" style={style} />;
                }
                return null;
              })
            : activeTab?.failure
              ? <PageFailure tab={activeTab} failure={activeTab.failure} className="absolute inset-0" />
              : pagePending(activeTab, shown)
                ? <PageLoading key={activeTab.id} tab={activeTab} className="absolute inset-0" />
                : null}
          {splitShown && split ? <SplitDivider split={split} activeId={snapshot.activeId} /> : null}
        </div>
        {devtools?.visible ? (
          <DevtoolsDivider ratio={devtools.ratio} panelLeft={panels.left} panelRight={panels.right} />
        ) : null}
      </div>
      <div id="find-results-slot" className="contents" />
      {showToolStrip && toolSide === "right" ? (
        <ExtensionsToolbar ref={toolbarRef} side="right" activeTab={activeTab} settings={settings} />
      ) : null}
    </div>
  );
}
