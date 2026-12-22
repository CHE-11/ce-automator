import { cn } from "@/lib/cn";
import { useInputLevels, useMicrophones } from "@/lib/useDeskDrive";

export function MicrophoneChips({ value, onChange }: {
  value: string;
  onChange: (id: string) => void;
}) {
  const devices = useMicrophones();
  const levels = useInputLevels();
  return (
    <fieldset id="desk-drive-input" className="min-w-0">
      <legend id="desk-drive-input-label" className="mb-2">Microphone</legend>
      <div id="desk-drive-input-options" className="flex flex-wrap gap-2">
        {[[ "", "System microphone" ], ...devices].map(([id, name], index) => {
          const key = "desk-drive-input-" + (index ? index - 1 : "default");
          const peak = levels?.[id.replace(/^wasapi:/i, "")];
          // Give quiet sounds a visible range without moving the chip text.
          const fill = Math.sqrt(peak ?? 0) * 100;
          return (
            <label id={key + "-label"} key={id} className="relative min-w-0 max-w-full">
              <input id={key} type="radio" name="microphone" className="peer sr-only"
                value={id} checked={id === value} onChange={() => onChange(id)} />
              <span id={key + "-chip"} className={cn(
                "relative block cursor-pointer overflow-hidden rounded-full border border-zinc-700 px-3 py-1.5 text-[13px] font-medium hover:bg-white/5",
                "peer-checked:border-[#9c9bff] peer-checked:bg-[#8178ec]/20 peer-checked:text-white",
                "peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-[#9c9bff] peer-disabled:opacity-50",
              )}>
                <span id={key + "-level"} aria-hidden className="absolute inset-0 origin-left bg-emerald-400/35 transition-transform duration-100 motion-reduce:transition-none"
                  style={{ transform: `scaleX(${fill / 100})` }} />
                <span id={key + "-name"} className="relative break-words">
                  {name}{levels && peak === undefined && " · Meter unavailable"}
                </span>
              </span>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}
