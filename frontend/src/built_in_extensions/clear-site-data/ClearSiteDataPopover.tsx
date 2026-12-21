import { useEffect, useRef, useState } from "react";
import { Check, Cookie, LoaderCircle, TriangleAlert } from "lucide-react";
import { Button } from "@/components/Button";
import { PopupFrame } from "@/components/PopupFrame";
import { clearSiteData, closeThisPopup, siteInfo } from "@/lib/browser-client";
import { formatBytes } from "@/lib/format";
import type { SiteDataCleared, SiteInfo } from "@type/browser";
import { siteHost } from "../clear-cache/ClearCacheButton";
import { readPopoverTab } from "../shared";

const CLOSE_AFTER_MS = 1400;

const REMOVED_ITEMS = [
  { id: "cookies", text: "Cookies for this site and its subdomains" },
  { id: "storage", text: "Local and session storage, IndexedDB and Cache Storage" },
  { id: "workers", text: "Service workers and cached files" },
];

type ClearSiteDataPopoverProps = {
  params: URLSearchParams;
};

function reasonText(reason: unknown) {
  if (typeof reason === "string" && reason.trim()) {
    return reason;
  }
  if (reason instanceof Error && reason.message) {
    return reason.message;
  }
  return "Couldn't clear data for this site.";
}

function usageText(info: SiteInfo | null) {
  if (!info || info.cookies === null) {
    return "";
  }
  const cookies = `${info.cookies} ${info.cookies === 1 ? "cookie" : "cookies"}`;
  return info.storageBytes !== null ? `${cookies} and ${formatBytes(info.storageBytes)} stored` : cookies;
}

function clearedText(result: SiteDataCleared) {
  return `Removed ${result.cookies} ${result.cookies === 1 ? "cookie" : "cookies"} and stored data for ${result.site}.`;
}

/** Confirms, then removes cookies, storage, service workers and caches for the site in a tab. */
export function ClearSiteDataPopover({ params }: ClearSiteDataPopoverProps) {
  const tab = readPopoverTab(params);
  const host = siteHost(tab.url);
  const [info, setInfo] = useState<SiteInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<SiteDataCleared | null>(null);
  const [error, setError] = useState("");
  const closeTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    let active = true;
    if (Number.isFinite(tab.id) && host) {
      void siteInfo(tab.id)
        .then((next) => {
          if (active) {
            setInfo(next);
          }
        })
        .catch(() => undefined);
    }
    return () => {
      active = false;
      window.clearTimeout(closeTimer.current);
    };
  }, [tab.id, host]);

  const cancel = () => {
    if (!busy) {
      void closeThisPopup();
    }
  };

  const confirm = () => {
    if (busy || result || !host || !Number.isFinite(tab.id)) {
      return;
    }
    setBusy(true);
    setError("");
    void clearSiteData(tab.id)
      .then((cleared) => {
        setResult(cleared);
        closeTimer.current = window.setTimeout(() => void closeThisPopup(), CLOSE_AFTER_MS);
      })
      .catch((reason: unknown) => setError(reasonText(reason)))
      .finally(() => setBusy(false));
  };

  const usage = usageText(info);

  return (
    <PopupFrame id="clear-site-data" width={360} role="dialog" labelledBy="clear-site-data-title">
      <div id="clear-site-data-body" className="flex flex-col gap-3 p-4">
        <div id="clear-site-data-heading" className="flex items-center gap-2">
          {result ? (
            <Check id="clear-site-data-icon" className="size-4 shrink-0 text-emerald-400" aria-hidden />
          ) : (
            <Cookie id="clear-site-data-icon" className="size-4 shrink-0 text-amber-400" aria-hidden />
          )}
          <h2 id="clear-site-data-title" className="text-sm font-medium text-zinc-100">
            {result ? "Site data cleared" : "Clear site data?"}
          </h2>
        </div>
        <p id="clear-site-data-host" className="break-all text-sm font-medium text-zinc-100">
          {host ?? "This page has no site data."}
        </p>
        {result ? (
          <p id="clear-site-data-result" className="text-sm leading-relaxed text-zinc-400">
            {clearedText(result)} The page is reloading.
          </p>
        ) : (
          <>
            {usage ? (
              <p id="clear-site-data-usage" className="text-xs text-zinc-500">
                This page uses {usage}.
              </p>
            ) : null}
            <ul id="clear-site-data-items" className="flex list-disc flex-col gap-1 pl-5 text-sm text-zinc-300">
              {REMOVED_ITEMS.map((item) => (
                <li id={`clear-site-data-item-${item.id}`} key={item.id}>
                  {item.text}
                </li>
              ))}
            </ul>
            <p id="clear-site-data-warning" className="flex items-start gap-2 text-xs leading-relaxed text-amber-300">
              <TriangleAlert id="clear-site-data-warning-icon" className="mt-0.5 size-3.5 shrink-0" aria-hidden />
              <span id="clear-site-data-warning-text">You'll be signed out of this site and lose its saved preferences. This can't be undone.</span>
            </p>
          </>
        )}
        {error ? (
          <p id="clear-site-data-error" className="text-xs text-red-300">
            {error}
          </p>
        ) : null}
        {result ? null : (
          <div id="clear-site-data-actions" className="flex justify-end gap-2">
            <Button id="clear-site-data-cancel" size="sm" variant="ghost" disabled={busy} autoFocus onClick={cancel}>
              Cancel
            </Button>
            <Button id="clear-site-data-confirm" size="sm" variant="destructive" disabled={busy || !host} onClick={confirm}>
              {busy ? <LoaderCircle id="clear-site-data-confirm-spinner" className="size-3.5 animate-spin" aria-hidden /> : null}
              {busy ? "Clearing" : "Clear data"}
            </Button>
          </div>
        )}
      </div>
    </PopupFrame>
  );
}
