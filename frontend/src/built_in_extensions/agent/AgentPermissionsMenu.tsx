import { useCallback, useRef, useState } from "react";
import { ChevronDown, KeyRound, Pin, PinOff, Shield, SlidersHorizontal } from "lucide-react";
import type { AgentAccess, AgentAutonomy, TabInfo } from "@type/browser";
import type { AccessToggle } from "@/lib/agent-access";
import { applyProfile, detectProfile, GUARDRAIL_PROFILES, profileById } from "@/lib/agent-profiles";
import { cn } from "@/lib/cn";
import { useDismiss } from "@/lib/use-dismiss";
import { AgentAccessOptions } from "./AgentAccessMenu";
import { AgentAutonomyPicker } from "./AgentAutonomyPicker";

type Props = {
  id: string;
  access: AgentAccess;
  siteTabs: TabInfo[];
  onAccess: (access: AgentAccess) => void;
  autonomy?: AgentAutonomy;
  onAutonomy?: (autonomy: AgentAutonomy) => void;
  pinnedProfileId?: string;
  onPinDomainProfile?: (site: string, profileId: string | null) => void;
  scope: "run" | "next";
  currentSite: string;
  blockedBySettings: Partial<Record<AccessToggle, string>>;
  /** Opens upward when the button sits on the bottom edge of the screen. */
  menuPlacement?: "down" | "up";
};

