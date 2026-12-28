import { useCallback, useEffect, useState } from "react";
import { Search, SearchX } from "lucide-react";
import type { BrowserSettings } from "@type/browser";
import { EmptyState } from "@/components/EmptyState";
import { PageShell } from "@/components/PageShell";
import { Skeleton, SkeletonRows } from "@/components/Skeleton";
import { defaultSettings, saveSettings } from "@/lib/browser-client";
import { useRoute } from "@/lib/route";
import { isAgentSetting } from "@/lib/settings-route";
import { useAiCredentials } from "@/lib/ai/useAiCredentials";
import { useAiModels } from "@/lib/ai/useAiModels";
import { useSettings } from "@/lib/use-browser";
import { SETTINGS_INDEX } from "./settings-index";
import { AdBlockSection } from "./sections/AdBlockSection";
import { AppearanceSection } from "./sections/AppearanceSection";
import { BookmarksSection } from "./sections/BookmarksSection";
import { DownloadsSection } from "./sections/DownloadsSection";
import { FileHandlersSection } from "./sections/FileHandlersSection";
import { PrivacySection } from "./sections/PrivacySection";
import { ProfilesSection } from "./sections/ProfilesSection";
import { SearchSection } from "./sections/SearchSection";
import { SettingsNavigation } from "./SettingsNavigation";
import { SettingsQueryProvider, SettingsSectionProps, SettingsValuesProvider } from "./SettingsControls";
import { SETTINGS_SECTIONS } from "./settings-sections";
import { StartupSection } from "./sections/StartupSection";
import { SyncSection } from "./sections/SyncSection";
import { SystemSection } from "./sections/SystemSection";
import { TabsSection } from "./sections/TabsSection";
import { UpdateSection } from "./sections/UpdateSection";
import { ToolsSection } from "./sections/tools/ToolsSection";
import { AiSection } from "./sections/tools/AiSection";
import { AutomationSection, McpSection } from "./sections/tools/AutomationSection";

export function SettingsPage() {
  const route = useRoute();
  const params = route.kind === "page" ? route.params : null;
  const focusId = params?.get("focus") ?? null;
  const legacyAgent = route.kind === "page" && route.page === "settings" &&
    (focusId ? isAgentSetting(focusId) : params?.get("view") === "agent");
  const agentSetup = legacyAgent || (route.kind === "page" && route.page === "agent-ai-settings");

  useEffect(() => {
    if (!legacyAgent) return;
    const query = new URLSearchParams(params ?? undefined);
    query.delete("view");
    window.location.replace(`#/agent-ai-settings${query.size ? `?${query}` : ""}`);
  }, [legacyAgent, params]);

  return <SettingsView key={agentSetup ? "agent" : "settings"} agentSetup={agentSetup} focusId={focusId} />;
}

