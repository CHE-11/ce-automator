import { useState } from "react";
import { deskDrive } from "@/lib/browser-client";
import { performanceFields } from "@/lib/deskDriveRoutes";
import { matchesQuery, Section, useReportMatch, type SettingsSectionProps } from "../SettingsControls";

export function DeskDriveSection({ settings, query, onMatch }: SettingsSectionProps) {
  const [error, setError] = useState("");
  const visible = matchesQuery(query, "DeskDrive voice speaker audio microphone desktop capture safety model provider routing HUD speech synthesis performance verification Dexter VLX credentials settings keyboard text emergency stop monitor scale offset playback Gemini Ollama",performanceFields(settings.deskDrive.routes).replaceAll("_"," "));
  useReportMatch("settings-deskdrive", visible, onMatch);

  if (!visible) return null;
  return (
    <Section id="settings-deskdrive" title="DeskDrive">
      <div id="deskdrive-link-row" className="flex flex-wrap items-center justify-between gap-3 p-4 text-sm text-zinc-400">
        <p id="deskdrive-description">Configure voice, models, credentials and the floating HUD.</p>
        <button id="deskdrive-open" className="rounded-md bg-zinc-800 px-3 py-2 text-zinc-100 hover:bg-zinc-700"
          onClick={() => void deskDrive("settings").catch(reason => setError(String(reason)))}>
          Open DeskDrive settings ↗
        </button>
        {error && <p id="deskdrive-open-error" role="alert">{error}</p>}
      </div>
    </Section>
  );
}
