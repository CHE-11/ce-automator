import type { AgentAccess, AgentAutonomy } from "@type/browser";
import { DEFAULT_ACCESS, withDefaults } from "./agent-access";

export type GuardrailProfileId = "researcher" | "form-filler" | "extractor" | "power";

export type GuardrailProfile = {
  id: GuardrailProfileId;
  name: string;
  shortName: string;
  description: string;
  autonomy: AgentAutonomy;
  access: Omit<AgentAccess, "site">;
};

export const GUARDRAIL_PROFILES: GuardrailProfile[] = [
  {
    id: "researcher",
    name: "Read-Only Researcher",
    shortName: "Researcher",
    description: "Browse, read, and synthesize across tabs without clicking, typing, or changing pages.",
    autonomy: "auto",
    access: {
      sites: "browser",
      readOnly: true,
      pageNavigation: true,
      tabs: true,
      browserData: true,
      files: false,
      clipboard: true,
      memory: true,
      helpers: true,
      scripts: false,
      notifications: true,
      desktop: false,
      passwordAutofill: false,
    },
  },
  {
    id: "form-filler",
    name: "Safe Form Filler",
    shortName: "Form Filler",
    description: "Stays on this site, asks before risky actions, and allows password manager autofill.",
    autonomy: "ask",
    access: {
      sites: "site",
      readOnly: false,
      pageNavigation: false,
      tabs: false,
      browserData: false,
      files: true,
      clipboard: true,
      memory: true,
      helpers: false,
      scripts: false,
      notifications: true,
      desktop: false,
      passwordAutofill: true,
    },
  },
  {
    id: "extractor",
    name: "Data Extractor",
    shortName: "Extractor",
    description: "Pulls structured tables and lists from this site and saves exported datasets.",
    autonomy: "auto",
    access: {
      sites: "site",
      readOnly: false,
      pageNavigation: true,
      tabs: true,
      browserData: true,
      files: true,
      clipboard: true,
      memory: true,
      helpers: true,
      scripts: false,
      notifications: true,
      desktop: false,
      passwordAutofill: false,
    },
  },
  {
    id: "power",
    name: "Power Automator",
    shortName: "Power",
    description: "Full-auto browser-wide automation with scripts, helpers, files, and autofill enabled.",
    autonomy: "full",
    access: {
      sites: "browser",
      readOnly: false,
      pageNavigation: true,
      tabs: true,
      browserData: true,
      files: true,
      clipboard: true,
      memory: true,
      helpers: true,
      scripts: true,
      notifications: true,
      desktop: false,
      passwordAutofill: true,
    },
  },
];

const ACCESS_KEYS = Object.keys(DEFAULT_ACCESS).filter(
  (key) => key !== "site" && key !== "desktopScope" && key !== "allowedWindows" && key !== "allowedPrograms",
) as (keyof Omit<AgentAccess, "site">)[];

export function profileById(id: string | null | undefined): GuardrailProfile | null {
  if (!id) {
    return null;
  }
  return GUARDRAIL_PROFILES.find((profile) => profile.id === id) ?? null;
}

export function detectProfile(access: AgentAccess, autonomy: AgentAutonomy): GuardrailProfile | null {
  const normalized = withDefaults(access);
  return (
    GUARDRAIL_PROFILES.find(
      (profile) =>
        profile.autonomy === autonomy &&
        ACCESS_KEYS.every((key) => normalized[key] === profile.access[key]),
    ) ?? null
  );
}

export function applyProfile(
  profile: GuardrailProfile,
  currentAccess?: AgentAccess,
): { access: AgentAccess; autonomy: AgentAutonomy } {
  return {
    access: withDefaults({
      ...(currentAccess ?? DEFAULT_ACCESS),
      ...profile.access,
      site: profile.access.sites === "site" ? (currentAccess?.site ?? "") : "",
    }),
    autonomy: profile.autonomy,
  };
}