function SettingsView({ agentSetup, focusId }: { agentSetup: boolean; focusId: string | null }) {
  const title = agentSetup ? "AI/Agent" : "Settings";
  const settings = useSettings();
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [profileRevision, setProfileRevision] = useState(0);
  const [matched, setMatched] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(SETTINGS_SECTIONS.map((section) => [section.id, true])),
  );
  const [defaults, setDefaults] = useState<BrowserSettings | null>(null);

  useEffect(() => {
    void defaultSettings()
      .then(setDefaults)
      .catch(() => setDefaults(null));
  }, []);

  const onMatch = useCallback((id: string, matches: boolean) => {
    setMatched((current) => (current[id] === matches ? current : { ...current, [id]: matches }));
  }, []);
  const onError = useCallback((message: string | null) => setError(message), []);
  const onProfilesChanged = useCallback(() => setProfileRevision((current) => current + 1), []);

  const needle = query.trim();
  const loaded = settings !== null;
  const visibleSections = SETTINGS_SECTIONS.filter((section) =>
    isAgentSetting(section.id) === agentSetup && (!needle || matched[section.id] !== false),
  );
  const none = needle.length > 0 && visibleSections.length === 0;
  const navigation = (
    <SettingsNavigation
      sections={visibleSections.filter((section) => section.id !== "settings-deskdrive")}
      enabled={loaded}
      agentSetup={agentSetup}
    />
  );

  useEffect(() => {
    document.getElementById("settings-page-body")?.scrollTo({ top: 0 });
  }, [needle]);

  useEffect(() => {
    if (!loaded || !focusId) {
      return;
    }
    let timer = 0;
    const frame = window.requestAnimationFrame(() => {
      const entry = SETTINGS_INDEX.find((item) => item.id === focusId);
      const target = document.getElementById(focusId) ?? (entry ? document.getElementById(entry.section) : null);
      if (!target) {
        return;
      }
      target.scrollIntoView({ block: focusId === "settings-deskdrive" ? "start" : "center", behavior: "smooth" });
      target.dataset.settingFocus = "true";
      timer = window.setTimeout(() => delete target.dataset.settingFocus, 2200);
    });
    return () => {
      window.cancelAnimationFrame(frame);
      window.clearTimeout(timer);
    };
  }, [focusId, loaded]);

  if (!settings) {
    return (
      <PageShell id="settings-page" page="settings" title={title} nav={navigation} lockHorizontalScroll>
        <div id="settings-page-loading" role="status" aria-label="Loading settings" className="mx-auto flex max-w-3xl flex-col gap-6">
          {[0, 1, 2].map((index) => (
            <div id={`settings-page-loading-${index}`} key={index} className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-5">
              <Skeleton id={`settings-page-loading-${index}-title`} className="mb-4 h-4 w-32" />
              <SkeletonRows id={`settings-page-loading-${index}-rows`} rows={3} />
            </div>
          ))}
        </div>
      </PageShell>
    );
  }

  const update: SettingsSectionProps["onUpdate"] = (patch: Partial<BrowserSettings>) => {
    setError(null);
    void saveSettings({ ...settings, ...patch }).catch((reason: unknown) => setError(String(reason)));
  };

  const sectionProps = { settings, query, onUpdate: update, onError, onMatch };
  return (
    <PageShell
      id="settings-page"
      page="settings"
      title={title}
      nav={navigation}
      lockHorizontalScroll
      actions={
        <label id="settings-page-search" className="flex h-8 w-64 items-center gap-2 rounded-md border border-zinc-700 bg-zinc-900 px-2">
          <Search id="settings-page-search-icon" className="size-4 text-zinc-500" aria-hidden />
          <input
            id="settings-page-search-input"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search settings"
            className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-zinc-500"
          />
        </label>
      }
    >
      <SettingsQueryProvider query={query}>
        <SettingsValuesProvider value={{ settings, defaults, onUpdate: update }}>
        <div id="settings-page-sections" className="mx-auto flex max-w-3xl flex-col gap-6 pb-10">
          {error ? (
            <div id="settings-page-error" className="rounded-md border border-red-900 bg-red-950 px-3 py-2 text-sm text-red-300">
              {error}
            </div>
          ) : null}
          {none ? (
            <EmptyState id="settings-page-empty" icon={SearchX} title="No settings match that search" hint={agentSetup ? "Try provider, model or automation." : "Try a shorter word, such as zoom, tabs or privacy."} />

          ) : null}
          {agentSetup ? (
            <>
              <AgentSettings key={settings.aiProvider} {...sectionProps} />
              <McpSection {...sectionProps} />
            </>
          ) : (
            <>
              <UpdateSection {...sectionProps} />
              <ProfilesSection {...sectionProps} revision={profileRevision} />
              <AppearanceSection {...sectionProps} />
              <BookmarksSection {...sectionProps} />
              <DownloadsSection {...sectionProps} />
              <FileHandlersSection {...sectionProps} />
              <PrivacySection {...sectionProps} />
              <AdBlockSection {...sectionProps} />
              <SearchSection {...sectionProps} />
              <StartupSection {...sectionProps} />
              <SyncSection {...sectionProps} onProfilesChanged={onProfilesChanged} />
              <SystemSection {...sectionProps} />
              <TabsSection {...sectionProps} />
              <ToolsSection {...sectionProps} />
            </>
          )}
  
        </div>
        </SettingsValuesProvider>
      </SettingsQueryProvider>
    </PageShell>
  );
}

function AgentSettings(props: SettingsSectionProps) {
  const credentials = useAiCredentials(props.settings.aiProvider);
  const fetched = useAiModels(props.settings.aiProvider, credentials.validated);
  return (
    <>
      <AiSection {...props} credentials={credentials} fetched={fetched} />
      <AutomationSection {...props} fetched={fetched} />
    </>
  );
}
