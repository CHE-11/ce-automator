import { useState } from "react";
import { TriangleAlert } from "lucide-react";
import { Button } from "@/components/Button";
import { PopupFrame } from "@/components/PopupFrame";
import { closeThisPopup, createTab, navigate, noteTyped } from "@/lib/browser-client";

type HttpConfirmProps = {
  params: URLSearchParams;
};

/** Lets the user choose the scheme before HTTPS-only rewrites an HTTP visit. */
export function HttpConfirm({ params }: HttpConfirmProps) {
  const url = params.get("url") ?? "";
  const id = Number(params.get("id"));
  const fresh = params.get("new") === "1";
  const background = params.get("background") === "1";
  const typed = params.get("typed") === "1";
  const [busy, setBusy] = useState(false);
  const httpsUrl = url.startsWith("http://") ? `https://${url.slice("http://".length)}` : "";

  const stay = () => {
    if (!busy) {
      void closeThisPopup();
    }
  };

  const go = (secure: boolean) => {
    const destination = secure ? httpsUrl : url;
    if (busy || !destination) {
      return;
    }
    setBusy(true);
    if (typed) {
      void noteTyped(destination);
    }
    const work = fresh || !Number.isFinite(id)
      ? createTab(destination, background, undefined, !secure)
      : navigate(id, destination, !secure);
    void work.finally(() => closeThisPopup());
  };

  return (
    <PopupFrame id="http-confirm" width={380} role="dialog" labelledBy="http-confirm-title">
      <div id="http-confirm-body" className="flex flex-col gap-3 p-4">
        <div id="http-confirm-heading" className="flex items-center gap-2">
          <TriangleAlert id="http-confirm-icon" className="size-4 shrink-0 text-amber-400" aria-hidden />
          <h2 id="http-confirm-title" className="text-sm font-medium text-zinc-100">
            Choose how to open this site
          </h2>
        </div>
        <p id="http-confirm-url" className="break-all text-sm font-medium text-zinc-100">
          {url || "This address"}
        </p>
        <p id="http-confirm-detail" className="text-sm leading-relaxed text-zinc-400">
          HTTPS encrypts the connection. If this site only supports HTTP, choose HTTP to open it without encryption. Other pages on that site stay on HTTP until you quit.
        </p>
        <div id="http-confirm-actions" className="flex justify-end gap-2">
          <Button id="http-confirm-cancel" size="sm" variant="ghost" disabled={busy} onClick={stay}>
            Cancel
          </Button>
          <Button id="http-confirm-continue" size="sm" variant="destructive" disabled={busy || !url} onClick={() => go(false)}>
            Go to HTTP site
          </Button>
          <Button id="http-confirm-https" size="sm" className="bg-green-700 text-white hover:bg-green-600" disabled={busy || !httpsUrl} autoFocus onClick={() => go(true)}>
            Go to HTTPS site
          </Button>
        </div>
      </div>
    </PopupFrame>
  );
}
