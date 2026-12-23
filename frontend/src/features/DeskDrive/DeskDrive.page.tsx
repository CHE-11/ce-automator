import { useEffect, useState } from "react";
import { Crosshair, Activity, AudioLines, Braces, Bug, Cpu, KeyRound, Monitor, Volume2 } from "lucide-react";
import { TargetingSettings } from "./TargetingSettings";
import { DeskDriveDebug } from "./DeskDriveDebug";
import type { DeskDriveConfig } from "@type/browser";
import { deskDrive, getSettings, saveSettings } from "@/lib/browser-client";
import { useDeskDrive } from "@/lib/useDeskDrive";
import { Toggle } from "@/components/Toggle";
import { MicrophoneChips } from "./MicrophoneChips";
import { MicrophoneTest } from "./MicrophoneTest";
import { useAppearanceFromSettings, useSettings } from "@/lib/use-browser";
import { PageNav, pageNavOutlineClass } from "@/components/PageShell";
import { cn } from "@/lib/cn";
import { DeskDriveSessionButton, DeskDriveSwitch, field } from "./DeskDriveControls";
import { DeskDriveRoutes } from "../Settings/sections/DeskDriveRoutes";
import { DeskDriveCredentials } from "./DeskDriveCredentials";

const panels = [
  ["Voice", AudioLines, "Choose how DeskDrive hears your commands."],
  ["Performance", Activity, "Adjust speech detection, desktop capture and action timing."],
  ["Targeting", Crosshair, "Find controls by accessible name, visible text or icon."],
  ["Models", Cpu, "Route requests to the right model for each task."],
  ["Speech output", Volume2, "Choose how DeskDrive reads replies aloud."],
  ["Appearance", Monitor, "Customize the floating controls and focus border."],
  ["Credentials", KeyRound, "Save API keys and assign them to model profiles."],
  ["Advanced", Braces, "Edit the underlying routing configuration."],
  ["Debug", Bug, "Inspect model requests and streaming responses as they arrive."],
] as const;

export default function DeskDrivePage() {
  useAppearanceFromSettings();
  const settings = useSettings();
  useEffect(() => { document.title = "DeskDrive settings"; }, []);
  return settings ? <Preferences saved={settings.deskDrive} /> : <p id="desk-drive-loading">Loading DeskDrive…</p>;
}

const button="rounded-md border border-white/10 bg-white/5 px-3 py-2 text-[13px] font-medium text-zinc-200 shadow-sm transition-colors hover:bg-white/10 disabled:opacity-40";

