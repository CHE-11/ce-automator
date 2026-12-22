import { Fragment, useEffect, type ReactNode } from "react";
import { Bookmark, Bot, Download, History, Keyboard, Monitor, Paintbrush, PanelLeftClose, PanelLeftOpen, Puzzle, Settings } from "lucide-react";
import { IconButton } from "./IconButton";
import { usePageNavCollapsed } from "../lib/usePageNavCollapsed";
import { chromeVarStyle, menuIconClass, menuRowClass } from "../lib/chrome-metrics";
import { cn } from "../lib/cn";
import { focusRing } from "../lib/focus-ring";
import { goToPage } from "../lib/route";
import { useAppearanceFromSettings, useSettings } from "../lib/use-browser";

export const PAGE_NAV = [
  { page: "agent", label: "Agent", icon: Bot },
  { page: "bookmarks", label: "Bookmarks", icon: Bookmark },
  { page: "downloads", label: "Downloads", icon: Download },
  { page: "history", label: "History", icon: History },
  { page: "extensions", label: "Extensions", icon: Puzzle },
  { page: "styles", label: "Styles", icon: Paintbrush },
  { page: "shortcuts", label: "Shortcuts", icon: Keyboard },
  { page: "settings", label: "Settings", icon: Settings },
] as const;

export type BrowserPage = (typeof PAGE_NAV)[number]["page"] | "desk-drive";

const SETTINGS_NAV = [
  { page: "agent-ai-settings", label: "AI/Agent", icon: Bot },
  { page: "desk-drive", label: "DeskDrive", icon: Monitor },
  ...PAGE_NAV.filter(({ page }) => page !== "agent"),
] as const;

export function pageNavClassName(lockHorizontalScroll = false) {
  return cn(
    "flex w-56 shrink-0 flex-col gap-1 overflow-y-auto border-r border-zinc-800 p-3",
    lockHorizontalScroll && "overflow-x-hidden overscroll-x-none",
  );
}

const pageNavItemClass = "flex min-w-0 items-center gap-3 rounded-md text-left text-zinc-300 hover:bg-zinc-900 hover:text-zinc-100";

/** Page links. Height, padding, text, and icons follow the saved menu style. */
export function pageNavButtonClass(active: boolean) {
  return cn(pageNavItemClass, menuRowClass, focusRing, active && "bg-sky-950 text-sky-300 hover:bg-sky-950");
}

/** Settings sections scale with the saved menu style. */
export function pageNavOutlineClass(active: boolean) {
  return cn(
    pageNavItemClass,
    "h-auto px-[calc(var(--menu-padding)*0.6)] py-[calc(var(--menu-padding)*0.25)] text-[length:calc(var(--menu-text)*0.85)] leading-tight",
    focusRing,
    active && "bg-sky-950 text-sky-300 hover:bg-sky-950",
  );
}

