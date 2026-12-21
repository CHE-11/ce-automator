import { cn } from "@/lib/cn";
import type { ReactNode } from "react";

export const SETTING_INPUT = "rounded border border-zinc-700 bg-zinc-900 px-2 py-1 text-sm text-zinc-100";
export const SETTING_SELECT = SETTING_INPUT;
export const SETTING_RANGE = "accent-sky-500";
type Field = {nested?:boolean;id:string; title:string; description?:ReactNode; children:ReactNode};

export function SettingGroup({id,title,children}:Field) {
  return <section id={id} className="mb-5">
    <h3 id={id+"-title"} className="py-2 font-semibold">{title}</h3>
    <div id={id+"-rows"} className="divide-y divide-zinc-800 rounded-lg border border-zinc-800 px-4">{children}</div>
  </section>;
}

export function SettingRow({id,title,description,children,nested}:Field) {
  return <div id={id} className={cn("flex flex-wrap items-center justify-between gap-3 py-3", nested && "pl-6")}>
    <div id={id+"-label"} className="min-w-40 flex-1 text-sm">{title}
      <div id={id+"-description"} className="break-all text-xs text-zinc-400">{description}</div>
    </div>
    {children}
  </div>;
}

export function Switch({id,label,checked,disabled,onChange}:{id:string;label:string;checked:boolean;disabled?:boolean;onChange:(value:boolean)=>void}) {
  return <input id={id} type="checkbox" role="switch" aria-label={label} checked={checked} disabled={disabled} onChange={e=>onChange(e.target.checked)} className="size-4 accent-sky-500" />;
}

export function HotkeyField({id,value,disabled,onChange}:{id:string;value:string;disabled?:boolean;onChange:(value:string)=>void}) {
  return <input id={id} className={SETTING_INPUT} readOnly aria-label="Press a recording shortcut" value={value} disabled={disabled} onKeyDown={e=>{
    if (e.key === "Tab") return;
    e.preventDefault();
    const key = e.key === " " ? "Space" : e.key.toUpperCase();
    if (!(e.ctrlKey || e.altKey || e.metaKey) || !/^(Space|[A-Z0-9]|F\d{1,2})$/.test(key)) return;
    onChange([e.ctrlKey && "Ctrl",e.altKey && "Alt",e.shiftKey && "Shift",e.metaKey && "Win",key].filter(Boolean).join("+"));
  }} />;
}
