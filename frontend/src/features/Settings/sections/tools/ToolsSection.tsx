import type { SettingsSectionProps } from "../../SettingsControls";
import { DeskDriveSection } from "../DeskDriveSection";

export function ToolsSection(props: SettingsSectionProps) {
  return (
    <div id="settings-tools" className="flex flex-col gap-6 pt-10">
      <DeskDriveSection {...props} />
    </div>
  );
}
