import { AudioLines, Monitor, MousePointer2 } from "lucide-react";
import { Toggle } from "@/components/Toggle";
import { cn } from "@/lib/cn";
import { editRoute, routeFields } from "@/lib/deskDriveRoutes";
import { DeskDriveSelect, field } from "./DeskDriveControls";

const groups = [
  {
    id: "speech", title: "Speech detection", icon: AudioLines,
    items: [
      { key: "interrupt", label: "Interrupt replies", help: "Start speaking to cut off a spoken reply." },
      { key: "commands", label: "Voice shortcuts", help: "Say “pause”, “resume” or “stop” to control DeskDrive directly." },
      { key: "adaptive", label: "Adapt to background noise", help: "Raise the threshold in noisy rooms to avoid false starts." },
      { key: "sensitivity", label: "Speech threshold", help: "Choose 150–2,500. Lower values pick up quieter voices.", min: 150, max: 2500 },
      { key: "onset_ms", label: "Speech start", help: "Require 30–300 ms of speech to ignore brief sounds.", min: 30, max: 300 },
      { key: "endpoint_ms", label: "End of speech", help: "Wait 150–1,200 ms after speech stops. Set 0 for the model default.", min: 0, max: 1200 },
    ],
  },
  {
    id: "actions", title: "Desktop actions", icon: MousePointer2,
    items: [
      { key: "validate_clicks", label: "Check before clicking", help: "Skip the click if the target area has changed." },
      { key: "automation", label: "Find controls by name", help: "Use Windows UI Automation to locate buttons and other controls." },
      { key: "cache_ms", label: "Remember control locations", help: "Keep locations for up to 2,000 ms. Set 0 to check every time.", min: 0, max: 2000 },
      { key: "sequence", label: "Actions per sequence", help: "Limit each group to 1–8 actions in the same window.", min: 1, max: 8 },
      { key: "pace_ms", label: "Action delay", help: "Wait 0–500 ms before each action to give apps time to respond.", min: 0, max: 500 },
      { key: "glide_ms", label: "Pointer glide", help: "Move the pointer over 0–200 ms. Set 0 for an instant move.", min: 0, max: 200 },
    ],
  },
  {
    id: "capture", title: "Screen capture", icon: Monitor,
    items: [
      { key: "region", label: "Capture area", help: "Choose All displays to send a separate image for each monitor. Gemini Live starts with the active monitor and sends up to one image per second.",
        options: [[0, "All displays"], [1, "Active monitor"], [2, "Active window"], [3, "Pointer region"]] },
      { key: "resolution", label: "Maximum resolution", help: "Native resolution preserves screen detail. Choose a smaller limit for the longest edge of each image to reduce bandwidth.",
        options: [[0, "Native"], [768, "768 px"], [1024, "1,024 px"], [1536, "1,536 px"]] },
      { key: "reuse", label: "Reuse unchanged images", help: "Skip processing the same screenshot again when nothing has changed." },
    ],
  },
] as const;

export function PerformanceSettings({ source, change }: { source: string; change: (next: string) => void }) {
  const fields = routeFields(source).filter(entry => entry.section === "performance");
  return (
    <div id="desk-drive-fields-performance" className="@container/performance">
      <div id="desk-drive-performance-groups" className="grid gap-4 @min-[44rem]/performance:grid-cols-2">
        {groups.map(({ id: group, title, icon: Icon, items }) => (
          <section id={`desk-drive-performance-${group}`} key={group} aria-labelledby={`desk-drive-${group}-title`}
            className={cn("min-w-0 rounded-xl border border-zinc-800 bg-zinc-900/60 px-4 sm:px-5",
              group === "capture" && "col-span-full")}>
            <h2 id={`desk-drive-${group}-title`} className="flex items-center gap-2.5 border-b border-zinc-800 py-4 font-semibold text-white">
              <Icon id={`desk-drive-${group}-icon`} aria-hidden className="size-4 text-[#9c9bff]" />
              {title}
            </h2>
            <div id={`desk-drive-${group}-options`} className="@container divide-y divide-white/[0.06]">
              {items.map(item => {
                const entry = fields.find(field => field.key === item.key);
                if (!entry) return null;
                const id = "desk-drive-field-" + entry.index;
                const update = (value: string) => change(editRoute(source, entry.index, item.key, value, false));
                const props = { id, "aria-describedby": id + "-help" };
                const ms = item.key.endsWith("_ms");
                const checked = entry.value === "true";
                return (
                  <div id={id + "-row"} key={item.key} className={cn("flex items-center justify-between gap-3 py-3",
                    group !== "capture" && "@min-[44rem]/performance:min-h-20",
                    "options" in item && "flex-col items-stretch @min-[26rem]:flex-row @min-[26rem]:items-center")}>
                    <div id={id + "-copy"} className="min-w-0">
                      <label id={id + "-label"} htmlFor={id} className="block cursor-pointer text-[13px] font-medium text-zinc-100">
                        {item.label}{ms && <span id={id + "-unit"} className="sr-only"> (milliseconds)</span>}
                      </label>
                      <p id={id + "-help"} className="mt-1 text-xs leading-4 text-zinc-400">{item.help}</p>
                    </div>
                    {"options" in item ? (
                      <div id={id + "-picker"} className="shrink-0 @min-[26rem]:w-40">
                        <DeskDriveSelect {...props} value={entry.value} onChange={event => update(event.target.value)}>
                          {item.options.map(([value, label]) => (
                            <option id={id + "-" + value} key={value} value={value}>{label}</option>
                          ))}
                        </DeskDriveSelect>
                      </div>
                    ) : "min" in item ? (
                      <div id={id + "-value"} className="flex shrink-0 items-center gap-1.5">
                        <input id={id} aria-describedby={id + "-help"} type="number" min={item.min} max={item.max} value={entry.value}
                          onChange={event => {
                            const next = event.target.value;
                            if (/^\d*$/.test(next)) update(next || "0");
                          }} className={cn(field, "px-2 tabular-nums", ms ? "w-20" : "w-[6.375rem]")} />
                        {ms && <span id={id + "-suffix"} aria-hidden className="text-xs text-zinc-400">ms</span>}
                      </div>
                    ) : (
                      <Toggle {...props} checked={checked} onChange={value => update(String(value))}
                        className={cn(checked && "bg-[#8178ec] hover:bg-[#918aff]")} />
                    )}
                  </div>
                );
              })}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
