import { useEffect, useState } from "react";
import { AppWindowMac, Check, Mic, Monitor, X } from "lucide-react";
import { deskDrive, previewDeskDriveSource } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import type { DeskDriveSession } from "@type/browser";

export function HudPicker({ kind, session, close, choose }: {
  kind: "source" | "mic";
  session: DeskDriveSession;
  close: () => void;
  choose: (value: string) => void;
}) {
  const mic = kind === "mic";
  const selected = mic ? session.microphone ?? "" : session.source ?? "settings";
  const [items, setItems] = useState<[string, string][]>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    void deskDrive(mic ? "devices" : "sources", session.id).then(rows => {
      if (live) setItems(mic ? [["", "System microphone"], ...rows] : rows);
    }).catch(() => { if (live) setFailed(true); });
    return () => {
      live = false;
      if (!mic) previewDeskDriveSource(session.id, "");
    };
  }, [mic, session.id]);
  const [numberError, setNumberError] = useState(false);
  async function showNumbers() {
    setNumberError(false);
    try { await deskDrive("showNumbers", session.id); }
    catch { setNumberError(true); }
  }
  return <HudPickerList mic={mic} selected={selected} items={items} failed={failed} close={close} choose={choose}
    preview={mic ? undefined : key => previewDeskDriveSource(session.id, key)}
    showNumbers={showNumbers} numberError={numberError}/>;
}

export function HudPickerList({ mic, selected, items, failed, close, choose, preview, showNumbers, numberError }: {
  preview?: (key: string) => void;
  showNumbers: () => void;
  numberError: boolean;
  mic: boolean;
  selected: string;
  items?: [string, string][];
  failed: boolean;
  close: () => void;
  choose: (value: string) => void;
}) {

  const groups = mic ? ["Microphones"] : ["Screens", "Windows"];
  return <section id="desk-drive-picker" aria-label={mic ? "Microphone" : "Capture source"}
    className="mx-2 mb-2 min-h-0 flex-1 overflow-y-auto rounded-[18px] border border-white/10 bg-slate-950/95 p-2 shadow-xl [scrollbar-width:thin]"
    onKeyDown={event => {
      if (!["ArrowUp", "ArrowDown"].includes(event.key)) return;
      event.preventDefault();
      const rows = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("[aria-pressed]"));
      const index = rows.indexOf(event.target as HTMLButtonElement);
      const next = event.key === "ArrowDown" ? index + 1 : index <= 0 ? rows.length - 1 : index - 1;
      rows[next % rows.length]?.focus();
    }}>
    {failed || !items ? <p id="hud-picker-status" role="status" className="p-3 text-slate-300">
      {failed ? "Unable to load choices. Reopen to retry." : "Loading…"}
    </p> : groups.map((group, index) => {
      const rows = items.filter(([key]) => mic || key.startsWith("window:") === (index === 1));
      const Icon = mic ? Mic : index ? AppWindowMac : Monitor;
      const id = "hud-picker-" + group;
      return <div id={id} key={group} className="border-white/10 [&+div]:border-t">
        <div id={id+"-header"} className="flex h-9 items-center justify-between px-2">
          <h2 id={id+"-title"} className="text-xs font-semibold tracking-widest text-slate-400 uppercase">{group}</h2>
          {!mic && !index && <button id="hud-show-numbers" onClick={showNumbers}
            className="ml-auto mr-2 rounded-lg bg-[#8250e7]/20 px-2.5 py-1 text-xs font-medium text-violet-200 ring-1 ring-violet-400/30 hover:bg-[#8250e7]/40 focus-visible:ring-2">
            Show Numbers
          </button>}
          {!index && <button id="hud-picker-close" autoFocus aria-label="Close menu" onClick={close}
            className="rounded-full p-1 text-slate-400 hover:bg-white/10 hover:text-white"><X size={16}/></button>}
        </div>
        {!index && numberError && <p id="hud-number-error" role="alert" className="p-2 text-xs text-red-300">Unable to show screen numbers.</p>}
        {!rows.length && <p id={id+"-empty"} className="px-2 py-3 text-slate-400">No visible windows</p>}
        {rows.map(([key, label], i) => {
          const active = selected === key;
          return <button id={id+"-"+i} key={key} title={label} aria-pressed={active} onClick={() => choose(key)}
            onPointerEnter={() => preview?.(key)} onPointerLeave={() => preview?.("")}
            className={cn("mb-1 flex w-full items-center gap-3 rounded-xl px-2 py-1.5 text-left focus-visible:ring-2 focus-visible:ring-inset",
              active ? "bg-sky-400/15 text-sky-200 ring-1 ring-sky-300/25" : "text-slate-200 hover:bg-white/10")}>
            <span id={id+"-icon-"+i} className={cn("rounded-lg bg-white/5 p-1.5", active && "bg-sky-400/20")}><Icon size={16}/></span>
            <span id={id+"-name-"+i} className="flex-1 truncate">{label}</span>
            {active && <Check size={17} className="mr-2 text-sky-300"/>}
          </button>;
        })}
      </div>;
    })}
  </section>;
}
