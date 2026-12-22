import "./lib/console-capture";
import { lazy, Profiler, StrictMode, Suspense } from "react";
import { startPerformanceTracking, recordCommit } from "./lib/performance";
import { createRoot, type Root } from "react-dom/client";
import { applyAppearance, applyFont, noteWindowsScheme, readAppearance, readFont } from "./lib/appearance";
import { getUserStyles, getWindowsColorScheme, onUserStylesChanged, onWindowsColorScheme } from "./lib/browser-client";
import { useGuestMode } from "./lib/useGuestMode";
import { useRoute } from "./lib/route";
import { applyUserStyles } from "./lib/user-styles";
import { applyZoom, readZoom } from "./lib/zoom";
import { PanelSurface } from "./components/PanelDock";
import { BrowserPage } from "./features/Browser/Browser.page";
import "./index.css";

const StepsRecorderPage = lazy(() => import("./features/StepsRecorder/StepsRecorder.page").then(m => ({ default: m.StepsRecorderPage })));
const StepsControls = lazy(() => import("./features/StepsRecorder/StepsControls").then(m => ({ default: m.StepsControls })));
const AgentPage = lazy(() => import("./built_in_extensions/agent/Agent.page").then((module) => ({ default: module.AgentPage })));
const AgentPanelPage = lazy(() => import("./built_in_extensions/agent/AgentPanel.page").then((module) => ({ default: module.AgentPanelPage })));
const DeskDrivePage = lazy(() => import("./features/DeskDrive/DeskDrive.page"));
const DeskDriveHud = lazy(() => import("./features/DeskDrive/DeskDriveHud.page"));
const DesktopHudPage = lazy(() => import("./built_in_extensions/agent/DesktopHud.page").then((module) => ({ default: module.DesktopHudPage })));
const AutomationsPage = lazy(() => import("./built_in_extensions/automation/Automations.page").then((module) => ({ default: module.AutomationsPage })));
const AutomationsPanelPage = lazy(() => import("./built_in_extensions/automation/AutomationsPanel.page").then((module) => ({ default: module.AutomationsPanelPage })));
const CaptureEditorPage = lazy(() => import("./built_in_extensions/page-capture/CaptureEditor.page").then((module) => ({ default: module.CaptureEditorPage })));
const DownloadsPage = lazy(() => import("./features/Downloads/Downloads.page").then((module) => ({ default: module.DownloadsPage })));
const NetworkPage = lazy(() => import("./built_in_extensions/network/Network.page").then((module) => ({ default: module.NetworkPage })));
const ExtensionsPage = lazy(() => import("./features/Extensions/Extensions.page").then((module) => ({ default: module.ExtensionsPage })));
const PeekPage = lazy(() => import("./features/Peek/Peek.page").then((module) => ({ default: module.PeekPage })));
const PermissionsPage = lazy(() => import("./features/Permissions/Permissions.page").then((module) => ({ default: module.PermissionsPage })));
const PopupPage = lazy(() => import("./features/Popup/Popup.page").then((module) => ({ default: module.PopupPage })));
const ScriptsPage = lazy(() => import("./built_in_extensions/scripting/Scripts.page").then((module) => ({ default: module.ScriptsPage })));
const ConsolePanelPage = lazy(() => import("./built_in_extensions/console/ConsolePanel.page").then((module) => ({ default: module.ConsolePanelPage })));
const ScriptingPanelPage = lazy(() => import("./built_in_extensions/scripting/ScriptingPanel.page").then((module) => ({ default: module.ScriptingPanelPage })));
const ShortcutsPage = lazy(() => import("./features/Shortcuts/Shortcuts.page").then((module) => ({ default: module.ShortcutsPage })));
const StoragePage = lazy(() => import("./features/Storage/Storage.page").then((module) => ({ default: module.StoragePage })));
const SettingsPage = lazy(() => import("./features/Settings/Settings.page").then((module) => ({ default: module.SettingsPage })));
const StylesPage = lazy(() => import("./features/Styles/Styles.page").then((module) => ({ default: module.StylesPage })));
const WhatsNewPage = lazy(() => import("./features/WhatsNew/WhatsNew.page").then((module) => ({ default: module.WhatsNewPage })));
const BookmarksPage = lazy(() => import("./features/Bookmarks/Bookmarks.page").then((module) => ({ default: module.BookmarksPage })));
const DebugHudPage = lazy(() => import("./built_in_extensions/debug-hud/DebugHud.page").then((module) => ({ default: module.DebugHudPage })));
const DebugOutlinePage = lazy(() => import("./built_in_extensions/debug-hud/DebugOutline.page").then((module) => ({ default: module.DebugOutlinePage })));
const HistoryPage = lazy(() => import("./features/History/History.page").then((module) => ({ default: module.HistoryPage })));

