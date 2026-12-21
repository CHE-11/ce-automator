import type { BrowserSettings, TabInfo } from "../../../types/browser";
import { AdBlockerButton } from "./ad-blocker/AdBlockerButton";
import { PageControlsButton } from "./page-controls/PageControlsButton";
import { ClearCacheButton } from "./clear-cache/ClearCacheButton";
import { ClearSiteDataButton } from "./clear-site-data/ClearSiteDataButton";
import { PageCaptureButton } from "./page-capture/PageCaptureButton";
import { AgentButton } from "./automation/AgentButton";
import { AutomationsButton } from "./automation/AutomationsButton";
import { ExtractButton } from "./automation/ExtractButton";
import { RecordFlowButton } from "./automation/RecordFlowButton";
import { DebugHudButton } from "./debug-hud/DebugHudButton";
import { NetworkButton } from "./network/NetworkButton";
import { NetworkSpeedButton } from "./network-speed/NetworkSpeedButton";
import { ConsoleButton } from "./console/ConsoleButton";
import { ScriptingButton } from "./scripting/ScriptingButton";

/** One pinned built-in tool. Unknown ids render nothing. */
export function ToolbarIcon({ id, activeTab, settings }: { id: string; activeTab: TabInfo | undefined; settings: BrowserSettings | null }) {
  switch (id) {
    case "page-capture":
      return <PageCaptureButton activeTab={activeTab} settings={settings} />;
    case "clear-cache":
      return <ClearCacheButton activeTab={activeTab} />;
    case "clear-site-data":
      return <ClearSiteDataButton activeTab={activeTab} />;
    case "ad-blocker":
      return <AdBlockerButton activeTab={activeTab} settings={settings} />;
    case "page-controls":
      return <PageControlsButton activeTab={activeTab} />;
    case "network":
      return <NetworkButton activeTab={activeTab} />;
    case "network-speed":
      return <NetworkSpeedButton />;
    case "scripting":
      return <ScriptingButton />;
    case "console":
      return <ConsoleButton />;
    case "agent":
      return <AgentButton />;
    case "automations":
      return <AutomationsButton />;
    case "record-flow":
      return <RecordFlowButton activeTab={activeTab} />;
    case "extract":
      return <ExtractButton activeTab={activeTab} />;
    case "debug-hud":
      return <DebugHudButton />;
    default:
      return null;
  }
}
