import { useEffect, useRef, useState } from "react";
import { ChevronDown, MessageCircle, PanelBottomOpen, AppWindowMac, MicOff, Pause, Play, Settings, Square, ArrowUp } from "lucide-react";
import { useDeskDrive } from "@/lib/useDeskDrive";
import { HudPicker } from "./HudPicker";
import { deskDrive } from "@/lib/browser-client";
import { cn } from "@/lib/cn";

const button = "grid size-8 place-items-center rounded-full hover:bg-white/10 focus-visible:ring-2";
const userBubble = "ml-auto w-fit max-w-[85%] rounded-2xl rounded-br-sm bg-blue-600 px-3 py-2";
const agentBubble = "mr-auto w-fit max-w-[85%] rounded-2xl rounded-bl-sm bg-white/10 px-3 py-2";
export default function DeskDriveHud() {
  const drive = useDeskDrive();
  useEffect(()=>{document.title="DeskDrive";},[]);
  return <DeskDriveHudView {...drive}/>;
}

export function DeskDriveHudView({session:s,send,error}: ReturnType<typeof useDeskDrive>) {
  const [picker,setPicker]=useState<"source"|"mic"|null>(null);
  function closePicker() {
    document.getElementById(picker==="source"?"desk-drive-source":"desk-drive-device")?.focus();
    setPicker(null);
  }
  useEffect(()=>{
    if (!picker) return;
    const dismiss=()=>setPicker(null);
    window.addEventListener("blur",dismiss);
    return ()=>window.removeEventListener("blur",dismiss);
  },[picker]);
  useEffect(()=>{if(s.review || error) setPicker(null);},[s.review,error]);
  const [expanded,setExpanded]=useState(false);
  const [docked,setDocked]=useState(false);
  const [hovered,setHovered]=useState(false);
  const transcript=useRef<HTMLDivElement>(null);
  const [text,setText]=useState("");
  const open=expanded || !!s.review || !!error;
  const full=open || !!picker;
  const tucked=docked && !picker && !hovered && !s.review && !error && s.state!=="editing";
  const mode=tucked?"tucked":docked?(full?"top-expanded":"top-bar"):String(full);
  const recording=s.recording && !s.muted && !s.textOnly;
  const level=recording ? Math.min(100,Math.max(0,s.level??0)) : 0;
  useEffect(()=>{
    if(s.id) void deskDrive("expand",s.id,mode).catch(()=>setDocked(false));
  },[mode,s.id]);
  useEffect(()=>{
    const el=transcript.current;
    if(el) el.scrollTop=el.scrollHeight;
  },[picker,open,tucked,s.command,s.partial,s.answer,s.action,s.activity,error]);
  const paused=s.state==="paused" || s.state==="editing";
  const status=recording?"Recording · Release to send":s.speaking?"Speaking":
    s.state==="ready" && !s.muted && !s.textOnly?"Hold Space to talk":
    s.state==="running" && s.activity?s.activity:s.state;
  const launching=s.state==="idle" || s.state==="starting";
  const initialStart=!s.hasStarted && (paused || launching);
  return <main id="desk-drive-hud" onPointerLeave={()=>setHovered(false)}
    onKeyDown={event=>{if(picker && event.key==="Escape") closePicker();}}
    onClick={event=>{
      if (!(event.target as Element).closest("#desk-drive-picker,#desk-drive-source,#desk-drive-device")) setPicker(null);
    }}
    className={cn("flex h-screen flex-col overflow-hidden border border-white/20 bg-linear-to-br from-slate-800/85 to-zinc-950/80 text-sm text-white shadow-[inset_0_1px_0_#ffffff24] backdrop-blur-xl",docked?"rounded-b-3xl":"rounded-[26px]")}
    style={{zoom:(s.scale??100)/100,height:10000/(s.scale??100)+"vh"}}>
    {tucked ? <button id="desk-drive-reveal" title="Show DeskDrive" className="grid h-full place-items-center"
      onPointerEnter={()=>setHovered(true)} onClick={()=>setHovered(true)}><ChevronDown size={17}/></button> :
    <header id="desk-drive-bar" className="flex h-14 shrink-0 items-center gap-2 px-3">
      <span id="desk-drive-dot" className={cn("size-2 rounded-full bg-emerald-400",paused && "bg-amber-400")} />
      <button id="desk-drive-expand" title={open?"Hide conversation":"Show conversation"} aria-expanded={open} onClick={()=>setExpanded(!expanded)} className="flex min-w-0 flex-1 items-center gap-2 capitalize">
        <span id="desk-drive-status" title={status} aria-live="polite" className={cn("min-w-0 text-left normal-case leading-tight",recording?"text-xs text-emerald-300":"line-clamp-2")}>{status}</span>
        <span id="desk-drive-chat-icon" className={cn(button,"ml-auto shrink-0",open && "bg-sky-400/20 text-sky-300 ring-1 ring-sky-300/40")}><MessageCircle size={18}/></span>
      </button>
      <button id="desk-drive-source" title="Select screen or window" aria-label="Select screen or window"
        aria-expanded={picker==="source"} className={cn(button,"flex w-11 items-center justify-center gap-0.5",picker==="source" && "bg-sky-400/15 text-sky-300")}
        onClick={()=>setPicker(picker==="source"?null:"source")}>
        <AppWindowMac size={20}/><ChevronDown size={13}/>
      </button>
      <button id="desk-drive-mute" disabled={s.textOnly} className={cn(button,"disabled:opacity-40")} title={s.muted?"Unmute":"Mute"} onClick={()=>void send("mute",String(!s.muted))}>
        {s.muted?<MicOff size={20}/>:<span id="desk-drive-meter" className="relative" role="meter" aria-label="Microphone level" aria-valuenow={level} aria-valuemin={0} aria-valuemax={100}>
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden>
            <rect x="8" y="2" width="8" height="13" rx="4"/>
            <rect id="desk-drive-meter-fill" x="8" y="2" width="8" height="13" rx="4" fill="currentColor" stroke="none"
              className="text-emerald-400 transition-[clip-path] duration-75 motion-reduce:transition-none"
              style={{clipPath:`inset(${100-level}% 0 0) fill-box`}}/>
            <path d="M5 11a7 7 0 0 0 14 0M12 18v4"/>
          </svg>
        </span>}
      </button>
      <button id="desk-drive-device" title="Select microphone" aria-label="Select microphone" disabled={s.textOnly}
        aria-expanded={picker==="mic"} onClick={()=>setPicker(picker==="mic"?null:"mic")}
        className={cn(button,"-ml-2 w-5 disabled:opacity-40",picker==="mic" && "bg-sky-400/15 text-sky-300")}>
        <ChevronDown size={15}/>
      </button>
      <button id="desk-drive-dock" className={button} title={docked?"Undock DeskDrive":"Dock to top"} aria-pressed={docked}
        onClick={()=>{setHovered(false);setDocked(!docked);}}><PanelBottomOpen size={22} className={cn(docked && "text-sky-300")}/></button>
      <button id="desk-drive-settings" className={button} title="DeskDrive settings" onClick={()=>void send("settings")}><Settings size={22}/></button>
      <button id="desk-drive-pause" disabled={launching}
        className={cn(button,initialStart && "h-10 w-24 shrink-0 grid-flow-col gap-1 rounded-full bg-emerald-400 px-3 font-bold tracking-wide text-emerald-950 hover:bg-emerald-300 focus-visible:ring-emerald-200 disabled:opacity-60")}
        title={initialStart?"Start DeskDrive":paused?"Resume":"Pause and cancel current action"}
        onKeyDown={event=>{
          if (!paused && (event.key==="Enter" || event.key===" ")) event.preventDefault();
        }}
        onClick={()=>void send(paused?"resume":"pause")}>
        {initialStart ? <><Play size={16} fill="currentColor" aria-hidden/>START</> : paused ? <Play size={22}/> : <Pause size={17}/>}
      </button>
      <button id="desk-drive-stop" className={cn(button,"bg-red-500/15 text-red-400")} title="Stop DeskDrive" onClick={()=>void send("stop")}><Square size={18} fill="currentColor"/></button>
    </header>}
    {picker && <HudPicker key={picker} kind={picker} session={s} close={closePicker}
      choose={value=>{closePicker();void send(picker,value);}}/>}
    {!picker && open && !tucked && <section id="desk-drive-details" className="flex min-h-0 flex-1 flex-col gap-3 border-t border-white/10 bg-zinc-950 p-4">
      <button id="desk-drive-clear" type="button" disabled={!!s.review || launching}
        title="Pause DeskDrive and clear conversation and diagnostic history"
        className="self-end rounded px-2 py-1 text-xs text-zinc-300 hover:bg-white/10 hover:text-white disabled:opacity-40"
        onClick={()=>{setText(""); void send("clearConversation");}}>Clear conversation</button>
      <div id="desk-drive-transcript" ref={transcript} aria-live="polite" className="min-h-0 flex-1 space-y-2 overflow-y-auto whitespace-pre-wrap break-words">
        {s.history?.map((turn,i)=><div key={i} className="space-y-2">
          {turn.command && <p className={userBubble}>{turn.command}</p>}
          {turn.answer && <p className={agentBubble}>{turn.answer}</p>}
        </div>)}
        {!s.history?.length && !s.command && !s.partial && !s.answer && <p className="text-zinc-300">Speak or type a command</p>}
        {s.command && <p id="desk-drive-user" className={userBubble}>{s.command}</p>}
        {s.answer && <p id="desk-drive-answer" className={agentBubble}>{s.answer}</p>}
        {s.partial && <p className={cn(userBubble,"opacity-80")}>{s.partial}</p>}
        <p id="desk-drive-action" className="text-xs text-zinc-400">{s.activity ?? s.action}</p>
        <p id="desk-drive-error" className="text-red-300">{error}</p>
      </div>
      {s.review ? <div id="desk-drive-review" className="max-h-48 overflow-auto rounded-lg bg-amber-400/10 p-3">
        <p id="desk-drive-review-summary">{s.review.summary}</p>
        <button id="desk-drive-reject" className="p-2" onClick={()=>void send("reject",String(s.review?.id))}>Reject</button>
        <button id="desk-drive-confirm" className="p-2 text-amber-300" onClick={()=>void send("confirm",String(s.review?.id))}>Confirm action</button>
      </div> : <form id="desk-drive-form" className="flex rounded-lg border border-zinc-700 p-1" onSubmit={async event=>{
        event.preventDefault();
        if (!text.trim()) return;
        if (s.state !== "editing") await send("edit");
        await send("command",text);
        setText("");
        document.getElementById("desk-drive-text")?.blur();
      }}>
        <input id="desk-drive-text" className="flex-1 px-2 outline-none" value={text} placeholder="Type a command…" onFocus={()=>void send("edit")} onChange={e=>setText(e.target.value)} onKeyDown={e=>{if(e.key==="Escape"){void send("cancel");e.currentTarget.blur();}}}/>
        <button id="desk-drive-submit" className={button} title="Send command"><ArrowUp size={16}/></button>
      </form>}
    </section>}
  </main>;
}
