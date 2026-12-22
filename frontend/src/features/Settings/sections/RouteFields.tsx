import { AudioLines, Brain, ChevronRight, CircleCheck, Layers, MousePointer2, Workflow, type LucideIcon } from "lucide-react";
import { Toggle } from "@/components/Toggle";
import { cn } from "@/lib/cn";
import { editRoute, routeFields } from "@/lib/deskDriveRoutes";
import { DeskDriveSelect, field } from "../../DeskDrive/DeskDriveControls";

const roles: Record<string, { label: string; help: string; icon: LucideIcon; options: string[] }> = {
  brain: { label: "Brain", help: "Understands your request and plans the next steps.", icon: Brain, options: ["disabled"] },
  speech: { label: "Speech input", help: "Transcribes your voice or sends audio directly to the brain.", icon: AudioLines, options: ["disabled", "passthrough"] },
  motor: { label: "Motor", help: "Locates controls on screen so DeskDrive knows where to click.", icon: MousePointer2, options: ["direct"] },
  verify: { label: "Verification", help: "Checks whether an action had the expected result.", icon: CircleCheck, options: ["os", "disabled"] },
};

const builtins: Record<string, string> = {
  disabled: "Disabled", passthrough: "Passthrough · Send audio to brain",
  direct: "Direct · Use coordinates", os: "OS · Use Windows checks",
};

const descriptions: Record<string, [string, string]> = {
  adapter: ["Adapter", "The protocol DeskDrive uses to talk to this service."],
  model: ["Model ID", "Use the exact model name the provider expects."],
  endpoint: ["Service URL", "The server’s base address, without keys or query parameters."],
  thinking: ["Thinking mode", "Allow extra reasoning time before answering."],
  reasoning_effort: ["Reasoning effort", "Set how much reasoning the model uses for each request."],
  api_key_env: ["Credential variable", "Variable name only. Manage keys in Credentials."],
  x: ["Left edge", "Horizontal position of the area to check, in pixels."],
  y: ["Top edge", "Vertical position of the area to check, in pixels."],
  width: ["Width", "Width of the area to check, in pixels."],
  height: ["Height", "Height of the area to check, in pixels."],
};

const card = "min-w-0 rounded-xl border border-zinc-800 bg-zinc-900/60 px-4 sm:px-5";
const heading = "flex items-center gap-2.5 font-semibold text-white";

