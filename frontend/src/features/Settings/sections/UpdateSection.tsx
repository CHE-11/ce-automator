import { ExternalLink, FolderSearch, Loader2, RefreshCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/Button";
import { Markdown } from "@/components/Markdown";
import { Toggle } from "@/components/Toggle";
import { applicationPath, checkForUpdate, createTab, installUpdate } from "@/lib/browser-client";
import { useUpdateStatus } from "@/lib/use-browser";
import { SETTINGS_SECTIONS } from "../settings-sections";
import { matchesQuery, Row, Section, useReportMatch, type SettingsSectionProps } from "../SettingsControls";

const section = SETTINGS_SECTIONS.find((item) => item.id === "settings-update")!;

const AUTO_UPDATE_LABEL = "Update automatically";
const AUTO_UPDATE_HINT = "Checks for a new version when ce-automator starts and once a day, then asks before installing.";
const VERSION_SEARCH = ["App version", "check for updates", "what's new", "release notes", "install location", "executable path"];

export function UpdateSection({ settings, query, onUpdate, onMatch }: SettingsSectionProps) {
  const update = useUpdateStatus();
  const [error, setError] = useState<string | null>(null);
  const [exePath, setExePath] = useState("");
  const showError = (reason: unknown) => setError(String(reason));
  useEffect(() => {
    void applicationPath(false).then(setExePath, (reason: unknown) => setError(String(reason)));
  }, []);
  const showVersion = matchesQuery(query, section.title, ...VERSION_SEARCH);
  const visible = showVersion || matchesQuery(query, AUTO_UPDATE_LABEL, AUTO_UPDATE_HINT);
  useReportMatch(section.id, visible, onMatch);
  if (!visible) {
    return null;
  }

  const versionLabel = update?.current.replace(/^v/i, "");
  const checkingUpdates = !!update?.checking;
  const lastCheck = update?.checkedAt ? {
    at: new Date(update.checkedAt),
    available: update.available,
    error: update.error ?? undefined,
  } : null;

  const check = () => {
    setError(null);
    void checkForUpdate().catch((reason: unknown) => setError(String(reason)));
  };

  return (
    <Section id={section.id} title={section.title}>
      {showVersion && (
        <div id="settings-version" className="px-5 py-3 flex flex-col gap-4">
          <div id="settings-version-block" className="flex flex-wrap items-center justify-between gap-4">
            <div id="settings-version-copy" className="min-w-0 flex-1 basis-48">
              <p id="settings-version-label" className="text-xs font-medium text-zinc-400">
                App version
              </p>
              <div id="settings-version-row" className="mt-1 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                <p id="settings-version-value" className="font-mono text-sm leading-5 text-zinc-200 tabular-nums">
                  {versionLabel ? `v${versionLabel}` : "Unavailable"}
                </p>
                <Button
                  id="settings-version-notes"
                  type="button"
                  variant="link"
                  size="xs"
                  className="shrink-0"

                  title="Open release notes"
                  onClick={() => void createTab(`ce://whats-new${update ? `?version=${encodeURIComponent(update.current)}` : ""}`).catch(showError)}
                >
                  <span id="settings-release-notes-label">Release notes</span>
                  <ExternalLink id="settings-release-notes-icon" className="size-3" aria-hidden="true" />
                </Button>
              </div>

              {lastCheck && (
                <p id="settings-update-status" role="status" className="mt-1 flex flex-wrap items-center gap-1.5 text-xs leading-5 text-zinc-500">
                  Last checked {lastCheck.at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}
                  <span aria-hidden="true">·</span>
                  <span title={lastCheck.error} className={lastCheck.error ? "text-amber-300" : lastCheck.available ? "text-sky-400" : "text-emerald-300"}>
                    {lastCheck.error ? "Check failed" : lastCheck.available ? "Update available" : "Up to date"}
                  </span>
                </p>
              )}
            </div>
            {update?.available ? (
              <Button id="settings-version-install" size="sm" variant="primary" disabled={update.installing} onClick={() => void installUpdate().catch(showError)}>
                {update.installing ? "Downloading…" : "Restart to update"}
              </Button>
            ) : (
              <Button
                id="settings-version-check"
                type="button"
                size="sm"
                variant="outline"
                className={checkingUpdates ? "shrink-0 disabled:opacity-100" : "shrink-0"}
                disabled={checkingUpdates}
                aria-busy={checkingUpdates}
                onClick={check}
              >
                {checkingUpdates ? (
                  <Loader2 id="settings-check-updates-spinner" className="size-3.5 motion-safe:animate-spin" aria-hidden="true" />
                ) : (
                  <RefreshCcw id="settings-check-updates-icon" className="size-3.5" aria-hidden="true" />
                )}
                <span id="settings-check-updates-label">{checkingUpdates ? "Checking…" : "Check for updates"}</span>
              </Button>
            )}
          </div>

          {update?.available && update.notes.trim() && (
            <Markdown
              id="settings-update-notes"
              text={update.notes}
              className="max-h-64 overflow-auto text-zinc-200"
            />
          )}
          <div id="settings-exe-block">
            <p id="settings-exe-label" className="mb-1.5 text-xs font-medium text-zinc-400">
              Install location
            </p>
            <div id="settings-exe-row" className="flex min-w-0 items-center gap-2">
              <p
                id="settings-exe"
                className="min-w-0 flex-1 truncate rounded-md border border-zinc-700 bg-zinc-950 px-3 py-1.5 font-mono text-xs leading-5 text-zinc-200 select-all"
                title={exePath}
              >
                {exePath || "Unavailable"}
              </p>
              <Button
                id="settings-exe-reveal"
                type="button"
                size="sm"
                variant="outline"
                className="shrink-0"
                aria-label="Show in File Explorer"
                title="Show in File Explorer"
                disabled={!exePath}
                onClick={() => void applicationPath(true).catch(showError)}
              >
                <FolderSearch id="settings-exe-reveal-icon" className="size-3.5" aria-hidden="true" />
              </Button>
            </div>
          </div>
        </div>
      )}
      {(error || update?.error) && <p id="settings-update-error" role="alert" className="px-5 py-2 text-xs text-amber-300">{error || update?.error}</p>}
      <Row id="settings-auto-update" setting="autoUpdate" label={AUTO_UPDATE_LABEL} hint={AUTO_UPDATE_HINT}>
        <Toggle id="settings-auto-update-toggle" checked={settings.autoUpdate} onChange={(autoUpdate) => onUpdate({ autoUpdate })} />
      </Row>

    </Section>
  );
}