/** What the agent may reach. The model and token limits are the labels under the composer. */
export function AgentPermissionsMenu({
  id,
  access,
  siteTabs,
  onAccess,
  autonomy = "ask",
  onAutonomy,
  pinnedProfileId,
  onPinDomainProfile,
  scope,
  currentSite,
  blockedBySettings,
  menuPlacement = "down",
}: Props) {
  const root = useRef<HTMLDivElement | null>(null);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(root, open, close);

  const matchedProfile = detectProfile(access, autonomy);
  const pinnedProfile = profileById(pinnedProfileId);
  const isCurrentPinned = !!matchedProfile && matchedProfile.id === pinnedProfileId;
  const buttonLabel = matchedProfile ? matchedProfile.shortName : "Permissions";

  return (
    <div id={id} ref={root} className="relative min-w-[110px] max-w-[144px]">
      <button
        id={`${id}-button`}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        title={matchedProfile ? `Profile: ${matchedProfile.name}` : "Permissions"}
        className={cn(
          "flex h-7 w-full min-w-0 items-center gap-1 rounded-md bg-zinc-900 px-1.5 text-[11px] text-zinc-200 ring-1 hover:bg-zinc-800",
          access.readOnly ? "ring-sky-700/70" : "ring-zinc-800",
        )}
        onClick={() => setOpen((value) => !value)}
      >
        {matchedProfile ? (
          <Shield id={`${id}-button-icon`} className="size-3 shrink-0 text-sky-400" aria-hidden />
        ) : (
          <SlidersHorizontal id={`${id}-button-icon`} className="size-3 shrink-0 text-zinc-400" aria-hidden />
        )}
        <span id={`${id}-button-label`} className="min-w-0 flex-1 truncate text-left">
          {buttonLabel}
        </span>
        <ChevronDown id={`${id}-button-chevron`} className="size-3 shrink-0 opacity-60" aria-hidden />
      </button>
      {open ? (
        <div
          id={`${id}-popover`}
          role="dialog"
          aria-label="Permissions"
          data-agent-popover
          className={cn(
            "absolute left-0 z-40 flex max-h-[min(50rem,70vh)] w-[min(21rem,calc(100vw-1.5rem))] flex-col gap-2 overflow-y-auto rounded-lg bg-zinc-900 p-2 shadow-2xl ring-1 ring-zinc-700",
            menuPlacement === "up" ? "bottom-full mb-1" : "top-full mt-1",
          )}
        >
          {onAutonomy ? (
            <AgentAutonomyPicker id={`${id}-autonomy`} fill value={autonomy} onChange={onAutonomy} />
          ) : null}
          <button
            id={`${id}-autofill`}
            type="button"
            aria-pressed={access.passwordAutofill}
            title="Let the agent fill saved passwords without reading them"
            className={cn(
              "flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs ring-1 transition-colors",
              access.passwordAutofill
                ? "bg-sky-500/15 text-sky-300 ring-sky-500/40"
                : "bg-zinc-950/70 text-zinc-300 ring-zinc-800 hover:bg-zinc-800",
            )}
            onClick={() => onAccess({ ...access, passwordAutofill: !access.passwordAutofill })}
          >
            <KeyRound id={`${id}-autofill-icon`} className="size-3.5 shrink-0" aria-hidden />
            <span id={`${id}-autofill-copy`} className="min-w-0 flex-1">
              <span className="block font-medium">Password autofill</span>
              <span className="block text-[10px] leading-4 text-zinc-500">Fill saved passwords. The agent never reads them.</span>
            </span>
            <span id={`${id}-autofill-state`} className="shrink-0 text-[10px] font-medium uppercase tracking-wide">
              {access.passwordAutofill ? "On" : "Off"}
            </span>
          </button>
          <div id={`${id}-header`} className="flex items-center justify-between gap-2 px-1">
            <span id={`${id}-title`} className="text-xs font-semibold text-zinc-100">
              Permissions &amp; Profiles
            </span>
            {access.readOnly ? (
              <span id={`${id}-readonly-badge`} className="rounded bg-sky-500/15 px-1.5 py-0.5 text-[10px] font-medium text-sky-300 ring-1 ring-sky-500/30">
                Read-only
              </span>
            ) : null}
          </div>
          <div id={`${id}-profiles`} className="flex flex-col gap-1.5 px-1">
            <div id={`${id}-profiles-strip`} role="group" aria-label="Guardrail profiles" className="grid grid-cols-2 gap-1">
              {GUARDRAIL_PROFILES.map((profile) => {
                const selected = matchedProfile?.id === profile.id;
                return (
                  <button
                    id={`${id}-profile-${profile.id}`}
                    key={profile.id}
                    type="button"
                    aria-pressed={selected}
                    title={profile.description}
                    className={cn(
                      "flex items-center justify-between gap-1 rounded-md px-2 py-1 text-left text-[11px] font-medium ring-1 transition-colors",
                      selected
                        ? "bg-sky-500/15 text-sky-300 ring-sky-500/50"
                        : "bg-zinc-950/70 text-zinc-300 ring-zinc-800 hover:bg-zinc-800 hover:text-zinc-100",
                    )}
                    onClick={() => {
                      const next = applyProfile(profile, access);
                      onAccess(next.access);
                      onAutonomy?.(next.autonomy);
                    }}
                  >
                    <span className="truncate">{profile.shortName}</span>
                    {pinnedProfileId === profile.id ? (
                      <Pin className="size-2.5 shrink-0 text-sky-400" aria-hidden />
                    ) : null}
                  </button>
                );
              })}
            </div>
            {matchedProfile ? (
              <p id={`${id}-profile-desc`} className="text-[10px] leading-4 text-zinc-400">
                {matchedProfile.description}
              </p>
            ) : null}
            {currentSite && onPinDomainProfile ? (
              <button
                id={`${id}-pin-domain`}
                type="button"
                disabled={!matchedProfile && !pinnedProfile}
                className={cn(
                  "flex items-center justify-center gap-1.5 rounded-md px-2 py-1 text-[11px] font-medium ring-1 transition-colors disabled:cursor-not-allowed disabled:opacity-45",
                  isCurrentPinned
                    ? "bg-emerald-500/15 text-emerald-300 ring-emerald-500/40 hover:bg-emerald-500/20"
                    : "bg-zinc-950/70 text-zinc-300 ring-zinc-800 hover:bg-zinc-800 hover:text-zinc-100",
                )}
                onClick={() => {
                  if (isCurrentPinned) {
                    onPinDomainProfile(currentSite, null);
                  } else if (matchedProfile) {
                    onPinDomainProfile(currentSite, matchedProfile.id);
                  } else if (pinnedProfile) {
                    onPinDomainProfile(currentSite, null);
                  }
                }}
              >
                {isCurrentPinned ? (
                  <>
                    <PinOff id={`${id}-pin-domain-icon`} className="size-3 shrink-0" aria-hidden />
                    Pinned on {currentSite}
                  </>
                ) : matchedProfile ? (
                  <>
                    <Pin id={`${id}-pin-domain-icon`} className="size-3 shrink-0" aria-hidden />
                    Pin for {currentSite}
                  </>
                ) : pinnedProfile ? (
                  <>
                    <PinOff id={`${id}-pin-domain-icon`} className="size-3 shrink-0" aria-hidden />
                    Clear pinned {pinnedProfile.shortName} on {currentSite}
                  </>
                ) : (
                  <>
                    <Pin id={`${id}-pin-domain-icon`} className="size-3 shrink-0" aria-hidden />
                    Pick a preset to pin for {currentSite}
                  </>
                )}
              </button>
            ) : null}
          </div>
          <p id={`${id}-note`} className="px-1 text-[10px] leading-4 text-zinc-500">
            Model, thinking, and token limits are the labels under the composer.
          </p>
          <div id={`${id}-access`} className="border-t border-zinc-800 pt-2">
            <AgentAccessOptions siteTabs={siteTabs} id={`${id}-access`} access={access} onChange={onAccess} scope={scope} currentSite={currentSite} blockedBySettings={blockedBySettings} />
          </div>
        </div>
      ) : null}
    </div>
  );
}
