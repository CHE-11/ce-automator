import { useState } from "react";
import { Plus, X } from "lucide-react";
import type { StepsImageFormat, StepsScope, StepsSettings as Settings, StepsState } from "@type/browser";
import { showSavedFile as revealPath } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { messageOf } from "@/lib/message";
import { chooseStepsFolder } from "@/lib/browser-client";
import { Button } from "@/components/Button";
import { HotkeyField } from "./StepsFields";
import { SettingGroup, SettingRow, SETTING_INPUT, SETTING_RANGE, SETTING_SELECT } from "./StepsFields";
import { Switch } from "./StepsFields";

export const DEFAULT_STEPS_HOTKEY = "Ctrl+Shift+Win+S";

const SCOPES: { id: StepsScope; label: string }[] = [
  { id: "monitor", label: "The whole screen" },
  { id: "window", label: "Only the window used" },
];

const FORMATS: { id: StepsImageFormat; label: string }[] = [
  { id: "png", label: "PNG (sharp, larger)" },
  { id: "jpeg", label: "JPEG (smaller)" },
];

const COLORS = ["#f97316", "#ef4444", "#eab308", "#22c55e", "#0ea5e9", "#8b5cf6", "#ec4899"];

type StepsSettingsProps = {
  state: StepsState;
  settings: Settings;
  update: (patch: Partial<Settings>, delay?: number) => void;
  onError: (message: string) => void;
};

