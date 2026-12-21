import { useEffect, useState } from "react";
import type { SyncConflict, SyncStatus } from "@type/browser";
import { Button } from "@/components/Button";
import {
  cleanSyncOverlaps,
  clearSyncFolder,
  createSyncFolder,
  listSyncConflicts,
  onSyncConflicts,
  onSyncStatus,
  pickSyncFolder,
  resolveSyncConflict,
  selectSyncFolder,
  showSyncFolder,
  syncStatus,
} from "@/lib/browser-client";
import { SETTINGS_SECTIONS } from "../settings-sections";
import { errorText, matchesQuery, Row, Section, useReportMatch, useSettingVisible, type SettingsSectionProps } from "../SettingsControls";

const section = SETTINGS_SECTIONS.find((item) => item.id === "settings-sync")!;

const FOLDER_LABEL = "Folder location";
const FOLDER_HINT =
  "Profiles are stored in this folder. Selecting a folder uses the profiles already in it. Cookies and the download folder stay on this computer.";
const LOCKED_HINT = "The Default profile chooses the sync folder. This profile uses that folder.";
const FILES_HINT = "profiles.json and a folder for each profile (Default, then one per profile name)";

function conflictSlug(id: string) {
  return id.replace(/[^a-z0-9]+/gi, "-");
}

function fileName(path: string) {
  return path.split(/[/\\]/).pop() ?? path;
}

export function SyncSection({
  settings,
  query,
  onError,
  onMatch,
  onProfilesChanged,
}: SettingsSectionProps & { onProfilesChanged: () => void }) {
  const [syncState, setSyncState] = useState<SyncStatus | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [syncWorking, setSyncWorking] = useState(false);
  const [conflicts, setConflicts] = useState<SyncConflict[]>([]);
  const [resolving, setResolving] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    void syncStatus()
      .then((status) => {
        if (!disposed) {
          setSyncState(status);
        }
      })
      .catch(() => undefined);
    void listSyncConflicts()
      .then((items) => {
        if (!disposed) {
          setConflicts(items);
        }
      })
      .catch(() => undefined);
    const unlisten = onSyncStatus((status) => {
      if (!disposed) {
        setSyncState(status);
      }
    });
    const unlistenConflicts = onSyncConflicts((items) => {
      if (!disposed) {
        setConflicts(items);
      }
    });
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
      void unlistenConflicts.then((stop) => stop());
    };
  }, []);

  const shownError = syncError ?? syncState?.error ?? "";
  const locked = syncState?.editable === false;
  const folderHint = locked ? LOCKED_HINT : FOLDER_HINT;
  const edits = conflicts.filter((conflict) => !conflict.copy);
  const overlaps = conflicts.filter((conflict) => conflict.copy);
  const visible = matchesQuery(
    query,
    section.title,
    FOLDER_LABEL,
    folderHint,
    LOCKED_HINT,
    "Create",
    "Select",
    settings.syncFolder,
    "Show in File Explorer",
    settings.syncFolder ? FILES_HINT : "",
    settings.syncFolder ? "Clear" : "",
    shownError,
    "Conflicts",
    ...edits.flatMap((conflict) => [conflict.label, conflict.summary, "Keep this computer", "Keep the other copy", conflict.canMerge ? "Merge" : ""]),
    ...overlaps.flatMap((overlap) => [
      overlap.label,
      overlap.summary,
      fileName(overlap.copy),
      "Extra copies",
      overlap.canonicalPresent ? "" : "Use this copy",
      overlap.identical && overlap.canonicalPresent ? "Remove extra copy" : "",
      overlap.identical && overlap.canonicalPresent ? "Remove matching copies" : "",
      !overlap.identical && overlap.canonicalPresent ? "Keep this computer" : "",
      !overlap.identical && overlap.canonicalPresent ? "Keep the other copy" : "",
      overlap.canMerge && !overlap.identical && overlap.canonicalPresent ? "Merge" : "",
    ]),
  );
  useReportMatch(section.id, visible, onMatch);

  const reportSyncError = (reason: unknown) => {
    const message = errorText(reason);
    onError(message);
    setSyncError(message);
  };

  const runSync = (work: () => Promise<SyncStatus>) => {
    setSyncWorking(true);
    onError(null);
    setSyncError(null);
    void work()
      .then((status) => {
        setSyncState(status);
        if (status.error) {
          onError(status.error);
          setSyncError(status.error);
        }
      })
      .catch(reportSyncError)
      .finally(() => {
        setSyncWorking(false);
        onProfilesChanged();
      });
  };

  const pickAndSync = (title: string, apply: (path: string) => Promise<SyncStatus>) => {
    onError(null);
    setSyncError(null);
    void pickSyncFolder(title)
      .then((path) => {
        if (path) {
          runSync(() => apply(path));
        }
      })
      .catch(reportSyncError);
  };

  if (!visible) {
    return null;
  }

  return (
    <Section id={section.id} title={section.title}>
      <Row id="settings-sync-folder" label={FOLDER_LABEL} hint={folderHint} search={["Create", "Select", LOCKED_HINT]}>
        <Button id="settings-sync-create" size="sm" disabled={syncWorking || locked} onClick={() => pickAndSync("Create a sync folder", createSyncFolder)}>
          Create
        </Button>
        <Button id="settings-sync-select" size="sm" disabled={syncWorking || locked} onClick={() => pickAndSync("Select a sync folder", selectSyncFolder)}>
          Select
        </Button>
      </Row>
      {settings.syncFolder ? (
        <SyncPath folder={settings.syncFolder} busy={syncWorking} locked={locked} onError={onError} onClear={() => runSync(() => clearSyncFolder())} />
      ) : null}
      {shownError ? <SyncError message={shownError} /> : null}
      {settings.syncFolder ? (
        <SyncOverlaps
          overlaps={overlaps}
          resolving={resolving}
          onClean={() => {
            setResolving("clean");
            onError(null);
            void cleanSyncOverlaps()
              .then(() => listSyncConflicts().then(setConflicts))
              .catch((reason: unknown) => onError(errorText(reason)))
              .finally(() => setResolving(null));
          }}
          onResolve={(id, choice) => {
            setResolving(id);
            onError(null);
            void resolveSyncConflict(id, choice)
              .then(() => listSyncConflicts().then(setConflicts))
              .catch((reason: unknown) => onError(errorText(reason)))
              .finally(() => setResolving(null));
          }}
        />
      ) : null}
      {settings.syncFolder ? (
        <SyncConflicts
          conflicts={edits}
          resolving={resolving}
          onResolve={(id, choice) => {
            setResolving(id);
            onError(null);
            void resolveSyncConflict(id, choice)
              .then(() => listSyncConflicts().then(setConflicts))
              .catch((reason: unknown) => onError(errorText(reason)))
              .finally(() => setResolving(null));
          }}
        />
      ) : null}
    </Section>
  );
}

