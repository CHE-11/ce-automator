import { Footprints, Globe, Settings } from "lucide-react";
import { useEffect, useEffectEvent, useRef } from "react";
import type { TabInfo } from "@type/browser";
import { activateTab, createTab, onStepsSaved } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

function activity(tab?: TabInfo) {
  const page = tab?.url.split(/[?#]/)[0];
  if (page === "ce://agent") return "agent";
  if (page === "ce://steps-recorder") return "steps-recorder";
  if (page === "ce://settings") return "settings";
  return "browser";
}

export function ActivityRail({ tabs, activeTab }: { tabs: TabInfo[]; activeTab?: TabInfo }) {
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
    <nav id="activity-rail" aria-label="Activity" className="flex w-12 shrink-0 flex-col items-center gap-1 border-r border-zinc-800 bg-zinc-950 py-2">
      {([
        ["agent", "Agent", null],
        ["browser", "Browser", Globe],
        ["steps-recorder", "Steps Recorder", Footprints],
        ["settings", "Settings", Settings],
      ] as const).map(([id, label, Icon]) => (
        <button
          id={`activity-${id}`}
          key={id}
          type="button"
          title={label}
          aria-label={label}
          aria-current={current === id ? "page" : undefined}
          className={cn(
            "flex size-9 shrink-0 items-center justify-center rounded-lg text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100",
            focusRing,
            current === id && "bg-zinc-800 text-zinc-100",
            id === "settings" && "mt-auto",
          )}
          onClick={() => select(id)}
        >
          {Icon ? (
            <Icon id={`activity-${id}-icon`} className="size-5" aria-hidden />
          ) : (
            <img id="activity-agent-icon" src="/icon.png" alt="" className="size-6" draggable={false} />
          )}
        </button>
      ))}
    </nav>
  );
}
