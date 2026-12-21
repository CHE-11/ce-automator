import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, ArrowRight, Download, Ellipsis, HatGlasses, RotateCw, X } from "lucide-react";
import { IconButton } from "@/components/IconButton";
import * as browser from "@/lib/browser-client";
import { useTabs } from "@/lib/use-browser";
import { PageFailure } from "@/components/PageFailure";
import { PageLoading, pagePending, useShownPages } from "../Browser/PageLoading";
import { GuestTabs } from "./GuestTabs";

export function GuestPage() {
  const { tabs, activeId, fullscreen } = useTabs();
  const shown = useShownPages(tabs);
  const tab = tabs.find(item => item.id === activeId);
  const header = useRef<HTMLElement>(null);
  const address = useRef<HTMLInputElement>(null);
  const find = useRef<HTMLInputElement>(null);
  const [finding, setFinding] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const [message, setMessage] = useState("");
  const url = tab?.url === "ce://newtab" ? "" : tab?.url ?? "";
  const downloads = () => browser.createTab("ce://downloads");

  useLayoutEffect(() => {
    const node = header.current;
    if (!node) return;
    const measure = () => void browser.setUiInsets(Math.ceil(node.getBoundingClientRect().height), 0);
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    document.title = (tab?.title || "New tab") + " — Guest";
  }, [tab?.title]);

  useEffect(() => {
    setFinding(false);
    setDraft(null);
    setMessage("");
    if (tabs.find(item => item.id === activeId)?.url === "ce://newtab") address.current?.focus();
    const unlisten = browser.onBrowserCommand(command => {
      if (command === "focus-address") {
        address.current?.focus();
        address.current?.select();
      }
      if (command === "find") {
        setFinding(true);
        find.current?.select();
      }
      if (command === "downloads") void downloads();
      if (command === "exit-guest") void browser.closeWindow();
      if (command === "guest-print" && activeId != null) {
        void browser.printGuestTab(activeId).catch(error => setMessage(String(error)));
      }
    });
    return () => { void unlisten.then(stop => stop()); };
  }, [activeId]);

  useEffect(() => {
    if (!finding || activeId == null) return;
    return () => { void browser.clearFind(activeId).catch(() => undefined); };
  }, [finding, activeId]);

  return (
    <main id="browser" className="flex h-full flex-col bg-zinc-950 text-zinc-100">
      <header id="browser-header" ref={header} hidden={fullscreen}>
        <GuestTabs tabs={tabs} activeId={activeId} />
        <div id="guest-toolbar" className="flex h-11 items-center gap-1 bg-zinc-900 px-2">
          <IconButton id="guest-back" label="Back" disabled={!tab?.canGoBack} onClick={() => tab && void browser.goBack(tab.id)}><ArrowLeft /></IconButton>
          <IconButton id="guest-forward" label="Forward" disabled={!tab?.canGoForward} onClick={() => tab && void browser.goForward(tab.id)}><ArrowRight /></IconButton>
          <IconButton id="guest-refresh" label={tab?.loading ? "Stop" : "Reload"} onClick={() => tab && void (tab.loading ? browser.stop(tab.id) : browser.reload(tab.id))}>
            {tab?.loading ? <X /> : <RotateCw />}
          </IconButton>
          <input id="guest-address" ref={address} aria-label="Address" placeholder="Search or enter address" autoComplete="off" spellCheck={false}
            className="mx-1 h-8 min-w-0 flex-1 rounded-full bg-zinc-950 px-4 text-sm outline-none focus:ring-2 focus:ring-violet-400"
            value={draft ?? url} onFocus={event => event.target.select()} onBlur={() => setDraft(null)}
            onChange={event => setDraft(event.target.value)}
            onKeyDown={event => {
              if (event.key === "Escape") event.currentTarget.blur();
              if (event.key === "Enter" && tab && !event.nativeEvent.isComposing) {
                setMessage("");
                void browser.navigate(tab.id, event.currentTarget.value).catch(error => setMessage(String(error)));
                event.currentTarget.blur();
              }
            }} />
          <IconButton id="guest-download-button" label="Downloads" onClick={() => void downloads()}><Download /></IconButton>
          <button id="guest-indicator" title="Exit Guest" className="flex h-8 items-center gap-2 rounded-full bg-violet-500/15 px-3 text-sm text-violet-200 hover:bg-violet-500/25"
            onClick={() => void browser.closeWindow()}><HatGlasses id="guest-icon" className="size-4" />Exit Guest</button>
          <IconButton id="guest-menu-button" label="Guest menu" onClick={event => tab && void browser.openPopup("guest-menu", event.currentTarget, { params: "id=" + tab.id })}><Ellipsis /></IconButton>
        </div>
        {finding && tab && (
          <div id="guest-find-bar" className="flex items-center justify-end gap-2 bg-zinc-900 px-3 pb-2">
            <input id="guest-find-input" ref={find} autoFocus placeholder="Find in page" className="rounded bg-zinc-800 px-3 py-1 text-sm"
              onChange={event => void browser.findInPage(tab.id, event.target.value)}
              onKeyDown={event => {
                if (event.key === "Enter") void browser.findInPage(tab.id, event.currentTarget.value, event.shiftKey);
                if (event.key === "Escape") setFinding(false);
              }} />
            <IconButton id="guest-end-find" label="Close find" onClick={() => setFinding(false)}><X /></IconButton>
          </div>
        )}
        {message && <div id="guest-message" role="alert" className="px-4 py-1 text-sm">{message}</div>}
      </header>
      <div id="browser-pages" className="relative min-h-0 flex-1">
        {tab?.failure
          ? <PageFailure tab={tab} failure={tab.failure} className="absolute inset-0" />
          : pagePending(tab, shown)
            ? <PageLoading key={tab.id} tab={tab} className="absolute inset-0" />
            : null}
      </div>
    </main>
  );
}