function Preferences({ saved }: { saved: DeskDriveConfig }) {
 const [panel, select] = useState<(typeof panels)[number]>(panels[0]);
 const [name, , subtitle] = panel;
 const [changes, set] = useState<DeskDriveConfig | null>(null);
 const draft = changes ?? saved;
 const [saving, setSaving] = useState(false);
 const [message,report]=useState("");
 const {session,send,error}=useDeskDrive();
 const dirty=JSON.stringify(saved)!==JSON.stringify(draft);
 function update(patch:Partial<DeskDriveConfig>){set({...draft,...patch});report("");}
 async function apply() {
   setSaving(true);
   try {
     await saveSettings({...await getSettings(), deskDrive: draft});
     set(null);
     report(session.id ? "Applied for the next session." : "Settings applied.");
   } catch (reason) { report(String(reason)); }
   finally { setSaving(false); }
 }
 async function test(action:"test"|"playback"){
   report("Checking…");
   try{report((await deskDrive(action,undefined,draft.microphone)) || "Played test tone.");}catch(e){report(String(e));}
 }

 return <main id="desk-drive-page" className="flex h-screen overflow-auto bg-zinc-950 text-zinc-100 accent-[#9c9bff]">
  <PageNav id="desk-drive-page" page="desk-drive" lockHorizontalScroll>
   <div id="desk-drive-navigation" role="group" aria-label="DeskDrive settings" className="ml-3 flex flex-col gap-0.5 border-l border-zinc-800 pl-1">
    {panels.map(item => {
      const [title, Icon] = item;
      const key = title.split(" ")[0];
      return (
        <button
          id={"desk-drive-nav-" + key}
          key={title}
          type="button"
          aria-current={item === panel ? "location" : undefined}
          onClick={() => select(item)}
          className={cn(pageNavOutlineClass(item === panel), "gap-2")}
        >
          <Icon id={"desk-drive-icon-" + key} className="size-3.5 shrink-0" aria-hidden />
          <span id={"desk-drive-label-" + key} className="truncate">{title}</span>
        </button>
      );
    })}
   </div>
  </PageNav>
  <div id="desk-drive-content" className="flex min-w-80 flex-1 flex-col">
   <section id="desk-drive-scroll" key={name} className="flex-1 overflow-y-auto px-6 py-9 lg:px-12">
    <div id="desk-drive-preferences" className="mx-auto grid max-w-3xl gap-5 text-sm text-zinc-300">
     <header id="desk-drive-header">
      <p id="desk-drive-eyebrow" className="text-xs font-bold tracking-widest text-[#9c9bff]">SETTINGS</p>
      <h1 id="desk-drive-title" className="my-2 text-3xl font-semibold text-white">{name}</h1>
      <p id="desk-drive-subtitle" className="text-zinc-400">{subtitle}</p>
     </header>
     <fieldset id="desk-drive-fields" disabled={saving} className={cn("grid min-w-0 gap-5",
       name !== "Performance" && name !== "Models" && "rounded-xl border border-zinc-800 bg-zinc-900/60 p-5")}>
      {name==="Targeting" && <TargetingSettings profile={draft.targeting} change={targeting=>update({targeting})} />}
      {name==="Debug" && <DeskDriveDebug />}
      {name==="Voice" && <>
       <p id="desk-drive-memory" className="text-sm text-zinc-400">DeskDrive keeps up to 20 recent exchanges in memory and shares relevant turns with the selected model. Pause keeps your place. Clear conversation in the HUD pauses DeskDrive and forgets the conversation. Stop ends the session and clears its memory.</p>
       <div id="desk-drive-audio-header" className="flex items-center justify-between gap-3">
        <h3 id="desk-drive-audio-heading" className="font-semibold text-white">Voice and audio</h3>
        <Toggle id="desk-drive-audio-input" aria-label="Audio input" checked={!draft.textOnly}
          onChange={enabled => update({ textOnly: !enabled })}
          className={cn(!draft.textOnly && "bg-[#8178ec] hover:bg-[#918aff]")} />
       </div>
       {draft.textOnly ? <p id="desk-drive-input-disabled" className="text-zinc-400">Disabled</p> : <>
        <MicrophoneChips value={draft.microphone} onChange={microphone => update({ microphone })} />
        <MicrophoneTest key={draft.microphone} microphone={draft.microphone} disabled={!!session.id}
          buttonClass={button} onPlayback={() => void test("playback")} />
       </>}

      </>}
      {name==="Speech output" && <>
       <fieldset id="desk-drive-synthesis" className="min-w-0">
        <legend id="desk-drive-output-label" className="mb-2">Speech synthesis</legend>
        <div id="desk-drive-synthesis-options" className="flex flex-wrap gap-2">
         {[
          ["native", "", "Model audio"],
          ["silent", "disabled", "Silent"],
          ["cloud", "openai-tts", "OpenAI speech"],
          ["local", "local-tts", "Local speech"],
         ].map(([id, value, label]) => (
          <label id={`desk-drive-${id}-label`} key={id} className="relative">
           <input id={`desk-drive-${id}`} type="radio" name="synthesis" className="peer sr-only"
            value={value} checked={draft.synthesis === value} onChange={() => update({ synthesis: value })} />
           <span id={`desk-drive-${id}-chip`} className={cn(
            "block cursor-pointer rounded-full border border-zinc-700 px-3 py-1.5 text-[13px] font-medium transition-colors hover:bg-white/5",
            "peer-checked:border-[#9c9bff] peer-checked:bg-[#8178ec]/20 peer-checked:text-white",
            "peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-[#9c9bff] peer-disabled:cursor-default peer-disabled:opacity-50",
           )}>{label}</span>
          </label>
         ))}
        </div>
       </fieldset>
   {draft.synthesis.endsWith("-tts") && (["speechModel","voice","speechEndpoint"] as const).map(key=>key==="speechEndpoint" && draft.synthesis!=="local-tts"?null:
    <label id={"desk-drive-label-"+key} key={key} className="grid gap-1">{{speechModel:"Speech model",voice:"Voice",speechEndpoint:"Local speech endpoint"}[key]}<input id={"desk-drive-"+key} className={field} value={draft[key]} onChange={e=>update({[key]:e.target.value})}/></label>)}

      </>}
      {name==="Appearance" && <>
   <h3 id="desk-drive-appearance" className="font-semibold text-white">Floating controls</h3>
   <label id="desk-drive-scale-label">HUD scale {draft.scale}% <input id="desk-drive-scale" type="range" min="75" max="150" value={draft.scale} onChange={e=>update({scale:+e.target.value})}/></label>
   <label id="desk-drive-offset-label">Distance from edge {draft.offset}px <input id="desk-drive-offset" type="range" min="0" max="500" value={draft.offset} onChange={e=>update({offset:+e.target.value})}/></label>
   <DeskDriveSwitch id="desk-drive-bottom" label="Place at bottom" checked={draft.bottom} onChange={bottom=>update({bottom})} />
   <div id="desk-drive-preview" className="mx-auto rounded-xl border border-zinc-700 bg-zinc-950 px-4 py-2 text-emerald-400" style={{fontSize:draft.scale*0.14}}>● Hold Space to talk　　 Pause　 Stop</div>
   <p id="desk-drive-talk-help" className="text-sm text-zinc-400">During play, Space interrupts the current reply and cancels pending actions across all apps. Hold Space to record and release to send. Pause to type spaces in other apps. The DeskDrive command field always accepts spaces.</p>
   <div id="desk-drive-focus" className="space-y-4 border-t border-white/10 pt-5">
     <DeskDriveSwitch id="desk-drive-focus-border" label="Focus border" checked={draft.focusBorder} onChange={focusBorder=>update({focusBorder})}/>
     <p id="desk-drive-focus-help" className="text-sm text-zinc-400">Outline the screen or window selected in the HUD.</p>
     <fieldset id="desk-drive-focus-options" disabled={!draft.focusBorder} className="flex flex-wrap items-center gap-6 disabled:opacity-50">
       <label id="desk-drive-color-label" className="flex items-center gap-2">Color
         <input id="desk-drive-border-color" className="h-8 w-10 cursor-pointer rounded bg-transparent" type="color"
           value={draft.focusBorderColor} onChange={event=>update({focusBorderColor:event.target.value})}/>
         <span id="desk-drive-color-value" className="font-mono text-xs">{draft.focusBorderColor}</span>
       </label>
       <label id="desk-drive-width-label" className="flex items-center gap-3">Width
         <input id="desk-drive-border-width" type="range" min="1" max="12" value={draft.focusBorderWidth}
           onChange={event=>update({focusBorderWidth:+event.target.value})}/>
         <span id="desk-drive-width-value" className="w-10 tabular-nums">{draft.focusBorderWidth}px</span>
       </label>
     </fieldset>
     <div id="desk-drive-border-preview" className="grid h-24 place-items-center rounded-lg bg-zinc-950 text-xs text-zinc-400"
       style={{boxShadow:draft.focusBorder ? `inset 0 0 0 ${draft.focusBorderWidth}px ${draft.focusBorderColor}` : "none"}}>
       {draft.focusBorder ? "Selected window" : "Border off"}
     </div>
   </div>
      </>}
      {name==="Credentials" && <DeskDriveCredentials
        config={draft}
        onAssign={(role, key) => update({ credentials: { ...draft.credentials, [role]: key } })}
      />}
      <DeskDriveRoutes panel={name} config={draft} update={update}/>
     </fieldset>
    </div>
   </section>
   <footer id="desk-drive-footer" className="shrink-0 border-t border-zinc-800 bg-zinc-950 p-5 text-sm">
    <output id="desk-drive-result" aria-live="polite" className="mb-3 block text-[#b2b1ff]">{message || error || (dirty?"Changes apply to the next session.":session.id?session.state:"Ready to configure")}</output>
    <div id="desk-drive-buttons" className="flex flex-wrap items-center gap-2">
     <div id="desk-drive-session" className="flex flex-wrap items-center gap-3">
      <div id="desk-drive-session-control" className="w-40">
       <DeskDriveSessionButton active={!!session.id} canStart={!dirty && !saving}
         onCommand={action => { report(""); void send(action); }} />
      </div>
      <p id="desk-drive-mode" className="text-xs text-zinc-400">{draft.textOnly?"Text only":"Voice session"} · {session.state}</p>
     </div>
     <button id="desk-drive-test" className={button} disabled={dirty} onClick={()=>void test("test")}>Check connections</button>
     <button id="desk-drive-revert" className={cn(button,"ml-auto")} disabled={!dirty || saving} onClick={()=>{set(null);report("")}}>Discard</button>
     <button id="desk-drive-save" className="rounded-md bg-[#9c9bff] px-5 py-2 font-semibold text-zinc-950 hover:bg-[#b2b1ff] disabled:opacity-50" disabled={!dirty || saving} onClick={()=>void apply()}>Apply</button>
    </div>
   </footer>
  </div>
 </main>;
}
