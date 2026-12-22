import { useActivityRail } from "@/lib/useActivityRail";
import { DeskDriveButton } from "./DeskDriveButton";
import { Footprints, Globe, Settings } from "lucide-react";
import { useEffect, useEffectEvent, useRef } from "react";
import type { TabInfo } from "@type/browser";
import { activateTab, createTab, onStepsSaved } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

const buttons = {
  agent: ["Agent", null],
  browser: ["Browser", Globe],
  "steps-recorder": ["Steps Recorder", Footprints],
  settings: ["Settings", Settings],
} as const;

function activity(tab?: TabInfo) {
  const page = tab?.url.split(/[?#]/)[0];
  if (page === "ce://desk-drive") return "desk-drive";
  if (page === "ce://agent") return "agent";
  if (page === "ce://steps-recorder") return "steps-recorder";
  if (page === "ce://settings" || page === "ce://agent-ai-settings") return "settings";
  return "browser";
}

export function ActivityRail({ tabs, activeTab }: { tabs: TabInfo[]; activeTab?: TabInfo }) {
  const { order, marker, railProps, dragProps } = useActivityRail();
  const current = activity(activeTab);
  const lastBrowser = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (activeTab && current === "browser") lastBrowser.current = activeTab.id;
  }, [activeTab, current]);

  const showSavedRecording = useEffectEvent(() => select("steps-recorder"));
  useEffect(() => {
    let disposed = false;
    const subscription = onStepsSaved(() => {
      if (!disposed) showSavedRecording();
    });
    return () => {
      disposed = true;
      void subscription.then(unlisten => unlisten());
    };
  }, []);

  function select(target: ReturnType<typeof activity>) {
    if (target === "agent" && current === "agent") target = "browser";
    if (target === current) return;
    const matches = tabs.filter((tab) => activity(tab) === target);
    const tab = matches.find((item) => item.id === lastBrowser.current) ?? matches[0];
    if (tab) void activateTab(tab.id);
    else void createTab(target === "browser" ? "ce://newtab" : `ce://${target}`);
  }

  return (
    <nav id="activity-rail" aria-label="Activity" {...railProps}
      className="flex w-12 shrink-0 flex-col items-center gap-1 border-r border-zinc-800 bg-zinc-950 py-2">
      {order.map((id, index) => {
        const position = cn(
          "relative w-9 shrink-0",
          marker === index && "before:absolute before:inset-x-0 before:-top-[3px] before:h-0.5 before:bg-sky-400",
          marker === order.length && index === order.length - 1 &&
            "after:absolute after:inset-x-0 after:-bottom-[3px] after:h-0.5 after:bg-sky-400",
        );
        if (id === "spacer") {
          return <div id="activity-spacer" key={id} aria-hidden className={cn(position, "grow")} />;
        }
        const [label, Icon] = id === "deskdrive" ? [null, null] : buttons[id];
        return (
          <div id={`activity-slot-${id}`} key={id} className={position} {...dragProps(id)}>
            {id === "deskdrive" ? (
              <DeskDriveButton current={current === "desk-drive"} />
            ) : (
              <button
                id={`activity-${id}`}
                type="button"
                title={label ?? undefined}
                aria-label={label ?? undefined}
                aria-current={current === id ? "page" : undefined}
                className={cn(
                  "flex size-9 shrink-0 items-center justify-center rounded-lg text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100",
                  focusRing,
                  current === id && "bg-zinc-800 text-zinc-100",
                )}
                onClick={() => select(id)}
              >
                {Icon ? (
                  <Icon id={`activity-${id}-icon`} className="size-5" aria-hidden />
                ) : (
                  <img id="activity-agent-icon" src="/icon.png" alt="" className="size-6" draggable={false} />
                )}
              </button>
            )}
          </div>
        );
      })}
    </nav>
  );
}
