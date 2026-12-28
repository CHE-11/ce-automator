import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import type { AuditEntry } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { agentAuditImage } from "@/lib/browser-client";
import { formatClock } from "./agent-styles";

type Props = {
  id: string;
  entry: AuditEntry;
  onClose: () => void;
};

export function AgentAuditImage({ id, entry, onClose }: Props) {
  const [image, setImage] = useState<string | null>(null);
  const [message, setMessage] = useState("Loading screenshot…");
  const [actualSize, setActualSize] = useState(false);
  const screen = entry.action === "look_screen";

  useEffect(() => {
    if (!entry.imageId) return;
    let closed = false;
    void agentAuditImage(entry.imageId).then((data) => {
      if (closed) return;
      if (data) setImage(data);
      else setMessage("This screenshot is no longer available.");
    }).catch(() => {
      if (!closed) setMessage("Could not load this screenshot. Close and reopen it to try again.");
    });
    return () => { closed = true; };
  }, [entry.imageId]);

  return createPortal(
    <Dialog
      id={id}
      title={`${screen ? "Screen" : "Page"} screenshot · ${formatClock(entry.at)}`}
      open
      onClose={onClose}
      panelClassName="max-w-[1320px] max-h-[94vh]"
    >
      <div id={`${id}-content`} data-agent-popover className="flex flex-col gap-3">
        {image ? (
          <div id={`${id}-stage`} className="max-h-[68vh] overflow-auto rounded-md bg-black ring-1 ring-zinc-800">
            <img
              id={`${id}-image`}
              src={image}
              alt={`What the agent saw during ${entry.action} at ${formatClock(entry.at)}`}
              className={actualSize ? "mx-auto block max-w-none" : "mx-auto block max-h-[68vh] max-w-full object-contain"}
            />
          </div>
        ) : (
          <p id={`${id}-status`} role="status" className="py-6 text-center text-xs text-zinc-400">{message}</p>
        )}
        <div id={`${id}-actions`} className="flex flex-wrap items-center justify-end gap-2">
          {image && (
            <Button id={`${id}-zoom`} className="mr-auto" size="sm" variant="outline" onClick={() => setActualSize((value) => !value)}>
              {actualSize ? "Fit to window" : "Actual size"}
            </Button>
          )}
          <Button id={`${id}-close`} size="sm" variant="ghost" onClick={onClose}>Close</Button>
        </div>
      </div>
    </Dialog>,
    document.body,
  );
}
