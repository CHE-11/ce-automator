import { useState } from "react";
import { ArrowUpRight, X } from "lucide-react";
import type { TabInfo } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { agentWindowName } from "@/lib/agent-tabs";
import { useAgentTabFrame } from "@/lib/use-agent-tab-frame";

type Props = {
  id: string;
  tab: TabInfo;
  visible: boolean;
  onClose: () => void;
  onShowTab: (tabId: number) => void;
};

export function AgentTabViewer({ id, tab, visible, onClose, onShowTab }: Props) {
  const [actualSize, setActualSize] = useState(false);
  const asleep = tab.sleeping || !tab.loaded;
  const { frame, error, retry } = useAgentTabFrame(tab.id, visible && !asleep);
  const title = tab.ephemeral ? "InPrivate tab" : tab.title || tab.site || "Tab";

  return (
    <Dialog
      id={id}
      title="Live tab view"
      open
      onClose={onClose}
      panelClassName="max-w-[1320px] max-h-[94vh]"
      bodyClassName="flex flex-col"
    >
      <div id={`${id}-content`} data-agent-popover className="flex min-h-0 flex-col gap-3">
        <div id={`${id}-info`} className="flex shrink-0 items-center gap-2 text-xs">
          {frame && <span id={`${id}-live`} className="shrink-0 font-medium text-emerald-400">Live</span>}
          <span id={`${id}-title-text`} className="min-w-0 flex-1 truncate text-zinc-300">{title} · {agentWindowName(tab)}</span>
          {frame && <span id={`${id}-size`} className="shrink-0 tabular-nums text-zinc-400">{frame.width} × {frame.height}</span>}
        </div>
        <div id={`${id}-stage`} className="min-h-0 overflow-auto rounded-md bg-black ring-1 ring-zinc-800">
          {frame ? (
            <img
              id={`${id}-image`}
              alt="Live view of the selected tab at agent resolution"
              src={frame.dataUrl}
              width={frame.width}
              height={frame.height}
              className={actualSize ? "mx-auto block h-auto max-w-none" : "mx-auto block h-auto max-h-[64vh] max-w-full object-contain"}
            />
          ) : (
            <div id={`${id}-status`} role="status" className="flex min-h-36 flex-col items-center justify-center gap-3 p-4 text-center text-xs text-zinc-400">
              {asleep ? "Show the tab to wake it and resume live view." : error || "Connecting to tab…"}
              {!asleep && error && <Button id={`${id}-retry`} size="sm" variant="outline" onClick={retry}>Retry</Button>}
            </div>
          )}
        </div>
        <div id={`${id}-actions`} className="flex shrink-0 flex-wrap items-center justify-end gap-2">
          {frame && (
            <Button id={`${id}-zoom`} size="sm" variant="outline" className="mr-auto" onClick={() => setActualSize((value) => !value)}>
              {actualSize ? "Fit to window" : "Actual size"}
            </Button>
          )}
          <Button id={`${id}-show`} size="sm" variant="outline" onClick={() => { onClose(); onShowTab(tab.id); }}>
            <ArrowUpRight id={`${id}-show-icon`} className="size-3.5" aria-hidden />
            Show tab
          </Button>
          <Button id={`${id}-close`} size="sm" variant="ghost" onClick={onClose}>
            <X id={`${id}-close-icon`} className="size-3.5" aria-hidden />
            Close
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
