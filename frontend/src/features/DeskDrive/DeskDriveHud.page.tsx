import { useEffect, useState } from "react";
import { ChevronDown, ChevronUp, Mic, MicOff, Pause, Play, Settings, Square, ArrowUp } from "lucide-react";
import { useDeskDrive, useMicrophones } from "@/lib/useDeskDrive";
import { deskDrive } from "@/lib/browser-client";
import { cn } from "@/lib/cn";

const button = "grid size-8 place-items-center rounded-lg hover:bg-white/10 focus-visible:ring-2";
export default function DeskDriveHud() {
  const {session:s,send,error}=useDeskDrive();
  const devices=useMicrophones();
  const [expanded,setExpanded]=useState(false);
  const [text,setText]=useState("");
  const open=expanded || !!s.review || !!error;
  useEffect(()=>{document.title="DeskDrive";},[]);
  useEffect(()=>{
    if(s.id) void deskDrive("expand",s.id,String(open)).catch(()=>{});
  },[open,s.id]);
  const paused=s.state==="paused" || s.state==="editing";
  return <main id="desk-drive-hud" className="flex h-screen flex-col overflow-hidden border border-zinc-700 bg-zinc-950 text-sm text-zinc-100"
    style={{zoom:(s.scale??100)/100,height:10000/(s.scale??100)+"vh"}}>
    <header id="desk-drive-bar" className="flex h-14 shrink-0 items-center gap-2 px-3">
      <span id="desk-drive-dot" className={cn("size-2 rounded-full bg-emerald-400",paused && "bg-amber-400")} />
      <button id="desk-drive-expand" title="Toggle transcript and keyboard" onClick={()=>setExpanded(!expanded)} className="flex flex-1 items-center gap-2 capitalize">
        {s.speaking?"Speaking":s.state}{open?<ChevronUp size={15}/>:<ChevronDown size={15}/>}
      </button>
      <meter id="desk-drive-meter" aria-label="Microphone level" className="w-16" value={s.level??0} max={100}/>
      <button id="desk-drive-mute" disabled={s.textOnly} className={button} title={s.muted?"Unmute":"Mute"} onClick={()=>void send("mute",String(!s.muted))}>{s.muted?<MicOff size={17}/>:<Mic size={17}/>}</button>
      <button id="desk-drive-pause" disabled={!!s.review} className={button} title={paused?"Resume":"Pause and cancel current action"} onClick={()=>void send(paused?"resume":"pause")}>{paused?<Play size={17}/>:<Pause size={17}/>}</button>
      <button id="desk-drive-settings" className={button} title="DeskDrive settings" onClick={()=>void send("settings")}><Settings size={17}/></button>
      <button id="desk-drive-stop" className={cn(button,"bg-red-500/15 text-red-400")} title="Stop DeskDrive" onClick={()=>void send("stop")}><Square size={14} fill="currentColor"/></button>
    </header>
    {open && <section id="desk-drive-details" className="flex min-h-0 flex-1 flex-col gap-3 border-t border-white/10 p-4">
      <div id="desk-drive-transcript" aria-live="polite" className="min-h-0 flex-1 overflow-y-auto whitespace-pre-wrap break-words">
        <p id="desk-drive-user" className="mb-2 text-sky-300">{s.partial || s.command || "Speak or type a command"}</p>
        <p id="desk-drive-answer">{s.answer}</p>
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
      <select id="desk-drive-device" disabled={s.textOnly} aria-label="Microphone" className="rounded-lg bg-zinc-900 p-2" value={s.microphone??""} onChange={e=>void send("mic",e.target.value)}>
        <option id="desk-drive-default" value="">System microphone</option>
        {devices.map(([id,name],i)=><option id={"desk-drive-device-"+i} key={id} value={id}>{name}</option>)}
      </select>
    </section>}
  </main>;
}
