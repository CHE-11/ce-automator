import {
  Bot,
  CircleDot,
  Cookie,
  Eraser,
  SquareCode,
  Gauge,
  ImageDown,
  ListTree,
  Shield,
  SlidersHorizontal,
  SquareTerminal,
  Terminal,
  TableProperties,
  Workflow,
  type LucideIcon,
} from "lucide-react";

export type BuiltinTool = {
  id: string;
  name: string;
  description: string;
  icon: LucideIcon;
  /** Defaults to the address bar. Other tools default to the tools toolbar. */
  address?: boolean;
  /** Works with no website open. The command palette lists it even when no tab is active. */
  anywhere?: boolean;
  /** Developer tool. It is listed with the other built-in tools and runs in dev and release builds. */
  dev?: boolean;
};

/** Built-in tools. Each profile stores where they are pinned, whether they are pinned, and their order. */
export const BUILTIN_TOOLS: BuiltinTool[] = [
  {
    id: "page-capture",
    name: "Save as PNG",
    description: "Save or copy the page as an image.",
    icon: ImageDown,
  },
  {
    id: "clear-cache",
    name: "Clear cache",
    description: "Clear cached files for the site in the current tab.",
    icon: Eraser,
  },
  {
    id: "clear-site-data",
    name: "Clear site data",
    description: "Remove cookies, storage and service workers for the site in the current tab.",
    icon: Cookie,
  },
  {
    id: "ad-blocker",
    name: "Ad blocker",
    description: "Block ads and trackers on websites.",
    icon: Shield,
  },
  {
    id: "page-controls",
    name: "Page controls",
    description: "Change dark mode, scripts, media and other behavior for this site.",
    icon: SlidersHorizontal,
  },
  {
    id: "network",
    name: "Network",
    description: "See the requests this tab makes.",
    icon: ListTree,
  },
  {
    id: "network-speed",
    name: "Network speed",
    description: "Live connection stats, plus a speed test of download and upload capacity.",
    icon: Gauge,
    anywhere: true,
  },
  {
    id: "scripting",
    name: "Scripting",
    description: "Write JavaScript, TypeScript, Python, or CSS and run it on this site.",
    icon: SquareCode,
  },
  {
    id: "console",
    name: "Console",
    description: "Run JavaScript in this page and watch its console.",
    icon: Terminal,
  },
  {
    id: "agent",
    name: "Agent",
    description: "Let AI do a task in the current tab with real clicks and typing.",
    icon: Bot,
  },
  {
    id: "automations",
    name: "Automations",
    description: "View flows and watch steps as you record them, beside the page.",
    icon: Workflow,
  },
  {
    id: "record-flow",
    name: "Record flow",
    description: "Record what you do in a tab and replay it later or on a schedule.",
    icon: CircleDot,
  },
  {
    id: "extract",
    name: "Extract data",
    description: "Turn lists and tables on a page into a dataset you can export.",
    icon: TableProperties,
  },
  {
    id: "debug-hud",
    name: "Debug HUD",
    description: "IPC, logs, webviews and browser state in a window beside the page.",
    icon: SquareTerminal,
    dev: true,
  },
];

export function builtinTool(id: string) {
  return BUILTIN_TOOLS.find((tool) => tool.id === id);
}
