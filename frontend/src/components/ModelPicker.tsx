import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "@/lib/cn";
import { useSettings } from "@/lib/use-browser";
import { formatPrice, useModelCatalog, useModelPrice } from "@/lib/use-model-prices";

type Props = {
  id: string;
  /** Blank uses the model from Settings. */
  value: string;
  onChange: (model: string) => void;
};

type Choice = { value: string; label: string; detail: string; price: string };

/** The provider's model from Settings, which a blank choice uses. */
function useSettingsModel() {
  const settings = useSettings();
  const provider = settings?.aiProvider ?? "";
  const model = settings?.aiProviders[provider as keyof typeof settings.aiProviders]?.model?.trim() ?? "";
  return model || (provider === "local" ? "llama3.2" : "");
}

/** Model button that opens a searchable list below it, inside the popover. */
export function ModelPicker({ id, value, onChange }: Props) {
  const fallback = useSettingsModel();
  const { models, prices, loading } = useModelCatalog();
  const fallbackPrice = useModelPrice(fallback);
  const selectedPrice = useModelPrice(value || fallback);
  const input = useRef<HTMLInputElement>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);

  useEffect(() => {
    if (open) {
      input.current?.focus();
    }
  }, [open]);

  useEffect(() => {
    if (open) {
      document.getElementById(`${id}-option-${highlight}`)?.scrollIntoView({ block: "nearest" });
    }
  }, [highlight, id, open]);

  const needle = query.trim().toLowerCase();
  const listed = value && !models.includes(value) ? [value, ...models] : models;
  const choices: Choice[] = [
    ...(needle ? [] : [{ value: "", label: "Default", detail: fallback || "Model from Settings", price: formatPrice(fallbackPrice) }]),
    ...listed
      .filter((model) => !needle || model.toLowerCase().includes(needle))
      .map((model) => ({ value: model, label: model, detail: "", price: formatPrice(prices[model]) })),
  ];
  const typed = query.trim();
  if (typed && !listed.some((model) => model.toLowerCase() === typed.toLowerCase())) {
    choices.push({ value: typed, label: `Use “${typed}”`, detail: "A model id from your provider", price: "" });
  }
  const active = choices.length > 0 ? Math.min(highlight, choices.length - 1) : 0;

  const close = () => {
    setOpen(false);
    setQuery("");
  };

  const pick = (choice: Choice) => {
    onChange(choice.value);
    close();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setHighlight((active + (event.key === "ArrowDown" ? 1 : choices.length - 1)) % Math.max(1, choices.length));
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (choices[active]) {
        pick(choices[active]);
      }
    } else if (event.key === "Escape") {
      event.preventDefault();
      close();
    }
  };

  const shown = value || fallback;
  return (
    <div id={id} className="flex min-h-0 min-w-0 flex-col gap-1">
      <button
        id={`${id}-button`}
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        className={cn(
          "flex h-8 w-full shrink-0 items-center gap-2 rounded-lg bg-zinc-800 px-2.5 text-left text-xs hover:bg-zinc-700",
          open && "ring-1 ring-sky-500",
        )}
        onClick={() => {
          if (open) {
            close();
          } else {
            setHighlight(0);
            setOpen(true);
          }
        }}
      >
        <span id={`${id}-button-name`} className="min-w-0 flex-1 truncate text-zinc-100">
          {shown || "No model set"}
          {!value ? (
            <span id={`${id}-button-default`} className="ml-1.5 text-zinc-500">
              (default)
            </span>
          ) : null}
        </span>
        {formatPrice(selectedPrice) ? (
          <span id={`${id}-button-price`} className="shrink-0 text-[11px] text-emerald-400/90 tabular-nums">
            {formatPrice(selectedPrice)}
          </span>
        ) : null}
        <ChevronDown id={`${id}-button-chevron`} aria-hidden className={cn("size-3.5 shrink-0 text-zinc-500", open && "rotate-180")} />
      </button>
      {open ? (
        <div id={`${id}-panel`} className="flex flex-col overflow-hidden rounded-lg border border-zinc-700 bg-zinc-950">
          <div id={`${id}-heading`} className="flex justify-between border-b border-zinc-800 px-2.5 py-1 text-[10px] text-zinc-500">
            <span id={`${id}-heading-model`}>Model</span>
            <span id={`${id}-heading-price`}>$ per 1M tokens · in / out</span>
          </div>
          <input
            id={`${id}-input`}
            ref={input}
            role="combobox"
            aria-expanded={open}
            aria-controls={`${id}-list`}
            aria-autocomplete="list"
            aria-label="Search models"
            spellCheck={false}
            placeholder="Search models or type an id"
            className="h-8 w-full shrink-0 border-b border-zinc-800 bg-transparent px-2.5 text-xs text-zinc-100 outline-none placeholder:text-zinc-500"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setHighlight(0);
            }}
            onKeyDown={onKeyDown}
          />
          <ul id={`${id}-list`} role="listbox" aria-label="Models" className="max-h-56 overflow-y-auto p-1">
            {choices.map((choice, index) => (
              <li id={`${id}-option-${index}`} key={`${choice.value}-${index}`} role="option" aria-selected={choice.value === value}>
                <button
                  id={`${id}-option-${index}-button`}
                  type="button"
                  className={cn("flex w-full items-center gap-2 rounded px-1.5 py-1 text-left", index === active ? "bg-zinc-800" : "hover:bg-zinc-800/60")}
                  onMouseDown={(event) => event.preventDefault()}
                  onMouseEnter={() => setHighlight(index)}
                  onClick={() => pick(choice)}
                >
                  <Check id={`${id}-option-${index}-check`} aria-hidden className={cn("size-3 shrink-0 text-sky-400", choice.value !== value && "invisible")} />
                  <span id={`${id}-option-${index}-body`} className="min-w-0 flex-1">
                    <span id={`${id}-option-${index}-label`} className="block truncate text-xs text-zinc-100">
                      {choice.label}
                    </span>
                    {choice.detail ? (
                      <span id={`${id}-option-${index}-detail`} className="block truncate text-[10px] text-zinc-500">
                        {choice.detail}
                      </span>
                    ) : null}
                  </span>
                  <span id={`${id}-option-${index}-price`} className={cn("shrink-0 text-[11px] tabular-nums", choice.price ? "text-emerald-400/90" : "text-zinc-600")}>
                    {choice.price || (choice.value && !loading ? "—" : "")}
                  </span>
                </button>
              </li>
            ))}
            {choices.length === 0 && !loading ? (
              <li id={`${id}-empty`} className="px-2 py-1.5 text-[11px] text-zinc-500">
                No models
              </li>
            ) : null}
            {loading ? (
              <li id={`${id}-loading`} className="px-2 py-1.5 text-[11px] text-zinc-500">
                Loading models…
              </li>
            ) : null}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
