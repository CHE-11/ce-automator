import { useLayoutEffect } from "react";
import { Plus, X } from "lucide-react";
import type { TabInfo } from "@type/browser";
import { WindowControls } from "@/components/WindowControls";
import { IconButton } from "@/components/IconButton";
import * as browser from "@/lib/browser-client";
import { cn } from "@/lib/cn";

export function GuestTabs({ tabs, activeId }: { tabs: TabInfo[]; activeId: number | null }) {
  useLayoutEffect(() => {
    document.getElementById("guest-tab-" + activeId)?.scrollIntoView({ inline: "nearest" });
  }, [activeId]);
  return (
    <div id="tab-strip" className="flex h-10 items-center gap-1 pl-2 pt-1">
      <div id="guest-tabs" className="flex h-full min-w-0 gap-1 overflow-x-auto [scrollbar-width:none]">
        {tabs.map((tab, index) => (
          <div id={"guest-tab-" + tab.id} key={tab.id} draggable
            className={cn("flex min-w-24 max-w-56 items-center rounded-t-lg pl-3 pr-1 text-sm hover:bg-zinc-800", tab.id === activeId && "bg-zinc-900")}
            onDragStart={event => event.dataTransfer.setData("application/x-guest-tab", String(tab.id))}
            onDragOver={event => event.preventDefault()}
            onDrop={event => {
              event.preventDefault();
              const id = Number(event.dataTransfer.getData("application/x-guest-tab"));
              if (tabs.some(item => item.id === id)) void browser.moveTab(id, index);
            }}
            onAuxClick={event => { if (event.button === 1) void browser.closeTab(tab.id); }}
            onContextMenu={event => {
              event.preventDefault();
              void browser.openPopup("guest-tab", { x: event.clientX, y: event.clientY }, { params: "id=" + tab.id });
            }}>
            <button id={"guest-select-" + tab.id} aria-pressed={activeId === tab.id} className="h-full w-40 min-w-0 truncate text-left" title={tab.title || tab.url}
              onClick={() => void browser.activateTab(tab.id)}>{tab.title || tab.url || "New tab"}</button>
            <IconButton id={"guest-close-" + tab.id} label="Close tab" onClick={() => void browser.closeTab(tab.id)}><X /></IconButton>
          </div>
        ))}
      </div>
      <IconButton id="guest-add" label="New tab" onClick={() => void browser.createTab()}><Plus /></IconButton>
      <div id="guest-drag" data-tauri-drag-region className="h-full min-w-8 flex-1" />
      <WindowControls />
    </div>
  );
}
