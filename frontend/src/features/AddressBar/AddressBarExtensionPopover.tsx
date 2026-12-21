import { IconButton } from "@/components/IconButton";
import { PinPlacement } from "@/components/PinPlacement";
import { PopupFrame } from "@/components/PopupFrame";
import { Toggle } from "@/components/Toggle";
import { BUILTIN_TOOLS } from "@/built_in_extensions/builtin";
import { ExtensionsToolbarSideControl } from "@/features/Extensions/ExtensionsToolbarSideControl";
import {
  closePopup,
  createTab,
  saveSettings,
  sendUiCommand,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";
import { builtinToolEnabled, saveBuiltinEnabled, saveToolbarPlacement, toolbarPlacement } from "@/lib/toolbar-pin";
import { toolbarSide, toolbarSidePatch } from "@/lib/toolbar-side";
import { useSettingsState } from "@/lib/use-browser";
import type { BrowserSettings, ToolbarPlacement, ToolbarSide } from "@type/browser";
import { ExternalLink, Puzzle, SquareArrowOutUpRight, X } from "lucide-react";
import { useState, type ReactNode } from "react";

type Status = { tone: "info" | "error"; text: string };

export function AddressBarExtensionPopover() {
  const { settings, loaded: settingsLoaded } = useSettingsState();
  const [status, setStatus] = useState<Status | null>(null);
  const [query, setQuery] = useState("");

  const needle = query.trim().toLowerCase();
  const matches = (name: string) => needle === "" || name.toLowerCase().includes(needle);
  const builtinItems = BUILTIN_TOOLS.filter((tool) => matches(tool.name)).sort((a, b) =>
    a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
  );

  const fail = (action: Promise<unknown>) => {
    action.catch((reason: unknown) => setStatus({ tone: "error", text: String(reason) }));
  };


  const setPlacement = (id: string, placement: ToolbarPlacement) => {
    if (settings) {
      fail(saveToolbarPlacement(settings, id, placement));
    }
  };

  const openExtensionsPage = () => {
    void createTab("ce://extensions");
    void closePopup();
  };

  const setToolbarSide = (side: ToolbarSide) => {
    if (settings) {
      fail(saveSettings({ ...settings, ...toolbarSidePatch(side) }));
    }
  };

  const setToolbarLabels = (verticalToolbarLabels: boolean) => {
    if (settings) {
      fail(saveSettings({ ...settings, verticalToolbarLabels }));
    }
  };

  return (
    <PopupFrame
      id="address-extension-popover"
      width={380}
      maxHeight={960}
      ready={settingsLoaded}
      role="dialog"
      labelledBy="address-extension-popover-title"
    >
      <div id="address-extension-popover-header" className="flex items-center justify-between gap-2 py-1 pr-1 pl-3">
        <div id="address-extension-popover-title-row" className="flex min-w-0 items-center gap-1">
          <h2 id="address-extension-popover-title" className="flex items-center gap-1.5 text-sm font-medium">
            <Puzzle id="address-extension-popover-title-icon" className="size-3.5 text-sky-400" aria-hidden />
            Extensions
          </h2>
          <button
            id="address-extension-popover-open-page"
            type="button"
            title="Open extensions page"
            aria-label="Open extensions page"
            className={cn(
              "inline-flex size-5 shrink-0 items-center justify-center rounded text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100",
              focusRing,
            )}
            onClick={openExtensionsPage}
          >
            <ExternalLink id="address-extension-popover-open-page-icon" className="size-3.5" aria-hidden />
          </button>
        </div>
        <IconButton id="address-extension-popover-close" label="Close" onClick={() => void closePopup()}>
          <X id="address-extension-popover-close-icon" aria-hidden />
        </IconButton>
      </div>

      <div id="address-extension-popover-search-wrap" className="px-2 pb-2">
        <input
          id="address-extension-popover-search"
          value={query}
          spellCheck={false}
          placeholder="Filter extensions"
          aria-label="Filter extensions"
          className="h-7 w-full rounded-md border border-zinc-800 bg-zinc-950 px-2 text-xs text-zinc-100 outline-none placeholder:text-zinc-500 focus:border-sky-500"
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>

      {status && <p id="address-extension-popover-status" role="alert" className="px-3 text-xs text-red-300">{status.text}</p>}

      <div id="address-extension-popover-list" className="flex flex-col pb-1">
        <Section id="address-extension-popover-builtin" title="Built-in">
          {builtinItems.length === 0 ? (
            <Empty id="address-extension-popover-builtin-empty" text="No matching built-in extensions." />
          ) : (
            builtinItems.map((tool) => (
                <BuiltinRow
                  key={tool.id}
                  tool={tool}
                  settings={settings}
                  onPlacement={setPlacement}
                  onEnabled={(enabled) => settings && fail(saveBuiltinEnabled(settings, tool.id, enabled))}
                />
              ),
            )
          )}
        </Section>
      </div>

      <section id="address-extension-popover-toolbar" className="flex flex-col gap-3 border-t border-zinc-800 px-3 py-2.5">
        <div id="address-extension-popover-toolbar-heading">
          <h3 id="address-extension-popover-toolbar-title" className="text-sm font-medium">
            Toolbar
          </h3>
          <p id="address-extension-popover-toolbar-hint" className="mt-0.5 text-xs text-zinc-400">
            <kbd id="address-extension-popover-toolbar-shortcut" className="font-sans text-zinc-300">
              Ctrl+Shift+T
            </kbd>{" "}
            shows or hides it.
          </p>
        </div>
        <div id="address-extension-popover-toolbar-layout" className="flex items-center justify-between gap-3">
          <div id="address-extension-popover-toolbar-layout-text" className="min-w-0">
            <p id="address-extension-popover-toolbar-layout-label" className="text-sm">
              Side
            </p>
            <p id="address-extension-popover-toolbar-layout-hint" className="text-xs text-zinc-400">
              Top sits above the bookmarks bar. Right, left and bottom sit on that edge of the page.
            </p>
          </div>
          <ExtensionsToolbarSideControl
            id="address-extension-popover-toolbar-side"
            value={toolbarSide(settings)}
            disabled={!settings}
            onChange={setToolbarSide}
          />
        </div>
        <div id="address-extension-popover-toolbar-labels" className="flex items-center justify-between gap-3">
          <div id="address-extension-popover-toolbar-labels-text" className="min-w-0">
            <p id="address-extension-popover-toolbar-labels-label" className="text-sm">
              Show labels
            </p>
            <p id="address-extension-popover-toolbar-labels-hint" className="text-xs text-zinc-400">
              A short name under each icon.
            </p>
          </div>
          <Toggle
            id="address-extension-popover-toolbar-labels-toggle"
            aria-labelledby="address-extension-popover-toolbar-labels-label"
            checked={settings?.verticalToolbarLabels ?? false}
            disabled={!settings}
            onChange={setToolbarLabels}
          />
        </div>
      </section>

      <div id="address-extension-popover-footer" className="border-t border-zinc-800">
        <button
          id="address-extension-popover-manage"
          type="button"
          className={cn("flex w-full items-center justify-between gap-3 px-3 py-2.5 text-left text-sm hover:bg-zinc-800", focusRing)}
          onClick={openExtensionsPage}
        >
          <span id="address-extension-popover-manage-label">Manage extensions</span>
          <SquareArrowOutUpRight id="address-extension-popover-manage-icon" className="size-4 shrink-0 text-zinc-400" aria-hidden />
        </button>
      </div>
    </PopupFrame>
  );
}

function Section({ id, title, action, children }: { id: string; title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section id={id} aria-labelledby={`${id}-title`}>
      <div id={`${id}-heading`} className="flex items-center justify-between gap-2 pr-1.5">
        <h3 id={`${id}-title`} className="px-3 pt-2 pb-1 text-[10px] font-medium tracking-wide text-zinc-500 uppercase">
          {title}
        </h3>
        {action ? (
          <span id={`${id}-action`} className="pt-1">
            {action}
          </span>
        ) : null}
      </div>
      {children}
    </section>
  );
}

function Empty({ id, text }: { id: string; text: string }) {
  return (
    <p id={id} className="px-3 py-1.5 text-xs text-zinc-500">
      {text}
    </p>
  );
}

function Row({
  storeName,
  paused = false,
  id,
  name,
  actionId,
  detail,
  enabled,
  icon,
  placement,
  placementDisabled,
  onPlacement,
  enabledDisabled,
  onEnabled,
  actions,
}: {
  id: string;
  name: string;
  actionId?: string;
  storeName?: string;
  detail: string;
  enabled: boolean;
  icon: ReactNode;
  placement: ToolbarPlacement | null;
  placementDisabled: boolean;
  onPlacement: (placement: ToolbarPlacement) => void;
  enabledDisabled: boolean;
  onEnabled: (enabled: boolean) => void;
  actions?: ReactNode;
  paused?: boolean;
}) {
  return (
    <div id={id} title={detail} className={cn("flex items-center gap-1.5 px-2 py-1 hover:bg-zinc-800/70", !enabled && "opacity-70")}>
      <span id={`${id}-icon-wrap`} className="grid size-5 shrink-0 place-items-center">
        {icon}
      </span>
      <button
        id={`${id}-name`}
        type="button"
        disabled={!actionId || !enabled || paused || enabledDisabled}
        className={cn("min-w-0 flex-1 truncate rounded text-left text-xs text-zinc-100 enabled:cursor-pointer enabled:hover:underline", focusRing)}
        onClick={() => actionId && void sendUiCommand(`activate-extension:${actionId}`)}
      >
        {name}
        {storeName && <span id={`${id}-store`} className="block text-[10px] text-zinc-400">{storeName}</span>}
      </button>
      {placement ? (
        <PinPlacement id={`${id}-pin`} placement={placement} disabled={placementDisabled} onChange={onPlacement} />
      ) : (
        <span id={`${id}-pin-none`} className="text-[10px] text-zinc-600">
          —
        </span>
      )}
      {paused ? <span className="text-xs text-amber-300">Paused</span> : (
        <>
          {actions}
          <Toggle id={`${id}-enabled`} size="sm" checked={enabled} disabled={enabledDisabled} title={enabled ? `Disable ${name}` : `Enable ${name}`} onChange={onEnabled} />
        </>
      )}
    </div>
  );
}

function BuiltinRow({
  tool,
  settings,
  onPlacement,
  onEnabled,
}: {
  tool: (typeof BUILTIN_TOOLS)[number];
  settings: BrowserSettings | null;
  onPlacement: (id: string, placement: ToolbarPlacement) => void;
  onEnabled: (enabled: boolean) => void;
}) {
  const id = `address-extension-popover-builtin-${tool.id}`;
  const Icon = tool.icon;
  const enabled = builtinToolEnabled(settings, tool.id);
  return (
    <Row
      id={id}
      actionId={tool.id}
      name={tool.name}
      detail={tool.description}
      enabled={enabled}
      icon={<Icon id={`${id}-icon`} className="size-4 text-zinc-300" aria-hidden />}
      placement={toolbarPlacement(settings, tool.id)}
      placementDisabled={!settings}
      onPlacement={(placement) => onPlacement(tool.id, placement)}
      enabledDisabled={!settings}
      onEnabled={onEnabled}
    />
  );
}

