import { field } from "../../DeskDrive/DeskDriveControls";
import { cn } from "@/lib/cn";
import { performanceFields } from "@/lib/deskDriveRoutes";
import { RouteFields } from "./RouteFields";
import { PerformanceSettings } from "../../DeskDrive/PerformanceSettings";
import type { DeskDriveConfig } from "@type/browser";

export function DeskDriveRoutes({config,update,panel}:{panel:string;config:DeskDriveConfig;update:(patch:Partial<DeskDriveConfig>)=>void}){
 return <>
  {panel==="Models" && <RouteFields source={performanceFields(config.routes)} change={routes=>update({routes})}/>}
  {panel==="Performance" && <PerformanceSettings source={performanceFields(config.routes)} change={routes=>update({routes})}/>}
  {panel==="Advanced" && <label id="desk-drive-config-label" className="grid gap-2">Provider, model, endpoints and performance (TOML)
   <textarea id="desk-drive-routes" spellCheck={false} className={cn(field,"h-72 font-mono text-xs leading-5")} value={config.routes} onChange={e=>update({routes:e.target.value})}/>
  </label>}
 </>;
}
