import { useRef, useState } from "react";
import { ChevronDown } from "lucide-react";
import { cn } from "@/lib/cn";
import { useDismiss } from "@/lib/use-dismiss";
import { inputClass } from "../../SettingsControls";

export function GatewayFilter({ name, label, value, options, onChange }: {
  name: string;
  label: string;
  value: string[];
  options: Record<string, string>;
  onChange: (next: string[]) => void;
}) {
  const id = `gateway-filter-${name}`;
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [above, setAbove] = useState(false);
  const [search, setSearch] = useState("");
  const close = () => {
    setOpen(false);
    setSearch("");
  };
  useDismiss(root, open, close);
  const entries = Object.entries(options);
  const matches = entries.filter(([, title]) => title.toLowerCase().includes(search.trim().toLowerCase()));
  const selected = value.map((key) => options[key] ?? key);
  const summary = selected.join(name === "group" ? " / " : ", ") || (name === "group" ? "No grouping" : "Any");

  return (
    <div
      id={`${id}-field`}
      ref={root}
      className="relative min-w-0 text-xs"
      onBlur={(event) => {
        // A label click can briefly blur the trigger before its checkbox receives focus.
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) close();
      }}
      onKeyDown={(event) => {
        if (open && event.key === "Escape") {
          event.stopPropagation();
          close();
          trigger.current?.focus();
        }
      }}
    >
      <label id={`${id}-label`} htmlFor={id} className="mb-1 block text-zinc-400">{label}</label>
      <button
        id={id}
        type="button"
        ref={trigger}
        aria-expanded={open}
        aria-controls={open ? `${id}-choices` : undefined}
        aria-label={`${label}, ${summary}`}
        title={summary}
        className={cn(inputClass, "flex items-center gap-1.5 text-left text-xs hover:border-zinc-500",
          value.length > 0 && "border-sky-800 bg-sky-950/40 text-sky-200")}
        onClick={(event) => {
          if (open) return close();
          const rect = event.currentTarget.getBoundingClientRect();
          setAbove(window.innerHeight - rect.bottom < 280 && rect.top > window.innerHeight - rect.bottom);
          setOpen(true);
        }}
      >
        <span id={`${id}-value`} className="min-w-0 flex-1 truncate">{summary}</span>
        {value.length > 1 && <span id={`${id}-count`} className="rounded bg-sky-900 px-1.5">{value.length}</span>}
        <ChevronDown id={`${id}-icon`} className={cn("size-3.5 shrink-0", open && "rotate-180")} aria-hidden />
      </button>
      {open && (
        <div
          id={`${id}-choices`}
          role="group"
          aria-labelledby={`${id}-label`}
          className={cn("absolute inset-x-0 z-20 flex max-h-[min(17rem,42vh)] flex-col rounded-md border border-zinc-700 bg-zinc-900 p-1 shadow-xl",
            above ? "bottom-9" : "top-full mt-1")}
        >
          {entries.length > 10 && (
            <input id={`${id}-search`} type="search" aria-label={`Search ${label}`} placeholder="Search…" className={cn(inputClass, "mb-1 shrink-0 text-xs")}
              value={search} onChange={(event) => setSearch(event.target.value)} />
          )}
          <div id={`${id}-items`} className="min-h-0 overflow-y-auto overscroll-contain">
            {matches.map(([key, title]) => {
              const checked = value.includes(key);
              const option = `${id}-option-${encodeURIComponent(key)}`;
              return (
                <label id={`${option}-label`} key={key} className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-zinc-200 hover:bg-zinc-800 focus-within:bg-zinc-800">
                  <input id={option} type="checkbox" className="shrink-0 accent-sky-500" checked={checked}
                    onChange={() => onChange(checked ? value.filter((item) => item !== key) : [...value, key])} />
                  {title}
                </label>
              );
            })}
            {!matches.length && <p id={`${id}-empty`} className="p-2 text-zinc-400">No matches</p>}
          </div>
          <button id={`${id}-clear`} type="button" className="border-t border-zinc-700 p-1.5 text-left text-sky-300 hover:bg-zinc-800"
            onClick={() => { onChange([]); setSearch(""); }}>Clear selection</button>
        </div>
      )}
    </div>
  );
}