function SyncOverlaps({
  overlaps,
  resolving,
  onClean,
  onResolve,
}: {
  overlaps: SyncConflict[];
  resolving: string | null;
  onClean: () => void;
  onResolve: (id: string, choice: "mine" | "theirs" | "merge" | "adopt") => void;
}) {
  const matching = overlaps.some((overlap) => overlap.identical && overlap.canonicalPresent);
  const visible = useSettingVisible(
    overlaps.length === 0 ? "" : "Extra copies",
    matching ? "Remove matching copies" : "",
    ...overlaps.flatMap((overlap) => [overlap.label, overlap.summary, fileName(overlap.copy)]),
  );
  if (!visible || overlaps.length === 0) {
    return null;
  }
  return (
    <div id="settings-sync-overlaps" className="flex flex-col gap-3 px-5 py-3">
      <div id="settings-sync-overlaps-heading" className="flex items-center justify-between gap-3">
        <div id="settings-sync-overlaps-label" className="text-sm text-zinc-200">
          Extra copies
        </div>
        {matching ? (
          <Button id="settings-sync-overlaps-clean" size="sm" disabled={resolving !== null} onClick={onClean}>
            Remove matching copies
          </Button>
        ) : null}
      </div>
      {overlaps.map((overlap) => {
        const slug = conflictSlug(overlap.id);
        const removable = overlap.identical && overlap.canonicalPresent;
        const missing = !overlap.canonicalPresent;
        return (
          <div id={`settings-sync-overlap-${slug}`} key={overlap.id} className="rounded-md border border-zinc-800 px-3 py-3">
            <div id={`settings-sync-overlap-${slug}-label`} className="text-sm text-zinc-100">
              {overlap.label}
            </div>
            <p id={`settings-sync-overlap-${slug}-file`} className="mt-1 text-xs text-zinc-500">
              {fileName(overlap.copy)}
            </p>
            <p id={`settings-sync-overlap-${slug}-summary`} className="mt-1 text-xs text-zinc-400">
              {overlap.summary}
            </p>
            <div id={`settings-sync-overlap-${slug}-actions`} className="mt-3 flex flex-wrap gap-2">
              {missing ? (
                <Button id={`settings-sync-overlap-${slug}-adopt`} size="sm" disabled={resolving !== null} onClick={() => onResolve(overlap.id, "adopt")}>
                  Use this copy
                </Button>
              ) : null}
              {removable ? (
                <Button id={`settings-sync-overlap-${slug}-remove`} size="sm" disabled={resolving !== null} onClick={() => onResolve(overlap.id, "mine")}>
                  Remove extra copy
                </Button>
              ) : null}
              {!missing && !removable ? (
                <>
                  <Button id={`settings-sync-overlap-${slug}-mine`} size="sm" disabled={resolving !== null} onClick={() => onResolve(overlap.id, "mine")}>
                    Keep this computer
                  </Button>
                  <Button id={`settings-sync-overlap-${slug}-theirs`} size="sm" disabled={resolving !== null} onClick={() => onResolve(overlap.id, "theirs")}>
                    Keep the other copy
                  </Button>
                  {overlap.canMerge ? (
                    <Button id={`settings-sync-overlap-${slug}-merge`} size="sm" disabled={resolving !== null} onClick={() => onResolve(overlap.id, "merge")}>
                      Merge
                    </Button>
                  ) : null}
                </>
              ) : null}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function SyncConflicts({
  conflicts,
  resolving,
  onResolve,
}: {
  conflicts: SyncConflict[];
  resolving: string | null;
  onResolve: (id: string, choice: "mine" | "theirs" | "merge") => void;
}) {
  const visible = useSettingVisible(
    "Conflicts",
    conflicts.length === 0 ? "No conflicts." : "",
    ...conflicts.flatMap((conflict) => [conflict.label, conflict.summary]),
  );
  if (!visible) {
    return null;
  }
  return (
    <div id="settings-sync-conflicts" className="flex flex-col gap-3 px-5 py-3">
      <div id="settings-sync-conflicts-label" className="text-sm text-zinc-200">
        Conflicts
      </div>
      {conflicts.length === 0 ? (
        <p id="settings-sync-conflicts-empty" className="text-xs text-zinc-500">
          No conflicts. When two computers change the same bookmarks, history, or settings, both copies show up here.
        </p>
      ) : (
        conflicts.map((conflict) => {
          const slug = conflictSlug(conflict.id);
          return (
            <div id={`settings-sync-conflict-${slug}`} key={conflict.id} className="rounded-md border border-zinc-800 px-3 py-3">
              <div id={`settings-sync-conflict-${slug}-label`} className="text-sm text-zinc-100">
                {conflict.label}
              </div>
              <p id={`settings-sync-conflict-${slug}-summary`} className="mt-1 text-xs text-zinc-400">
                {conflict.summary}
              </p>
              <div id={`settings-sync-conflict-${slug}-actions`} className="mt-3 flex flex-wrap gap-2">
                <Button
                  id={`settings-sync-conflict-${slug}-mine`}
                  size="sm"
                  disabled={resolving !== null}
                  onClick={() => onResolve(conflict.id, "mine")}
                >
                  Keep this computer
                </Button>
                <Button
                  id={`settings-sync-conflict-${slug}-theirs`}
                  size="sm"
                  disabled={resolving !== null}
                  onClick={() => onResolve(conflict.id, "theirs")}
                >
                  Keep the other copy
                </Button>
                {conflict.canMerge ? (
                  <Button
                    id={`settings-sync-conflict-${slug}-merge`}
                    size="sm"
                    disabled={resolving !== null}
                    onClick={() => onResolve(conflict.id, "merge")}
                  >
                    Merge
                  </Button>
                ) : null}
              </div>
            </div>
          );
        })
      )}
    </div>
  );
}

function SyncPath({
  folder,
  busy,
  locked,
  onError,
  onClear,
}: {
  folder: string;
  busy: boolean;
  locked: boolean;
  onError: (message: string | null) => void;
  onClear: () => void;
}) {
  const visible = useSettingVisible(folder, "Show in File Explorer", FILES_HINT, "Clear");
  if (!visible) {
    return null;
  }
  return (
    <div id="settings-sync-path" className="flex items-center justify-between gap-6 px-5 py-3">
      <div id="settings-sync-path-text" className="min-w-0">
        <button
          id="settings-sync-path-folder"
          type="button"
          title="Show in File Explorer"
          className="break-all text-left text-xs text-zinc-400 underline-offset-2 hover:text-sky-400 hover:underline"
          onClick={() => void showSyncFolder().catch((reason: unknown) => onError(String(reason)))}
        >
          {folder}
        </button>
        <div id="settings-sync-path-files" className="mt-1 text-xs text-zinc-500">
          {FILES_HINT}
        </div>
      </div>
      <Button id="settings-sync-clear" size="sm" variant="ghost" disabled={busy || locked} onClick={onClear}>
        Clear
      </Button>
    </div>
  );
}

function SyncError({ message }: { message: string }) {
  const visible = useSettingVisible(message);
  if (!visible) {
    return null;
  }
  return (
    <div id="settings-sync-error" className="px-5 py-3 text-sm text-red-300">
      {message}
    </div>
  );
}
