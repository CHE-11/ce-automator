import { PopupFrame, PopupMenu, PopupMenuItem, PopupMenuSeparator } from "@/components/PopupFrame";
import * as browser from "@/lib/browser-client";

export function GuestMenu({ tabId, context }: { tabId: number; context: boolean }) {
  const run = (action: () => Promise<unknown>) => () => {
    void browser.closePopup().then(action).catch(console.error);
  };
  return (
    <PopupFrame id="guest-actions" width={220}>
      <PopupMenu id="guest-actions-menu" label={context ? "Tab" : "Guest"}>
        <PopupMenuItem id="guest-new" label="New tab" shortcut="Ctrl+T" onClick={run(() => browser.createTab())} />
        {context ? (
          <>
            <PopupMenuItem id="guest-reload" label="Reload" onClick={run(() => browser.reload(tabId))} />
            <PopupMenuItem id="guest-duplicate" label="Duplicate tab" onClick={run(() => browser.duplicateTab(tabId))} />
            <PopupMenuItem id="guest-close" label="Close tab" shortcut="Ctrl+W" onClick={run(() => browser.closeTab(tabId))} />
          </>
        ) : (
          <>
            <PopupMenuItem id="guest-downloads" label="Downloads" shortcut="Ctrl+J" onClick={run(() => browser.sendUiCommand("downloads"))} />
            <PopupMenuItem id="guest-print" label="Print" shortcut="Ctrl+P" onClick={run(() => browser.sendUiCommand("guest-print"))} />
            <PopupMenuItem id="guest-find" label="Find" shortcut="Ctrl+F" onClick={run(() => browser.sendUiCommand("find"))} />
            <PopupMenuSeparator id="guest-zoom-separator" />
            <PopupMenuItem id="guest-zoom-in" label="Zoom in" shortcut="Ctrl++" onClick={run(() => browser.zoomTab(tabId, "in"))} />
            <PopupMenuItem id="guest-zoom-out" label="Zoom out" shortcut="Ctrl+−" onClick={run(() => browser.zoomTab(tabId, "out"))} />
            <PopupMenuItem id="guest-zoom-reset" label="Reset zoom" shortcut="Ctrl+0" onClick={run(() => browser.zoomTab(tabId, "reset"))} />
            <PopupMenuSeparator id="guest-exit-separator" />
            <PopupMenuItem id="guest-exit" label="Exit Guest" onClick={run(() => browser.sendUiCommand("exit-guest"))} />
          </>
        )}
      </PopupMenu>
    </PopupFrame>
  );
}
