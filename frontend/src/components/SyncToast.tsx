import { useEffect, useState } from "react";
import type { SyncConflict, SyncStatus } from "../../../types/browser";
import { cleanSyncOverlaps, createTab, listSyncConflicts, onSyncConflicts, onSyncStatus, syncStatus } from "../lib/browser-client";
import { Button } from "./Button";

function fileName(path: string) {
  return path.split(/[/\\]/).pop() ?? path;
}

function overlapMessage(overlaps: SyncConflict[]) {
  if (overlaps.length === 1) {
    return `Sync created an extra copy: ${fileName(overlaps[0].copy)}.`;
  }
  return `Sync created ${overlaps.length} extra copies.`;
}

export function SyncToast() {
  const [error, setError] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [overlaps, setOverlaps] = useState<SyncConflict[]>([]);
  const [dismissedOverlaps, setDismissedOverlaps] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [cleanError, setCleanError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    const apply = (status: SyncStatus) => {
      if (disposed) {
        return;
      }
      const next = status.saveError ? status.error : null;
      setError(next);
      if (!next) {
        setDismissed(null);
      }
    };
    void syncStatus().then(apply).catch(() => undefined);
    const unlisten = onSyncStatus(apply);
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    const apply = (items: SyncConflict[]) => {
      if (!disposed) {
        setOverlaps(items.filter((item) => item.copy));
      }
    };
    void listSyncConflicts().then(apply).catch(() => undefined);
    const unlisten = onSyncConflicts(apply);
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const overlapKey = overlaps
    .map((item) => item.copy)
    .sort()
    .join("\n");

  useEffect(() => {
    setDismissedOverlaps((current) => (current === overlapKey ? current : null));
    setCleanError(null);
  }, [overlapKey]);

  const showError = Boolean(error) && error !== dismissed;
  const showOverlaps = overlaps.length > 0 && dismissedOverlaps !== overlapKey;
  const matching = overlaps.every((item) => item.identical && item.canonicalPresent);

  return (
    <>
      {showError ? (
        <div id="sync-toast" role="status" className="flex items-start gap-3 border-t border-red-900 bg-red-950 px-3 py-2 text-xs text-red-200">
          <p id="sync-toast-message" className="min-w-0 flex-1">
            Sync save error: {error}
          </p>
          <Button
            id="sync-toast-dismiss"
            variant="link"
            size="xs"
            aria-label="Dismiss sync error"
            className="shrink-0 text-red-300 hover:text-red-100"
            onClick={() => setDismissed(error)}
          >
            Dismiss
          </Button>
        </div>
      ) : null}
      {showOverlaps ? (
        <div id="sync-overlap-toast" role="status" className="flex items-start gap-3 border-t border-amber-900 bg-amber-950 px-3 py-2 text-xs text-amber-100">
          <p id="sync-overlap-toast-message" className="min-w-0 flex-1">
            {cleanError ?? overlapMessage(overlaps)}
          </p>
          {matching ? (
            <Button
              id="sync-overlap-toast-clean"
              variant="link"
              size="xs"
              disabled={working}
              className="shrink-0 text-amber-200 hover:text-amber-50"
              onClick={() => {
                setWorking(true);
                setCleanError(null);
                void cleanSyncOverlaps()
                  .catch((reason: unknown) => setCleanError(reason instanceof Error ? reason.message : String(reason)))
                  .finally(() => setWorking(false));
              }}
            >
              Clean up
            </Button>
          ) : (
            <Button
              id="sync-overlap-toast-review"
              variant="link"
              size="xs"
              className="shrink-0 text-amber-200 hover:text-amber-50"
              onClick={() => void createTab("ce://settings?focus=settings-sync")}
            >
              Review
            </Button>
          )}
          <Button
            id="sync-overlap-toast-dismiss"
            variant="link"
            size="xs"
            aria-label="Dismiss sync overlap"
            className="shrink-0 text-amber-300 hover:text-amber-100"
            onClick={() => setDismissedOverlaps(overlapKey)}
          >
            Dismiss
          </Button>
        </div>
      ) : null}
    </>
  );
}