function initializeWebview() {
  if (import.meta.env.DEV) startPerformanceTracking();
  const appearance = readAppearance();
  applyAppearance(appearance.theme, appearance.colorMode);
  applyFont(readFont());
  applyZoom(readZoom());

  void getWindowsColorScheme()
    .then((scheme) => noteWindowsScheme(scheme))
    .catch(() => undefined);
  void onWindowsColorScheme((scheme) => noteWindowsScheme(scheme));

  void getUserStyles()
    .then((styles) => applyUserStyles(styles.css))
    .catch(() => undefined);
  void onUserStylesChanged((styles) => applyUserStyles(styles.css));
}

const GuestBrowser = lazy(() => import("./features/Guest/Guest.page").then(m => ({ default: m.GuestPage })));
const GuestStart = lazy(() => import("./features/Guest/GuestStart.page").then(m => ({ default: m.GuestStartPage })));

function App() {
  const route = useRoute();
  const guest = useGuestMode();
  if (guest === null) return null;
  if (guest) {
    if (route.kind === "browser") return <GuestBrowser />;
    if (route.kind === "popup" && (route.popup === "host" || route.popup === "toast")) {
      return <PopupPage popup={route.popup} params={route.params} guest />;
    }
    if (route.kind === "page" && route.page === "downloads") return <DownloadsPage guest />;
    return <GuestStart />;
  }
  if (route.kind === "browser") {
    return <BrowserPage />;
  }
  if (route.kind === "popup") {
    return <PopupPage popup={route.popup} params={route.params} />;
  }
  switch (route.page) {
    case "bookmarks":
      return <BookmarksPage />;
    case "downloads":
      return <DownloadsPage />;
    case "history":
      return <HistoryPage />;
    case "network":
      return <NetworkPage tabId={Number(route.params.get("id"))} />;
    case "desk-drive":
      return <DeskDrivePage />;
    case "agent-ai-settings":
    case "settings":
      return <SettingsPage />;
    case "styles":
      return <StylesPage />;
    case "extensions":
      return <ExtensionsPage />;
    case "peek":
      return <PeekPage />;
    case "permissions":
      return <PermissionsPage />;
    case "scripts":
      return <ScriptsPage params={route.params} />;
    case "shortcuts":
      return <ShortcutsPage />;
    case "storage":
      return <StoragePage params={route.params} />;
    case "capture-editor":
      return <CaptureEditorPage />;
    case "whats-new":
      return <WhatsNewPage params={route.params} />;
    case "steps-recorder":
      return <StepsRecorderPage />;
    case "steps-controls":
      return <StepsControls />;
    case "agent":
      return <AgentPage params={route.params} />;
    case "agent-panel":
      return (
        <PanelSurface bootLabel="Agent">
          <AgentPanelPage />
        </PanelSurface>
      );
    case "automations-panel":
      return (
        <PanelSurface>
          <AutomationsPanelPage />
        </PanelSurface>
      );
    case "scripting-panel":
      return (
        <PanelSurface>
          <ScriptingPanelPage />
        </PanelSurface>
      );
    case "console-panel":
      return (
        <PanelSurface>
          <ConsolePanelPage owner={route.params.get("owner") ?? ""} />
        </PanelSurface>
      );
    case "automations":
      return <AutomationsPage params={route.params} />;
    case "debug-hud":
      return <DebugHudPage />;
    case "debug-outline":
      return <DebugOutlinePage params={route.params} />;
    case "deskdrive-hud":
      return <DeskDriveHud />;
    case "desktop-hud":
      return <DesktopHudPage />;
    default:
      return <BookmarksPage />;
  }
}

const root = document.getElementById("root") as (HTMLElement & { appRoot?: Root }) | null;
if (!root) {
  throw new Error("Root element is missing");
}

// A website could frame the app origin to reach the browser commands. Framed copies render nothing.
if (window.top === window.self) {
  // Vite can evaluate this entry more than once in the same webview.
  if (!root.appRoot) {
    initializeWebview();
    root.appRoot = createRoot(root);
  }
  root.appRoot.render(
    <StrictMode>
      <Suspense fallback={<div id="route-loading" className="size-full" aria-busy="true" />}>
        {import.meta.env.DEV ? <Profiler id="app" onRender={recordCommit}><App /></Profiler> : <App />}
      </Suspense>
    </StrictMode>,
  );
}
