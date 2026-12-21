import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Crosshair, Pencil, Trash2 } from "lucide-react";

import { IconButton } from "@/components/IconButton";
import { PopupFrame } from "@/components/PopupFrame";
import { adblockElement, getSettings, saveSettings, setPopupPinned } from "@/lib/browser-client";

type Props = { id: number; host: string; active: boolean; rules: string[]; onBack: () => void };
type Draft = { original?: string; choices: string[]; index: number; value: string };

const button = "flex items-center justify-center gap-2 rounded-lg px-3 py-2 text-xs font-medium disabled:opacity-40";
const primary = button + " bg-sky-600 text-white enabled:hover:bg-sky-500";
const secondary = button + " bg-zinc-800 text-zinc-200 enabled:hover:bg-zinc-700";

export function ElementRules({ id, host, active, rules, onBack }: Props) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [picking, setPicking] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [preview, setPreview] = useState<{ selector: string; count: number }>();
  const selector = draft?.value.trim() ?? "";
  const matches = preview?.selector === selector ? preview.count : undefined;
  const duplicate = rules.includes(selector) && selector !== draft?.original;
  const pickingRef = useRef(false);

  useEffect(() => () => {
    if (pickingRef.current) void adblockElement(id, host, "clear").catch(() => {});
    pickingRef.current = false;
  }, [id, host]);

  useEffect(() => {
    if (!active || !selector) return;
    let current = true;
    const timer = setTimeout(() => {
      void adblockElement(id, host, "preview", selector).then(
        result => {
          if (current) setPreview({ selector, count: result.matches ?? 0 });
        },
        reason => { if (current) setError(String(reason)); },
      );
    }, 160);
    return () => {
      current = false;
      clearTimeout(timer);
      void adblockElement(id, host, "clear").catch(() => {});
    };
  }, [id, host, selector, active]);

  function edit(next: Draft | null) {
    setError("");
    if (next?.value.trim() !== selector) setPreview(undefined);
    setDraft(next);
  }

  async function pick() {
    setPicking(true);
    pickingRef.current = true;
    setError("");
    try {
      await setPopupPinned(true);
      if (!pickingRef.current) return;
      const { choices } = await adblockElement(id, host, "pick");
      if (pickingRef.current && choices?.length) edit({ choices, index: 0, value: choices[0] });
    } catch (reason) {
      setError(String(reason));
    } finally {
      pickingRef.current = false;
      setPicking(false);
      await setPopupPinned(false).catch(() => {});
    }
  }

  async function save(original?: string, next?: string) {
    setSaving(true);
    setError("");
    try {
      // The picker may have been open while another tab changed the settings.
      const latest = await getSettings();
      const elementRules = { ...latest.adblock.elementRules };
      const current = Object.hasOwn(elementRules, host) ? elementRules[host] : [];
      if (original && !current.includes(original)) throw new Error("This rule has already changed.");
      if (next) {
        const result = await adblockElement(id, host, "preview", next);
        if (result.matches !== matches) {
          setPreview({ selector: next, count: result.matches ?? 0 });
          setError("The page changed. Check the new match count before saving.");
          return;
        }
      }
      const updated = current.filter(rule => rule !== original);
      if (next && !updated.includes(next)) updated.push(next);
      if (updated.length) elementRules[host] = updated;
      else delete elementRules[host];
      await saveSettings({ ...latest, adblock: { ...latest.adblock, elementRules } });
      edit(null);
      await adblockElement(id, host, "apply").catch(() => setError("Saved. Reload the page to apply the change."));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  if (picking) {
    return (
      <PopupFrame id="ad-element-picking" width={250}>
        <div className="flex items-center gap-2 p-2 text-xs">
          <Crosshair className="size-4 text-sky-300" aria-hidden />
          <span className="flex-1">Click a page element</span>
          <button id="ad-pick-cancel" className={secondary} onClick={() => {
            pickingRef.current = false;
            void adblockElement(id, host, "clear").catch(reason => setError(String(reason)));
          }}>Cancel</button>
        </div>
      </PopupFrame>
    );
  }

  return (
    <PopupFrame id="ad-element-rules" width={360} maxHeight={540}>
      <div className="flex flex-col gap-3 p-3 text-xs">
        <header className="flex items-center gap-2">
          <IconButton id="ad-elements-back" label="Back" disabled={saving} onClick={() => draft ? edit(null) : onBack()}>
            <ArrowLeft aria-hidden />
          </IconButton>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold">{draft ? "Review selection" : "Hide page elements"}</h2>
            <p className="truncate text-zinc-400" title={host}>All pages on {host}</p>
          </div>
        </header>
        {!active && <p className="text-amber-300">Enable blocking on this site to add or edit rules.</p>}
        {draft ? (
          <>
            {draft.choices.length > 0 && (
              <div className="grid grid-cols-2 gap-2">
                {[-1, 1].map(step => {
                  const index = draft.index + step;
                  const value = draft.choices[index];
                  return <button key={step} id={step < 0 ? "ad-element-smaller" : "ad-element-larger"}
                    disabled={saving || !value} className={secondary} onClick={() => edit({ ...draft, index, value })}>
                    {step < 0 ? "Smaller" : "Larger area"}
                  </button>;
                })}
              </div>
            )}
            <label className="flex flex-col gap-1.5 text-zinc-300">
              CSS selector
              <textarea id="ad-element-selector" rows={3} spellCheck={false} maxLength={1024} disabled={saving}
                className="resize-none rounded-lg border border-zinc-700 bg-zinc-950 p-2 font-mono text-zinc-100 focus:border-sky-500 focus:outline-none"
                placeholder='e.g. [data-testid="sponsored-listing"]' value={draft.value}
                onChange={event => edit({ ...draft, value: event.target.value })} />
            </label>
            <p id="ad-element-matches" role="status" className="text-zinc-400">
              {duplicate ? "This rule is already saved." : !selector ? "Enter a CSS selector to preview it."
                : matches === undefined ? (error ? "" : "Checking selection…")
                : matches === 0 ? "No matches on this page. The rule will apply to future matches."
                : `${matches} matching element${matches === 1 ? "" : "s"} on this page.`}
            </p>
            {selector.includes(":nth-") && <p className="text-amber-300">This rule depends on position. It may hide a different item if the page changes.</p>}
            <div className="flex justify-end gap-2">
              <button id="ad-element-cancel" className={secondary} disabled={saving} onClick={() => edit(null)}>Cancel</button>
              <button id="ad-element-save" className={primary}
                disabled={!active || saving || duplicate || !selector || matches === undefined || selector === draft.original}
                onClick={() => void save(draft.original, selector)}>{draft.original || !matches ? "Save rule" : "Hide and save"}</button>
            </div>
          </>
        ) : (
          <>
            <div className="grid grid-cols-2 gap-2">
              <button id="ad-element-pick" className={primary} disabled={!active || saving} onClick={() => void pick()}>
                <Crosshair className="size-4" aria-hidden /> Pick an element
              </button>
              <button id="ad-element-manual" className={secondary} disabled={!active || saving}
                onClick={() => edit({ choices: [], index: 0, value: "" })}>Add CSS selector</button>
            </div>
            <p className="text-zinc-400">{rules.length ? "Saved rules" : "Select an item on the page. Use Larger area to include a surrounding panel, then save."}</p>
            {rules.length > 0 && <ul className="divide-y divide-zinc-800">
              {rules.map((rule, index) => (
                <li key={rule} className="flex items-center gap-1 py-1">
                  <code className="min-w-0 flex-1 break-all text-zinc-300">{rule}</code>
                  <IconButton id={`ad-rule-edit-${index}`} label="Edit rule" disabled={!active || saving}
                    onClick={() => edit({ original: rule, value: rule, index: 0, choices: [] })}><Pencil aria-hidden /></IconButton>
                  <IconButton id={`ad-rule-remove-${index}`} label="Remove rule" disabled={saving}
                    onClick={() => void save(rule)}><Trash2 aria-hidden /></IconButton>
                </li>
              ))}
            </ul>}
          </>
        )}
        {error && <p role="alert" className="break-words text-rose-300">{error}</p>}
      </div>
    </PopupFrame>
  );
}
