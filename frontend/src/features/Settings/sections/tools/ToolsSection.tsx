import type { SettingsSectionProps } from "../../SettingsControls";
import { AdBlockSection } from "./AdBlockSection";
import { AiSection } from "./AiSection";
import { AutomationSection, McpSection } from "./AutomationSection";

export function ToolsSection(props: SettingsSectionProps) {
  return (
    <div id="settings-tools" className="flex flex-col gap-6 pt-10">
      <AdBlockSection {...props} />
      <AiSection {...props} />
      <AutomationSection {...props} />
      <McpSection {...props} />
    </div>
  );
}