export function PageNav({
  id,
  page,
  activePage = page,
  label = "Pages",
  lockHorizontalScroll = false,
  children,
}: {
  id: string;
  page: BrowserPage;
  activePage?: BrowserPage | "agent-ai-settings";
  label?: string;
  lockHorizontalScroll?: boolean;
  children?: ReactNode;
}) {
  const settings = useSettings();
  const compact = ["settings", "bookmarks", "downloads", "history", "extensions", "desk-drive"].includes(page);
  const [savedCollapsed, toggle] = usePageNavCollapsed();
  const collapsed = compact && savedCollapsed;
  const ToggleIcon = collapsed ? PanelLeftOpen : PanelLeftClose;
  return (
    <nav
      id={`${id}-nav`}
      aria-label={label}
      style={chromeVarStyle(settings)}
      className={cn(pageNavClassName(lockHorizontalScroll), compact && "gap-0.5 overflow-x-hidden p-2", collapsed && "w-12 px-1.5")}
    >
      <div id={`${id}-nav-header`} className={cn("flex shrink-0 items-center", compact && "mb-1", collapsed && "justify-center")}>
        {!collapsed && (
          <div id={`${id}-nav-brand`} className={cn("min-w-0 flex-1 truncate px-[var(--menu-padding)] text-[length:var(--menu-text)] font-semibold text-zinc-400", !compact && "pb-3 pt-1")}>
            ce-automator
          </div>
        )}
        {compact && (
          <IconButton
            id={`${id}-nav-toggle`}
            label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            aria-expanded={!collapsed}
            onClick={toggle}
          >
            <ToggleIcon id={`${id}-nav-toggle-icon`} aria-hidden />
          </IconButton>
        )}
      </div>
      {(compact ? SETTINGS_NAV : PAGE_NAV).map((item) => (
        <Fragment key={item.page}>
          <button
            id={`${id}-nav-${item.page}`}
            type="button"
            title={collapsed ? item.label : undefined}
            aria-current={item.page === activePage ? "page" : undefined}
            className={cn(
              pageNavButtonClass(item.page === activePage),
              compact && "h-[calc(var(--menu-height)*0.8)] shrink-0 gap-2 px-[calc(var(--menu-padding)*0.7)] text-[length:calc(var(--menu-text)*0.9)]",
              collapsed && "justify-center px-0",
            )}
            onClick={() => goToPage(item.page)}
          >
            <item.icon id={`${id}-nav-${item.page}-icon`} className={menuIconClass} aria-hidden />
            <span id={`${id}-nav-${item.page}-label`} className={collapsed ? "sr-only" : "min-w-0 flex-1 truncate"}>
              {item.label}
            </span>
          </button>
          {!collapsed && item.page === activePage ? children : null}
        </Fragment>
      ))}
    </nav>
  );
}

type PageShellProps = {
  id: string;
  page: BrowserPage;
  title: string;
  actions?: ReactNode;
  nav?: ReactNode;
  lockHorizontalScroll?: boolean;
  /** The body fills the page height and does not pad or scroll on its own. */
  flush?: boolean;
  children: ReactNode;
};

export function PageShell({ id, page, title, actions, nav, lockHorizontalScroll = false, flush = false, children }: PageShellProps) {
  useAppearanceFromSettings();

  useEffect(() => {
    document.title = title;
  }, [title]);

  useEffect(() => {
    if (!lockHorizontalScroll) {
      return undefined;
    }
    const targets = [document.documentElement, document.body];
    const previous = targets.map((node) => ({ overflowX: node.style.overflowX, overscrollBehaviorX: node.style.overscrollBehaviorX }));
    for (const node of targets) {
      node.style.overflowX = "hidden";
      node.style.overscrollBehaviorX = "none";
    }
    return () => {
      targets.forEach((node, index) => {
        node.style.overflowX = previous[index].overflowX;
        node.style.overscrollBehaviorX = previous[index].overscrollBehaviorX;
      });
    };
  }, [lockHorizontalScroll]);

  const scrollLock = lockHorizontalScroll && "overflow-x-hidden overscroll-x-none";

  return (
    <div id={id} className={cn("flex h-full bg-zinc-950 text-zinc-100", lockHorizontalScroll && "overflow-hidden")}>
      {nav ?? <PageNav id={id} page={page} lockHorizontalScroll={lockHorizontalScroll} />}
      <main id={`${id}-main`} className="flex min-w-0 flex-1 flex-col">
        <header id={`${id}-header`} className="flex h-16 shrink-0 items-center justify-between gap-4 border-b border-zinc-800 px-8">
          <h1 id={`${id}-title`} className="text-xl font-semibold">
            {title}
          </h1>
          <div id={`${id}-actions`} className="flex items-center gap-2">
            {actions}
          </div>
        </header>
        <div
          id={`${id}-body`}
          className={cn("min-h-0 flex-1", flush ? "flex flex-col overflow-hidden" : "overflow-y-auto px-8 py-6", scrollLock)}
        >
          {children}
        </div>
      </main>
    </div>
  );
}
