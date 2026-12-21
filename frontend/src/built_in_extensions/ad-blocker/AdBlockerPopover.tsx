import { useState } from "react";
import { ChevronRight, MousePointer2, ShieldCheck } from "lucide-react";

import { OptionRow, PopoverHeader } from "../PopoverParts";
import { readPopoverTab } from "../shared";
import { AdBlockerHosts } from "./AdBlockerHosts";
import { ElementRules } from "./ElementRules";
import { siteKey, sitePaused, sponsoredSite, useAdblockStatsState } from "./use-adblock-stats";
import { PopupFrame } from "@/components/PopupFrame";
import { saveSettings, reload } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { useSettingsState } from "@/lib/use-browser";
import { AdblockSettings } from "@type/browser";

type AdBlockerPopoverProps = {
  params: URLSearchParams;
};

/** Paused-sites list with `host` added, or with `host` and every parent domain removed. */
function withSitePaused(allowedSites: string[], host: string, pause: boolean) {
  const key = siteKey(host);
  if (pause) {
    return allowedSites.includes(key) ? allowedSites : [...allowedSites, key];
  }
  return allowedSites.filter((site) => key !== site && !key.endsWith(`.${site}`));
}

export function AdBlockerPopover({ params }: AdBlockerPopoverProps) {
  const tab = readPopoverTab(params);
  const host = (params.get("host") ?? "").toLowerCase().replace(/\.+$/, "");
  const { settings, loaded: settingsLoaded } = useSettingsState();
  const { blocked, hosts, loaded: statsLoaded } = useAdblockStatsState(tab.id);
  const [saving, setSaving] = useState(false);
  const [rulesOpen, setRulesOpen] = useState(false);

  const adblock = settings?.adblock ?? { enabled: true, allowedSites: [], sponsoredDisabledSites: [], elementRules: {} };
  const rules = Object.hasOwn(adblock.elementRules, host) ? adblock.elementRules[host] : [];
  const store = sponsoredSite(host);
  const disabledSites = adblock.sponsoredDisabledSites ?? [];
  const paused = sitePaused(adblock.allowedSites, host);
  const active = adblock.enabled && !paused;

  const apply = async (next: AdblockSettings) => {
    if (!settings || saving) {
      return;
    }
    setSaving(true);
    try {
      await saveSettings({ ...settings, adblock: next });
      await reload(tab.id);
    } catch {
      // The toggles snap back to the stored settings on the next settings event.
    } finally {
      setSaving(false);
    }
  };

  if (rulesOpen) {
    return <ElementRules id={tab.id} host={host} rules={rules} active={active} onBack={() => setRulesOpen(false)} />;
  }

  return (
    <PopupFrame id="ad-blocker-popover" width={360} maxHeight={560} ready={settingsLoaded && statsLoaded}>
      <PopoverHeader
        id="ad-blocker-header"
        icon={<ShieldCheck aria-hidden />}
        title="Ad blocker"
        subtitle={host || tab.title || tab.url}
      />
      <div id="ad-blocker-body" className="flex flex-col gap-2 px-3 pb-3">
        <div
          id="ad-blocker-count"
          className={cn("rounded-lg p-3", active ? "bg-sky-500/10 text-sky-100" : "bg-zinc-800/60 text-zinc-400")}
        >
          <p id="ad-blocker-count-number" className="text-2xl font-semibold tabular-nums">
            {active ? blocked : "–"}
          </p>
          <p id="ad-blocker-count-label" className="text-xs opacity-80">
            {!adblock.enabled
              ? "Blocking is off everywhere"
              : paused
                ? "Blocking is paused on this site"
                : `${blocked === 1 ? "Ad or tracker" : "Ads and trackers"} blocked on this page`}
          </p>
        </div>
        <button
          id="ad-blocker-elements"
          disabled={!settings || saving || !host}
          className="flex items-center gap-2.5 rounded-lg bg-zinc-800 px-3 py-2 text-left text-sm hover:bg-zinc-700 disabled:opacity-50"
          onClick={() => setRulesOpen(true)}
        >
          <MousePointer2 className="size-4 text-sky-300" aria-hidden />
          <span className="flex-1">Hide page elements</span>
          {rules.length > 0 && <span className="text-xs text-zinc-400">{rules.length} saved</span>}
          <ChevronRight className="size-4 text-zinc-400" aria-hidden />
        </button>
        {active ? <AdBlockerHosts hosts={hosts} /> : null}
        <OptionRow
          id="ad-blocker-enabled"
          label="Block ads and trackers"
          hint="On every site"
          checked={adblock.enabled}
          disabled={!settings || saving}
          onChange={(enabled) => void apply({ ...adblock, enabled })}
        />
        <OptionRow
          id="ad-blocker-site"
          label={`Block on ${host}`}
          hint={paused ? "Paused on this site" : "Turn off to pause on this site"}
          checked={!paused}
          disabled={!settings || saving || !adblock.enabled || !host}
          onChange={(block) =>
            void apply({ ...adblock, allowedSites: withSitePaused(adblock.allowedSites, host, !block) })
          }
        />
        {store && (
          <OptionRow
            id="ad-blocker-sponsored"
            label="Hide sponsored listings"
            hint={store === "amazon.com" ? "On Amazon" : store === "bestbuy.com" ? "On Best Buy" : "In Outlook"}
            checked={!disabledSites.includes(store)}
            disabled={!settings || saving || !active}
            onChange={(hide) =>
              void apply({
                ...adblock,
                sponsoredDisabledSites: hide ? disabledSites.filter((site) => site !== store) : [...disabledSites, store],
              })
            }
          />
        )}
        <p id="ad-blocker-note" className="px-2.5 text-[11px] text-zinc-500">
          Changes reload the page.
        </p>
      </div>
    </PopupFrame>
  );
}
