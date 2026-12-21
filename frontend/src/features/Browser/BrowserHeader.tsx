import type { RefObject } from "react";
import type { BookmarkTree, BrowserSettings, DownloadItem, HistoryItem, TabInfo } from "@type/browser";
import type { WindowTabsState } from "@/lib/use-browser";
import { FindBar } from "@/components/FindBar";
import { SyncToast } from "@/components/SyncToast";
import { verticalDividerMetrics } from "@/lib/bookmark-divider";
import { AddressBar } from "../AddressBar/AddressBar";
import { BookmarksBar } from "../Bookmarks/BookmarksBar/BookmarksBar";
import { TabStrip } from "../Tabs/TabStrip";
import { ExtensionsToolbar } from "../Extensions/ExtensionsToolbar";


type BrowserHeaderProps = {
  headerRef: RefObject<HTMLDivElement | null>;
  snapshot: WindowTabsState;
  vertical: boolean;
  bookmarks: BookmarkTree | null;
  downloads: DownloadItem[];
  history: HistoryItem[];
  settings: BrowserSettings | null;
  showBookmarksBar: boolean;
  /** Built-in tools in a row above the bookmarks bar. */
  showToolsToolbar: boolean;
  pendingToolbarHeight: number;
  toolbarRef?: RefObject<HTMLElement | null>;
  /** The tab whose find session is open. Other tabs leave the bar hidden. */
  findTab: number | null;
  /** Bumped when that tab opens find, so the input focuses. */
  findToken: number;
  /** Bumped by Ctrl+Shift+F. The find bar opens Find in all tabs when it has a query. */
  findAllToken: number;
  /** Results list beside the page. */
  findPanel: boolean;
  onFindPanelChange: (open: boolean) => void;
  activeTab: TabInfo | undefined;
  onCloseFind: () => void;
};

export function BrowserHeader({
  headerRef,
  snapshot,
  vertical,
  bookmarks,
  downloads,
  history,
  settings,
  showBookmarksBar,
  showToolsToolbar,
  pendingToolbarHeight,
  toolbarRef,
  findTab,
  findToken,
  findAllToken,
  findPanel,
  onFindPanelChange,
  activeTab,
  onCloseFind,
}: BrowserHeaderProps) {
  return (
    <div id="browser-header" ref={headerRef} className={snapshot.fullscreen ? "hidden" : "flex flex-col"}>
      {vertical ? null : <TabStrip snapshot={snapshot} />}
      <AddressBar
        snapshot={snapshot}
        bookmarks={bookmarks}
        downloads={downloads}
        history={history}
        settings={settings}
        windowControls={vertical}
      />
      {showToolsToolbar ? (
        <ExtensionsToolbar ref={toolbarRef} side="top" activeTab={activeTab} settings={settings} />
      ) : pendingToolbarHeight > 0 ? (
        <div id="tools-toolbar-placeholder" aria-hidden className="shrink-0" style={{ height: pendingToolbarHeight }} />
      ) : null}
      {showBookmarksBar ? (
        <BookmarksBar
          tree={bookmarks}
          activeId={snapshot.activeId}
          activePinned={!!activeTab?.pinned}
          textSize={settings?.bookmarksBarTextSize}
          padding={settings?.bookmarksBarPadding}
          iconSize={settings?.bookmarksBarIconSize}
          height={settings?.bookmarksBarHeight}
          folderIcons={settings?.bookmarksBarFolderIcons ?? true}
          align={settings?.bookmarksBarAlign}
          divider={verticalDividerMetrics(settings)}
        />
      ) : null}
      {findTab !== null ? (
        <FindBar
          key={findTab}
          tabId={findTab}
          shown={activeTab?.id === findTab}
          focusToken={findToken}
          openAllToken={findAllToken}
          panelOpen={findPanel}
          onPanelChange={onFindPanelChange}
          fullscreen={snapshot.fullscreen}
          onClose={onCloseFind}
        />
      ) : null}
      <SyncToast />
    </div>
  );
}