export function StepsSettings({ state, settings, update, onError }: StepsSettingsProps) {
  const [app, setApp] = useState("");
  const [maxDraft, setMaxDraft] = useState<string | null>(null);

  const addApp = () => {
    const name = app.trim();
    if (!name) return;
    const file = /\.exe$/i.test(name) ? name : `${name}.exe`;
    if (!settings.excludedApps.some((existing) => existing.toLowerCase() === file.toLowerCase())) {
      update({ excludedApps: [...settings.excludedApps, file] });
    }
    setApp("");
  };

  const changeFolder = async () => {
    const folder = await chooseStepsFolder(state.folder);
    if (folder) update({ folder });
  };

  return (
    <div id="steps-settings" className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-4 py-4">
      <SettingGroup id="steps-settings-capture" title="Screenshots">
        <SettingRow
          id="steps-settings-scope"
          title="Each screenshot shows"
          description="The shortcut uses this and follows wherever you click. The Start button can pin one screen or one window."
        >
          <select
            id="steps-settings-scope-select"
            aria-label="Each screenshot shows"
            className={SETTING_SELECT}
            value={settings.scope}
            onChange={(event) => update({ scope: event.target.value as StepsScope })}
          >
            {SCOPES.map((scope) => (
              <option id={`steps-settings-scope-${scope.id}`} key={scope.id} value={scope.id}>
                {scope.label}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow id="steps-settings-format" title="Image format">
          <select
            id="steps-settings-format-select"
            aria-label="Image format"
            className={SETTING_SELECT}
            value={settings.imageFormat}
            onChange={(event) => update({ imageFormat: event.target.value as StepsImageFormat })}
          >
            {FORMATS.map((format) => (
              <option id={`steps-settings-format-${format.id}`} key={format.id} value={format.id}>
                {format.label}
              </option>
            ))}
          </select>
        </SettingRow>
        {settings.imageFormat === "jpeg" ? (
          <SettingRow id="steps-settings-quality" title="JPEG quality" description={`${settings.jpegQuality}. Lower makes smaller files.`} nested>
            <input
              id="steps-settings-quality-input"
              type="range"
              aria-label="JPEG quality"
              min={40}
              max={100}
              step={5}
              className={SETTING_RANGE}
              value={settings.jpegQuality}
              onChange={(event) => update({ jpegQuality: Number(event.target.value) }, 300)}
            />
          </SettingRow>
        ) : null}
        <SettingRow id="steps-settings-color" title="Highlight color" description="The ring around each click and the box around the control.">
          <div id="steps-settings-color-swatches" className="flex items-center gap-1.5" role="radiogroup" aria-label="Highlight color">
            {COLORS.map((color) => (
              <button
                id={`steps-settings-color-${color.slice(1)}`}
                key={color}
                type="button"
                role="radio"
                aria-checked={settings.highlightColor.toLowerCase() === color}
                aria-label={color}
                className={cn(
                  "size-5 rounded-full ring-1 ring-white/20 ring-offset-2 ring-offset-zinc-950",
                  settings.highlightColor.toLowerCase() === color && "ring-2 ring-sky-300",
                )}
                style={{ background: color }}
                onClick={() => update({ highlightColor: color })}
              />
            ))}
            <input
              id="steps-settings-color-custom"
              type="color"
              aria-label="Custom highlight color"
              className="h-6 w-8 cursor-pointer rounded border border-zinc-700 bg-transparent"
              value={settings.highlightColor}
              onChange={(event) => update({ highlightColor: event.target.value }, 300)}
            />
          </div>
        </SettingRow>
        <SettingRow id="steps-settings-max" title="Stop after" description="The recording stops and saves itself at this many steps.">
          <input
            id="steps-settings-max-input"
            type="number"
            aria-label="Most steps in one recording"
            min={10}
            max={2000}
            step={10}
            className={cn(SETTING_INPUT, "w-24 text-right")}
            value={maxDraft ?? settings.maxSteps}
            onChange={(event) => setMaxDraft(event.target.value)}
            onBlur={() => {
              if (maxDraft === null) return;
              const value = Math.round(Number(maxDraft));
              setMaxDraft(null);
              if (Number.isFinite(value) && value > 0) update({ maxSteps: Math.min(2000, Math.max(10, value)) });
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
            }}
          />
          <span id="steps-settings-max-unit" className="text-sm text-zinc-400">
            steps
          </span>
        </SettingRow>
      </SettingGroup>

      <SettingGroup id="steps-settings-privacy" title="Keyboard and privacy">
        <SettingRow id="steps-settings-keyboard" title="Record typing and shortcuts" description="Typing becomes one step per field. Shortcuts like Ctrl+S become their own steps.">
          <Switch id="steps-settings-keyboard-switch" label="Record typing and shortcuts" checked={settings.captureKeyboard} onChange={(captureKeyboard) => update({ captureKeyboard })} />
        </SettingRow>
        <SettingRow
          id="steps-settings-mask"
          title="Hide what is typed"
          description="Hide typed text in step descriptions. Detected password fields stay masked. Screenshots can still show sensitive information."
          nested
        >
          <Switch id="steps-settings-mask-switch" label="Hide what is typed" checked={settings.maskAllText} disabled={!settings.captureKeyboard} onChange={(maskAllText) => update({ maskAllText })} />
        </SettingRow>
        <SettingRow id="steps-settings-excluded" title="Never record these programs" description="Clicks and typing in these programs leave no step and no screenshot.">
          <div id="steps-settings-excluded-add" className="flex items-center gap-1.5">
            <input
              id="steps-settings-excluded-input"
              value={app}
              placeholder="Program.exe"
              aria-label="Program file name"
              className={cn(SETTING_INPUT, "w-40")}
              onChange={(event) => setApp(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") addApp();
              }}
            />
            <Button id="steps-settings-excluded-add-button" variant="outline" size="sm" disabled={!app.trim()} onClick={addApp}>
              <Plus id="steps-settings-excluded-add-icon" className="size-3.5" aria-hidden />
              Add
            </Button>
          </div>
        </SettingRow>
        {settings.excludedApps.length > 0 ? (
          <div id="steps-settings-excluded-list" className="flex flex-wrap gap-1.5 px-3 py-2.5">
            {settings.excludedApps.map((name) => (
              <span id={`steps-settings-excluded-${name}`} key={name} className="inline-flex items-center gap-1 rounded-md bg-zinc-800 py-0.5 pr-0.5 pl-2 text-xs text-zinc-200">
                {name}
                <button
                  id={`steps-settings-excluded-${name}-remove`}
                  type="button"
                  aria-label={`Stop excluding ${name}`}
                  className="inline-flex size-5 items-center justify-center rounded text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100"
                  onClick={() => update({ excludedApps: settings.excludedApps.filter((existing) => existing !== name) })}
                >
                  <X id={`steps-settings-excluded-${name}-remove-icon`} className="size-3" aria-hidden />
                </button>
              </span>
            ))}
          </div>
        ) : null}
      </SettingGroup>

      <SettingGroup id="steps-settings-recording" title="Recording">
        <SettingRow id="steps-settings-minimize" title="Minimize this window when recording starts" description="It comes back with the new session when you stop.">
          <Switch id="steps-settings-minimize-switch" label="Minimize when recording starts" checked={settings.minimizeOnStart} onChange={(minimizeOnStart) => update({ minimizeOnStart })} />
        </SettingRow>
        <SettingRow id="steps-settings-system" title="Note the Windows version and screens" description="Saved with each session for bug reports. Nothing that names you or the computer.">
          <Switch id="steps-settings-system-switch" label="Note the Windows version and screens" checked={settings.includeSystemInfo} onChange={(includeSystemInfo) => update({ includeSystemInfo })} />
        </SettingRow>
      </SettingGroup>

      <SettingGroup id="steps-settings-shortcut" title="Shortcut">
        <SettingRow id="steps-settings-hotkey" title="Start and stop" description="Starts recording steps with these settings, or stops the recording that is running.">
          <HotkeyField id="steps-settings-hotkey-field" value={settings.hotkey} disabled={!settings.enabled} onChange={(hotkey) => update({ hotkey })} />
          <Button
            id="steps-settings-hotkey-default"
            variant="ghost"
            size="sm"
            disabled={!settings.enabled || settings.hotkey === DEFAULT_STEPS_HOTKEY}
            onClick={() => update({ hotkey: DEFAULT_STEPS_HOTKEY })}
          >
            Use default
          </Button>
        </SettingRow>
      </SettingGroup>

      <SettingGroup id="steps-settings-storage" title="Storage">
        <SettingRow id="steps-settings-folder" title="Sessions folder" description={state.folder}>
          <Button id="steps-settings-folder-open" variant="ghost" size="sm" onClick={() => void revealPath(state.folder).catch((caught: unknown) => onError(messageOf(caught)))}>
            Open
          </Button>
          <Button id="steps-settings-folder-change" variant="outline" size="sm" onClick={() => void changeFolder()}>
            Change…
          </Button>
          <Button id="steps-settings-folder-default" variant="ghost" size="sm" disabled={settings.folder === ""} onClick={() => update({ folder: "" })}>
            Use default
          </Button>
        </SettingRow>
      </SettingGroup>
    </div>
  );
}
