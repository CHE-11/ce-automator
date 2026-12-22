import { useEffect, useRef, useState } from "react";
import type { DeskDriveConfig, DeskDriveKeyStatus } from "@type/browser";
import { deskDriveCredentials, removeDeskDriveKey, saveDeskDriveKey } from "@/lib/browser-client";
import { DeskDriveSelect, field } from "./DeskDriveControls";

const providers = ["Gemini", "OpenAI", "DeepSeek", "Anthropic", "Cerebras"];
const button = "rounded-md border border-zinc-700 px-3 py-1.5 text-xs font-medium hover:bg-white/10 disabled:opacity-50";
const add = "custom:";

function secureOrigin(value: string) {
  try {
    const url = new URL(value);
    if (["https:", "wss:"].includes(url.protocol) && !url.username && !url.password && !/[?#]/.test(value)) return url.origin;
  } catch { /* Incomplete URL while typing. */ }
  return "";
}

export function DeskDriveCredentials({ config, onAssign }: {
  config: DeskDriveConfig;
  onAssign: (role: string, slot: string) => void;
}) {
  const [status, setStatus] = useState<DeskDriveKeyStatus>();
  const [revision, refresh] = useState(0);
  const [error, setError] = useState("");
  const [editing, edit] = useState("");
  const [removing, remove] = useState("");
  const [busy, setBusy] = useState(false);
  const [endpoint, setEndpoint] = useState("");
  const [label, setLabel] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    let live = true;
    void deskDriveCredentials(config.routes).then(result => {
      if (live) { setStatus(result); setError(""); }
    }).catch(reason => {
      if (live) { setStatus(undefined); setError(String(reason)); }
    });
    const reload = () => refresh(n => n + 1);
    window.addEventListener("focus", reload);
    return () => { live = false; window.removeEventListener("focus", reload); };
  }, [config.routes, revision]);

  const saved = new Map(status?.entries);
  const custom = editing.startsWith(add);
  const origin = custom ? secureOrigin(endpoint) : "";
  const slot = custom ? add + origin : editing;
  function open(id = "", deleting = false) {
    if (input.current) input.current.value = "";
    edit(deleting ? "" : id);
    remove(deleting ? id : "");
    setLabel(saved.get(id) ?? "");
    setEndpoint(id.startsWith(add) ? id.slice(add.length) : "");
    setError("");
  }
  async function commit() {
    setBusy(true);
    setError("");
    try {
      if (removing) await removeDeskDriveKey(removing);
      else {
        const key = input.current?.value.trim();
        if (!key) throw new Error("Enter an API key.");
        await saveDeskDriveKey({slot, key, label: custom ? label.trim() : editing, approvedOrigin: origin || undefined});
      }
      open();
      refresh(n => n + 1);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally { setBusy(false); }
  }

  function row(id: string, index: number) {
    const prefix = "desk-drive-provider-" + index;
    const exists = saved.has(id);
    const isCustom = id.startsWith(add);
    const newCustom = id === add;
    const title = isCustom ? saved.get(id) ?? "Custom endpoint" : id + " API key";
    return <div id={prefix} key={id} className="grid min-w-0 gap-3 py-3">
      <div id={prefix+"-summary"} className="flex flex-wrap items-center gap-2">
        <div id={prefix+"-name"} className="mr-auto min-w-0 break-all font-medium text-white">
          {title}
          {isCustom && exists && <p id={prefix+"-origin"} className="text-xs font-normal text-zinc-400">{id.slice(add.length)}</p>}
        </div>
        {!newCustom && <span id={prefix+"-status"} className={exists ? "text-xs text-emerald-400" : "text-xs text-zinc-400"}>{exists ? "Saved" : "Missing"}</span>}
        {editing !== id && removing !== id && <>
          <button id={prefix+"-edit"} type="button" className={button} onClick={() => open(id)}>{exists ? "Replace" : "Add key"}</button>
          {exists && <button id={prefix+"-remove"} type="button" className={button} onClick={() => open(id,true)}>Remove</button>}
        </>}
      </div>
      {editing === id && <>
        {custom && <>
          <input id="desk-drive-custom-label" className={field} aria-label="Display name" placeholder="Display name, e.g. Router" value={label} onChange={e => setLabel(e.target.value)} />
          <input id="desk-drive-custom-url" className={field} aria-label="Endpoint URL" placeholder="https:// or wss://" readOnly={!newCustom} value={endpoint} onChange={e => setEndpoint(e.target.value)} />
          <p id="desk-drive-origin-warning" className="break-all text-xs text-amber-200">
            {!origin ? "Enter an HTTPS or WSS URL without credentials, query or fragment." :
              newCustom && saved.has(slot) ? "This origin already has a key. Use Replace above." :
              "Authorize this key for all paths on " + origin + " only if you trust this server."}
          </p>
        </>}
        <input id="desk-drive-key-input" ref={input} className={field} type="password" autoComplete="off" spellCheck={false} aria-label={title} placeholder="Enter a new API key" />
      </>}
      {removing === id && <p id="desk-drive-remove-warning" className="text-sm text-amber-200">Remove this key from Windows Credential Manager?</p>}
      {(editing === id || removing === id) && <div id="desk-drive-key-actions" className="flex flex-wrap justify-end gap-2">
        <button id="desk-drive-key-cancel" type="button" className={button} onClick={() => open()}>Cancel</button>
        <button id="desk-drive-key-save" type="button" className={button}
          disabled={custom && (!origin || !label.trim() || (newCustom && saved.has(slot)))}
          onClick={() => void commit()}>{removing ? "Confirm removal" : custom ? "Authorize and save" : "Save key"}</button>
      </div>}
    </div>;
  }

  return <fieldset id="desk-drive-credential-editor" disabled={busy} className="grid min-w-0 gap-3">
    <p id="desk-drive-key-help" className="text-[13px] text-zinc-400">Keys are saved immediately in Windows Credential Manager for this browser profile. Changes take effect next session. Use Apply for profile assignments.</p>
    {error && <p id="desk-drive-key-error" role="alert" className="text-red-300">{error}</p>}
    {!status ? <p id="desk-drive-key-loading">{error ? "Credentials unavailable" : "Checking keys…"}</p> : <>
      <div id="desk-drive-api-keys" className="divide-y divide-white/10">{providers.map(row)}</div>
      <hr id="divider" className="mt-5 w-full border-t border-white/10" />
      <div id="desk-drive-custom-keys" className="divide-y divide-white/10">
        {[...Array.from(saved.keys()).filter(k => k.startsWith(add)), add].map((key,i) => row(key,i+providers.length))}
      </div>
      <hr id="divider" className="mt-5 w-full border-t border-white/10" />
      <h3 id="desk-drive-assignments-heading" className="font-semibold text-white">Profile credentials</h3>
      {!status.profiles && <p id="desk-drive-route-error">Fix the routing configuration under Advanced to see profile credentials.</p>}
      <div id="desk-drive-vault" className="grid min-w-0 gap-4 sm:grid-cols-2">
        {status.profiles?.map(({role,adapter,provider,origin,required},i) => {
          const id = "desk-drive-assignment-" + i;
          const selected = config.credentials[role] ?? "";
          const match = add + origin;
          const available = !provider && origin && saved.has(match);
          const invalid = selected && (!available || selected !== match);
          return <label id={id} key={role} className="grid min-w-0 content-start gap-1 text-[13px]">
            <span id={id+"-role"} className="break-all">{role} · {adapter}</span>
            {origin && <span id={id+"-origin"} className="break-all text-xs text-zinc-400">{origin}</span>}
            <DeskDriveSelect id={id+"-slot"} value={selected} disabled={!invalid && !available} onChange={e => onAssign(role,e.target.value)}>
              <option id={id+"-auto"} value="">{provider ? provider + (saved.has(provider) ? " · Saved" : " · Add key above") : required ? origin ? "Select a custom key" : "Requires HTTPS or WSS" : "No credential"}</option>
              {invalid && <option id={id+"-invalid"} value={selected} disabled>Reconfigure assignment</option>}
              {available && <option id={id+"-custom"} value={match}>{saved.get(match)}</option>}
            </DeskDriveSelect>
          </label>;
        })}
        {config.synthesis === "openai-tts" && <p id="desk-drive-synthesis-key">Speech output · OpenAI {saved.has("OpenAI") ? "· Saved" : "· Add key above"}</p>}
      </div>
    </>}
  </fieldset>;
}