export function RouteFields({ source, change }: { source: string; change: (next: string) => void }) {
  const fields = routeFields(source);
  const routes = fields.filter(item => item.section === "routing" && Object.hasOwn(roles, item.key));
  const groups = [...new Set(fields.map(item => item.section))].filter(name => name !== "routing" && name !== "performance");
  const profiles = groups.filter(name => name.startsWith("profiles.")).map(name => name.slice(9));

  return (
    <div id="desk-drive-profiles" className="@container grid min-w-0 gap-4">
      <section id="desk-drive-group-routing" className={card} aria-labelledby="desk-drive-routing">
        <h2 id="desk-drive-routing" className={cn(heading, "border-b border-zinc-800 py-4")}>
          <Workflow id="desk-drive-routing-icon" aria-hidden className="size-4 text-[#9c9bff]" />
          Model routing
        </h2>
        <div id="desk-drive-fields-routing" className="grid gap-x-6 gap-y-5 py-4 @min-[36rem]:grid-cols-2">
          {routes.map(({ key, value, index }) => {
            const { label, help, icon: Icon, options } = roles[key];
            const choices = [...new Set([value, ...options, ...profiles])];
            const id = "desk-drive-field-" + index;
            return (
              <div id={id + "-row"} key={key} className="flex min-w-0 flex-col">
                <label id={id + "-label"} htmlFor={id} className="flex items-center gap-2 text-[13px] font-medium text-zinc-100">
                  <Icon id={id + "-icon"} aria-hidden className="size-4 text-[#9c9bff]" />
                  {label}
                </label>
                <p id={id + "-help"} className="mb-2 mt-1 flex-1 text-xs leading-4 text-zinc-400">{help}</p>
                <DeskDriveSelect id={id} aria-describedby={id + "-help"} value={value}
                  onChange={event => change(editRoute(source, index, key, event.target.value, true))}>
                  {choices.map((name, i) => (
                    <option id={id + "-" + i} key={name} value={name}>{options.includes(name) ? builtins[name] : name}</option>
                  ))}
                </DeskDriveSelect>
              </div>
            );
          })}
        </div>
      </section>
      <section id="desk-drive-model-profiles" className={card} aria-labelledby="desk-drive-profiles-title">
        <h2 id="desk-drive-profiles-title" className={cn(heading, "pt-4")}>
          <Layers id="desk-drive-profiles-icon" aria-hidden className="size-4 text-[#9c9bff]" />
          Model profiles
        </h2>
        <p id="desk-drive-route-help" className="mt-1.5 pb-4 text-xs leading-5 text-zinc-400">
          Expand a profile to edit its connection settings. Store API keys only in Credentials.
        </p>
        {groups.map(section => {
          const entries = fields.filter(item => item.section === section);
          const name = section === "verify_roi" ? "Verification area" : section.replace(/^profiles\./, "");
          const summary = ["adapter", "model"].map(key => entries.find(item => item.key === key)?.value).filter(Boolean).join(" · ");
          const assigned = routes.filter(route => route.value === name);
          return (
            <details id={"desk-drive-group-" + section} key={section} className="group min-w-0 border-t border-zinc-800">
              <summary id={"desk-drive-group-name-" + section} className="flex cursor-pointer list-none items-center gap-3 py-3 text-zinc-100 hover:text-[#b2b1ff]">
                <ChevronRight id={"desk-drive-chevron-" + section} aria-hidden className="size-4 shrink-0 text-zinc-400 transition-transform group-open:rotate-90" />
                <span id={"desk-drive-summary-" + section} className="grid min-w-0 flex-1 items-center gap-1 @min-[32rem]:grid-cols-[7rem_minmax(0,1fr)]">
                  <span id={"desk-drive-name-" + section} className="truncate text-[13px] font-medium" title={name}>{name}</span>
                  {summary && <span id={"desk-drive-adapter-" + section} className="truncate text-xs text-zinc-400" title={summary}>{summary}</span>}
                </span>
                {assigned.length > 0 && (
                  <span id={"desk-drive-roles-" + section} className="flex max-w-[45%] flex-wrap justify-end gap-1">
                    {assigned.map(({ key }) => (
                      <span id={"desk-drive-role-" + key} key={key} className="rounded-full bg-[#8178ec]/15 px-2 py-0.5 text-[11px] font-medium text-[#b2b1ff]">
                        {roles[key].label}
                      </span>
                    ))}
                  </span>
                )}
              </summary>
              <div id={"desk-drive-fields-" + section} className="grid gap-x-6 gap-y-4 pb-5 pt-1 @min-[36rem]:grid-cols-2">
                {entries.map(({ key, value, raw, index }) => {
                  const id = "desk-drive-field-" + index;
                  const [label, help] = descriptions[key] ?? [key.replaceAll("_", " "), ""];
                  const quoted = raw.startsWith('"');
                  const update = (next: string) => change(editRoute(source, index, key, next, quoted));
                  const toggle = raw === "true" || raw === "false";
                  return (
                    <div id={id + "-row"} key={index} className={cn("flex min-w-0 flex-col", (toggle || key === "endpoint") && "col-span-full")}>
                      <div id={id + "-heading"} className="flex items-center justify-between gap-2">
                        <label id={id + "-label"} htmlFor={id} className="text-[13px] font-medium text-zinc-100">{label}</label>
                        {toggle && <Toggle id={id} checked={value === "true"} aria-describedby={id + "-help"}
                          className={cn(value === "true" && "bg-[#8178ec] hover:bg-[#918aff]")} onChange={checked => update(String(checked))} />}
                      </div>
                      <p id={id + "-help"} className="mt-1 flex-1 text-xs leading-4 text-zinc-400">{help}</p>
                      {!toggle && <input id={id} aria-describedby={id + "-help"} className={cn(field, "mt-2")}
                        type={quoted ? "text" : "number"} value={value} onChange={event => update(event.target.value || (quoted ? "" : "0"))} />}
                    </div>
                  );
                })}
              </div>
            </details>
          );
        })}
      </section>
    </div>
  );
}
