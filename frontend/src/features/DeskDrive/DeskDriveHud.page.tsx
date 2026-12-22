import { useEffect, useRef, useState } from "react";
import { ChevronDown, MessageCircle, PanelTop, MicOff, Pause, Play, Settings, Square, ArrowUp } from "lucide-react";
import { useDeskDrive, useMicrophones } from "@/lib/useDeskDrive";
import { deskDrive } from "@/lib/browser-client";
import { cn } from "@/lib/cn";

const button = "grid size-8 place-items-center rounded-full hover:bg-white/10 focus-visible:ring-2";
const userBubble = "ml-auto w-fit max-w-[85%] rounded-2xl rounded-br-sm bg-blue-600 px-3 py-2";
const agentBubble = "mr-auto w-fit max-w-[85%] rounded-2xl rounded-bl-sm bg-white/10 px-3 py-2";
export default function DeskDriveHud() {
  const {session:s,send,error}=useDeskDrive();
  const devices=useMicrophones();
  const [expanded,setExpanded]=useState(false);
  const [docked,setDocked]=useState(false);
  const [hovered,setHovered]=useState(false);
  const transcript=useRef<HTMLDivElement>(null);
  const [text,setText]=useState("");
  const open=expanded || !!s.review || !!error;
  const tucked=docked && !hovered && !s.review && !error && s.state!=="editing";
  const mode=tucked?"tucked":docked?(open?"top-expanded":"top-bar"):String(open);
  const level=s.muted || s.textOnly ? 0 : Math.min(100,Math.max(0,s.level??0));
  useEffect(()=>{document.title="DeskDrive";},[]);
  useEffect(()=>{
    if(s.id) void deskDrive("expand",s.id,mode).catch(()=>setDocked(false));
  },[mode,s.id]);
  useEffect(()=>{
    const el=transcript.current;
    if(el) el.scrollTop=el.scrollHeight;
  },[open,tucked,s.command,s.partial,s.answer,s.action,error]);
  const paused=s.state==="paused" || s.state==="editing";
  return <main id="desk-drive-hud" onPointerLeave={event=>{
    // The native device menu extends outside the docked window.
    if (!event.currentTarget.querySelector("select:open")) setHovered(false);
  }}
    className={cn("flex h-screen flex-col overflow-hidden border border-white/20 bg-linear-to-br from-slate-800/85 to-zinc-950/80 text-sm text-white shadow-[inset_0_1px_0_#ffffff24] backdrop-blur-xl",docked?"rounded-b-3xl":"rounded-[26px]")}
    style={{zoom:(s.scale??100)/100,height:10000/(s.scale??100)+"vh"}}>
    {tucked ? <button id="desk-drive-reveal" title="Show DeskDrive" className="grid h-full place-items-center"
      onPointerEnter={()=>setHovered(true)} onClick={()=>setHovered(true)}><ChevronDown size={17}/></button> :
    <header id="desk-drive-bar" className="flex h-14 shrink-0 items-center gap-2 px-3">
      <button id="desk-drive-dock" className={button} title={docked?"Undock DeskDrive":"Dock to top"} aria-pressed={docked}
        onClick={()=>{setHovered(false);setDocked(!docked);}}><PanelTop size={18} className={cn(docked && "text-sky-300")}/></button>
      <span id="desk-drive-dot" className={cn("size-2 rounded-full bg-emerald-400",paused && "bg-amber-400")} />
      <button id="desk-drive-expand" title={open?"Hide conversation":"Show conversation"} aria-expanded={open} onClick={()=>setExpanded(!expanded)} className="flex min-w-0 flex-1 items-center gap-2 capitalize">
        <span className="truncate">{s.speaking?"Speaking":s.state}</span>
        <span className={cn(button,"shrink-0",open && "bg-sky-400/20 text-sky-300 ring-1 ring-sky-300/40")}><MessageCircle size={18}/></span>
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
      <label title="Select microphone" className="relative -ml-2 grid h-8 w-6 place-items-center rounded-full hover:bg-white/10 focus-within:ring-2 has-disabled:opacity-40">
        <ChevronDown size={15}/>
        <select id="desk-drive-device" disabled={s.textOnly} aria-label="Select microphone"
          className="absolute inset-0 size-full cursor-pointer bg-zinc-900 text-white opacity-0"
          value={s.microphone??""} onChange={e=>void send("mic",e.target.value)}>
          <option id="desk-drive-default" value="">System microphone</option>
          {devices.map(([id,name],i)=><option id={"desk-drive-device-"+i} key={id} value={id}>{name}</option>)}
        </select>
      </label>
      <button id="desk-drive-settings" className={button} title="DeskDrive settings" onClick={()=>void send("settings")}><Settings size={17}/></button>
      <button id="desk-drive-pause" disabled={!!s.review} className={button} title={paused?"Resume":"Pause and cancel current action"} onClick={()=>void send(paused?"resume":"pause")}>{paused?<Play size={17}/>:<Pause size={17}/>}</button>
      <button id="desk-drive-stop" className={cn(button,"bg-red-500/15 text-red-400")} title="Stop DeskDrive" onClick={()=>void send("stop")}><Square size={14} fill="currentColor"/></button>
    </header>}
    {open && !tucked && <section id="desk-drive-details" className="flex min-h-0 flex-1 flex-col gap-3 border-t border-white/10 bg-zinc-950 p-4">
      <div id="desk-drive-transcript" ref={transcript} aria-live="polite" className="min-h-0 flex-1 space-y-2 overflow-y-auto whitespace-pre-wrap break-words">
        {s.history?.map((turn,i)=><div key={i} className="space-y-2">
          {turn.command && <p className={userBubble}>{turn.command}</p>}
          {turn.answer && <p className={agentBubble}>{turn.answer}</p>}
        </div>)}
        {!s.history?.length && !s.command && !s.partial && !s.answer && <p className="text-zinc-300">Speak or type a command</p>}
        {s.command && <p id="desk-drive-user" className={userBubble}>{s.command}</p>}
        {s.answer && <p id="desk-drive-answer" className={agentBubble}>{s.answer}</p>}
        {s.partial && <p className={cn(userBubble,"opacity-80")}>{s.partial}</p>}
        <p id="desk-drive-action" className="text-xs text-zinc-400">{s.action}</p>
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
