import { useRef } from "react";
import { Search, X } from "lucide-react";
import { cn } from "@/lib/cn";
import { inputClassName } from "./agent-styles";

type Props = {
  id: string;
  query: string;
  onQuery: (value: string) => void;
};

export function AgentTimelineSearch({ id, query, onQuery }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const clear = () => {
    onQuery("");
    input.current?.focus();
  };

  return (
    <div id={`${id}-toolbar-search-row`} className="flex flex-wrap items-center gap-1.5">
      <div id={`${id}-search-field`} className="relative min-w-0 flex-[1_1_12rem]">
        <Search id={`${id}-search-icon`} className="pointer-events-none absolute left-2 top-1/2 size-3 -translate-y-1/2 text-zinc-500" aria-hidden />
        <input
          id={`${id}-search-input`}
          ref={input}
          autoFocus
          data-agent-edit
          type="text"
          className={cn(inputClassName, "h-7 py-0.5 pl-6.5 pr-6 text-xs")}
          placeholder="Search steps…"
          aria-label="Search timeline steps"
          value={query}
          onChange={(event) => onQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              clear();
            }
          }}
        />
        {query && (
          <button
            id={`${id}-search-clear`}
            type="button"
            data-agent-edit
            aria-label="Clear search"
            className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-zinc-400 hover:text-zinc-200"
            onClick={clear}
          >
            <X id={`${id}-search-clear-icon`} className="size-3" aria-hidden />
          </button>
        )}
      </div>
    </div>
  );
}
