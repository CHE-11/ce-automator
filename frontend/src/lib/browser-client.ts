import { LogicalSize } from "@tauri-apps/api/dpi";
import { emit, emitTo, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { DeskDriveDebugFeed, DeskDriveKeyInput, DeskDriveKeyStatus } from "@type/browser";
import type { DeskDriveIconResult, DeskDriveTargeting, DeskDriveTargetingStatus, DeskDriveAction, DeskDriveMicResult, DeskDriveMicUpdate, DeskDriveSession } from "@type/browser";

export function deskDriveDebug(action: "read" | "start" | "stop" | "clear", revision?: number) {
  return invoke<DeskDriveDebugFeed | null>("desk_drive_debug", { action, revision });
}

export function deskDriveDebugAudio(audioId: number) {
  return invoke<string | null>("desk_drive_debug", { action: "audio", audioId });
}

export function deskDriveDebugImage(imageId: number) {
  return invoke<string | null>("desk_drive_debug", { action: "image", imageId });
}

export function deskDriveCredentials(routes: string) {
  return invoke<DeskDriveKeyStatus>("desk_drive_credentials", { routes });
}

export function saveDeskDriveKey(input: DeskDriveKeyInput) {
  return invoke<void>("save_desk_drive_key", input);
}

export function removeDeskDriveKey(slot: string) {
  return invoke<void>("remove_desk_drive_key", { slot });
}

// Serialize HUD previews so a late window lookup cannot overwrite a leave or dismissal.
let previewQueue = Promise.resolve();
let previewRevision = 0;
export function previewDeskDriveSource(id: number | undefined, key: string) {
  const revision = ++previewRevision;
  previewQueue = previewQueue.then(async () => {
    if (revision === previewRevision) await deskDrive("previewSource", id, key);
  }).catch(() => undefined);
}

export function deskDriveTargetingStatus() {
  return invoke<DeskDriveTargetingStatus>("desk_drive", { action: "targetingStatus" });
}

export function testDeskDriveGrounding(profile: DeskDriveTargeting) {
  return invoke<void>("desk_drive", { action: "testGrounding", value: JSON.stringify(profile) });
}

export function benchmarkDeskDriveGrounding(profile: DeskDriveTargeting) {
  return invoke<DeskDriveIconResult[]>("desk_drive", { action: "benchmarkGrounding", value: JSON.stringify(profile) });
}

export function deskDrive<A extends DeskDriveAction>(action: A, id?: number, value?: string) {
  return invoke<A extends "inputLevels" ? Record<string, number> | null : A extends "devices" | "sources" ? [string,string][] : A extends "meter" ? DeskDriveMicResult : A extends "test" ? string : A extends "status" | "start" ? DeskDriveSession : void>("desk_drive", {action, id, value});
}
export function onDeskDriveMicTest(handler: (update: DeskDriveMicUpdate) => void) {
  return getCurrentWebview().listen<DeskDriveMicUpdate>("deskdrive-mic-test", event => handler(event.payload));
}
export function onDeskDriveChange(refresh: () => void) {
  return getCurrentWebview().listen("deskdrive-change", refresh);
}
export function onDeskDriveFailure(report: (error: string) => void) {
  return getCurrentWebview().listen<string>("deskdrive-failed", event => report(event.payload));
}
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  AdblockStats,
  AdblockElementAction,
  AdblockElementResult,
  AgentAccess,
  DesktopProgramRef,
  DesktopWindowInfo,
  AgentAttachment,
  AgentAutonomy,
  AgentDelta,
  AgentDemoState,
  AgentDiagnostics,
  AgentTabFrame,
  AgentMemoryItem,
  AgentToolRecipe,
  AgentToolTest,
  AgentPickedTarget,
  AgentPlanItem,
  AgentRun,
  AgentStartOptions,
  ArenaEntry,
  ArenaSession,
  AssertionResult,
  AssertionSpec,
  AuditEntry,
  BundleExportResult,
  DatasetExportResult,
  DemoDistillOptions,
  DistilledDemo,
  EvalRun,
  EvalSuite,
  ForkOptions,
  ModelTarget,
  PlaybookBundle,
  PlaybookDraft,
  PlaybookExportPreview,
  PlaybookImportPreview,
  PreferencePair,
  PromptMemorySelection,
  SchedulePromotionRequest,
  ScrubPreview,
  TrainingSummary,
  DebugConsoleEntry,
  DebugFeed,
  DebugFeedTarget,
  DebugPaths,
  DebugSnapshot,
  DebugWebview,
  AutomationsSnapshot,
  Dataset,
  DatasetFormat,
  DatasetInfo,
  ExtractOptions,
  ExtractPick,
  ExtractSpec,
  Flow,
  FlowRunOptions,
  FlowTarget,
  FlowTargetTest,
  McpStatus,
  ModelPrice,
  GatewayModel,
  SniffedEndpoint,
  AiKeyStatus,
  BackdropSupport,
  BookmarkClipboard,
  BookmarkNode,
  BookmarkSort,
  ExternalBrowser,
  SiteCookie,
  SiteDataCleared,
  StoragePair,
  BookmarkTree,
  BrowserCommand,
  BrowserProfile,
  ProfileCopyPart,
  BrowserSettings,
  BuiltinToolbarSeed,
  ClosedEntry,
  ProfileIconChoice,
  ReleaseNotes,
  UpdateStatus,
  DownloadItem,
  FindResult,
  FindTabResult,
  HistoryItem,
  Keyword,
  ShortcutBinding,
  PageCaptureResult,
  PageMedia,
  MediaElement,
  RecordingStatus,
  PageRules,
  PageScript,
  ScriptFile,
  SidePanelInfo,
  ScriptRun,
  ConsoleEvaluation,
  ConsoleMessage,
  ConsolePicked,
  ConsoleProperty,
  ConsoleReset,
  PageToolRequest,
  SiteFavicon,
  SiteInfo,
  SitePatch,
  UserScript,
  SyncStatus,
  SyncConflict,
  ImportedProfile,
  HistoryHit,
  BookmarkHealthReport,
  BookmarkHealthProgress,
  StatusSnapshot,
  StatusText,
  HostPanelSide,
  OmniboxState,
  Container,
  NetworkEntry,
  NetworkSpeed,
  SpeedTestProgress,
  SpeedTestResult,
  OmniboxSuggestion,
  PeekInfo,
  PermissionGrant,
  MicrophoneCapture,
  MicrophoneDevice,
  MicrophoneLevel,
  PopupChange,
  PopupKind,
  PopupPlacement,
  PopupRect,
  PopupRequest,
  PopupShow,
  FontPreview,
  ProfileMode,
  ThemePreview,
  WindowsColorScheme,
  TabDragHover,
  TabGroupColor,
  TabStripLayout,
  TabsSnapshot,
  UserStyles,
} from "../../../types/browser";
import { applyFontPreview, applyThemePreview } from "./appearance";
import { invoke, listen } from "./ipc";

// Tabs

export function profileMode() {
  return invoke<ProfileMode>("profile_mode");
}

export function printGuestTab(id: number) {
  return invoke<void>("print_guest_tab", { id });
}

export function listTabs() {
  return invoke<TabsSnapshot>("list_tabs");
}

export function createTab(url?: string, background = false, index?: number, allowHttp = false) {
  return invoke<number>("create_tab", {
    url,
    background,
    index,
    ...(allowHttp ? { allowHttp: true } : {}),
  });
}

/** Opens `url` in a new browser window. */
export function openInWindow(url: string) {
  return invoke<void>("open_in_window", { url });
}

export function closeTab(id: number) {
  return invoke<void>("close_tab", { id });
}

export function closeSelectedTabs() {
  return invoke<void>("close_selected_tabs");
}

export function toggleTabSelection(id: number) {
  return invoke<void>("toggle_tab_selection", { id });
}

export function selectTabRange(id: number) {
  return invoke<void>("select_tab_range", { id });
}

export function closeOtherTabs(id: number) {
  return invoke<void>("close_other_tabs", { id });
}

export function closeTabsToRight(id: number) {
  return invoke<void>("close_tabs_to_right", { id });
}

export function activateTab(id: number) {
  return invoke<void>("activate_tab", { id });
}

export function navigate(id: number, input: string, allowHttp = false) {
  return invoke<void>("navigate", { id, input, ...(allowHttp ? { allowHttp: true } : {}) });
}

export function goBack(id: number) {
  return invoke<void>("go_back", { id });
}

export function goForward(id: number) {
  return invoke<void>("go_forward", { id });
}

export function reload(id: number) {
  return invoke<void>("reload", { id });
}

export function clearSiteCache(id: number) {
  return invoke<void>("clear_site_cache", { id });
}

export function getAdblockStats(id: number) {
  return invoke<AdblockStats>("get_adblock_stats", { id });
}

export function adblockElement(id: number, host: string, action: AdblockElementAction, selector?: string) {
  return invoke<AdblockElementResult>("adblock_element", { id, host, action, selector });
}

export function onAdblockStats(handler: (stats: AdblockStats) => void): Promise<UnlistenFn> {
  return listen<AdblockStats>("adblock-stats", (event) => handler(event.payload));
}

export function stop(id: number) {
  return invoke<void>("stop", { id });
}

/** Ends the process of a page that stopped responding. The tab then offers Reload. */
export function endPage(id: number) {
  return invoke<void>("end_page", { id });
}

/** Loads the tab's failed address again, passing its certificate error for this session. */
export function allowCertificate(id: number) {
  return invoke<void>("allow_certificate", { id });
}

export function moveTab(id: number, index: number) {
  return invoke<void>("move_tab", { id, index });
}

export function detachTab(id: number) {
  return invoke<void>("detach_tab", { id });
}

/** Releases a dragged tab at a screen point. A tab strip there takes it. Anywhere else opens a window. */
export function dropTab(id: number, x: number, y: number) {
  return invoke<void>("drop_tab", { id, x, y });
}

/** Remembers where this window's tab strip is, in screen CSS pixels. */
export function reportTabStrip(label: string, layout: TabStripLayout) {
  return invoke<void>("report_tab_strip", { label, layout });
}

/** Drops a window's strip from hit testing. The strip unmounted, or the window closed. */
export function forgetTabStrip(label: string) {
  return invoke<void>("forget_tab_strip", { label });
}

/** Tells every window where a tab drag is, so the strip under the pointer can show a gap. */
export function sendTabDragHover(hover: TabDragHover) {
  return emit("tab-drag-hover", hover);
}

export function onTabDragHover(handler: (hover: TabDragHover) => void): Promise<UnlistenFn> {
  return listen<TabDragHover>("tab-drag-hover", (event) => handler(event.payload));
}

/** Top-left of this window's client area in screen CSS pixels. Drag points use the same space. */
export async function windowClientOrigin() {
  const appWindow = getCurrentWindow();
  const [position, scale] = await Promise.all([appWindow.innerPosition(), appWindow.scaleFactor()]);
  return { x: position.x / scale, y: position.y / scale };
}

/** Fires when this window moves or its scale changes, so a reported strip rect can be refreshed. */
export function onWindowGeometry(handler: () => void) {
  const appWindow = getCurrentWindow();
  return Promise.all([appWindow.onMoved(() => handler()), appWindow.onScaleChanged(() => handler())]).then(
    (unlistens) => () => {
      for (const unlisten of unlistens) {
        unlisten();
      }
    },
  );
}

export function pinTab(id: number) {
  return invoke<void>("pin_tab", { id });
}

export function unpinTab(id: number) {
  return invoke<void>("unpin_tab", { id });
}

/** Reopens closed settings pins, lines them up, and reloads the ones already open. */
export function restorePinnedTabs() {
  return invoke<void>("restore_pinned_tabs");
}

export function duplicateTab(id: number) {
  return invoke<number>("duplicate_tab", { id });
}

export function reopenClosedTab() {
  return invoke<number | null>("reopen_closed_tab");
}

/** Recently closed tabs and groups, newest first. */
export function listRecentlyClosed() {
  return invoke<ClosedEntry[]>("list_recently_closed");
}

/** Opens a recently closed entry again. Without an id the newest comes back. */
export function restoreClosed(id?: number) {
  return invoke<number | null>("restore_closed", { id });
}

/** A JPEG data URL of what the tab last showed, or null when none was captured. */
export function tabThumbnail(id: number) {
  return invoke<string | null>("tab_thumbnail", { id });
}

/** Bytes the tab's page uses now, or null when it can't be read. */
export function tabMemory(id: number) {
  return invoke<number | null>("tab_memory", { id });
}

export function undoAction(id: number) {
  return invoke<void>("undo_action", { id });
}

/** The toast closed without Undo, so its action becomes final. */
export function dismissToast(id: number) {
  return invoke<void>("dismiss_toast", { id });
}

/** Chrome insets in CSS pixels. `bottom` is the status bar. Zero means that edge is hidden. */
export function setUiInsets(top: number, left: number, right = 0, bottom = 0) {
  return invoke<void>("set_ui_insets", { top, left, right, bottom });
}

export function createEphemeralTab() {
  return invoke<number>("create_ephemeral_tab");
}

export function listContainers() {
  return invoke<Container[]>("list_containers");
}

export function createContainer(name: string, color: string) {
  return invoke<Container>("create_container", { name, color });
}

export function deleteContainer(id: string) {
  return invoke<void>("delete_container", { id });
}

export function setGroupContainer(groupId: number, container: string) {
  return invoke<void>("set_group_container", { groupId, container });
}

export function listPermissions() {
  return invoke<PermissionGrant[]>("list_permissions");
}

export function setPermission(origin: string, kind: string, allow: boolean, persist?: boolean) {
  return invoke<void>("set_permission", persist === undefined ? { origin, kind, allow } : { origin, kind, allow, persist });
}

export function answerPermission(id: number, choice: "allow" | "block" | "dismiss") {
  return invoke<void>("answer_permission", { id, choice });
}

export function listMicrophones() {
  return invoke<MicrophoneDevice[]>("list_microphones");
}

export function watchMicrophone(deviceId: string, epoch: number) {
  return invoke<void>("watch_microphone", { deviceId, epoch });
}

export function unwatchMicrophone(epoch: number) {
  return invoke<void>("unwatch_microphone", { epoch });
}

export function setMicrophoneDevice(origin: string, deviceId: string, deviceLabel: string) {
  return invoke<void>("set_microphone_device", { origin, deviceId, deviceLabel });
}

export function onMicrophoneLevel(handler: (level: MicrophoneLevel) => void): Promise<UnlistenFn> {
  return listen<MicrophoneLevel>("microphone-level", (event) => handler(event.payload));
}

export function onMicrophoneCapture(handler: (capture: MicrophoneCapture) => void): Promise<UnlistenFn> {
  return listen<MicrophoneCapture>("microphone-capture", (event) => handler(event.payload));
}

export function onPermissionsChanged(handler: (grants: PermissionGrant[]) => void): Promise<UnlistenFn> {
  return listen<PermissionGrant[]>("permissions-changed", (event) => handler(event.payload));
}

export function onContainersChanged(handler: (containers: Container[]) => void): Promise<UnlistenFn> {
  return listen<Container[]>("containers-changed", (event) => handler(event.payload));
}

export function networkLog(id: number) {
  return invoke<NetworkEntry[]>("network_log", { id });
}

export function clearNetworkLog(id: number) {
  return invoke<void>("clear_network_log", { id });
}

/** Opens this tab's network log in its own window, or focuses the one already open. */
export function openNetworkWindow(id: number) {
  return invoke<void>("open_network_window", { id });
}

export function setTabRefresh(id: number, secs: number, watch: boolean) {
  return invoke<void>("set_tab_refresh", { id, secs, watch });
}


export function startZapper(id: number) {
  return invoke<void>("start_zapper", { id });
}

export function startInspector(id: number) {
  return invoke<void>("start_inspector", { id });
}

export function copyText(text: string) {
  return invoke<void>("copy_text", { text });
}

/** The text on the Windows clipboard. Rejects when it holds no text. */
export function clipboardText() {
  return invoke<string>("clipboard_text");
}

export function showNotice(message: string) {
  return invoke<void>("show_notice", { message });
}

export function networkSpeed() {
  return invoke<NetworkSpeed>("network_speed");
}

export function runSpeedTest() {
  return invoke<SpeedTestResult>("run_speed_test");
}

export function cancelSpeedTest() {
  return invoke<void>("cancel_speed_test");
}

export function lastSpeedTest() {
  return invoke<SpeedTestResult | null>("last_speed_test");
}

export function onSpeedTestProgress(handler: (progress: SpeedTestProgress) => void): Promise<UnlistenFn> {
  return listen<SpeedTestProgress>("speed-test-progress", (event) => handler(event.payload));
}

export async function pickExportFolder() {
  const picked = await open({ directory: true, title: "Export to" });
  return typeof picked === "string" ? picked : null;
}

export function aiKeyStatus(provider: string) {
  return invoke<AiKeyStatus>("ai_key_status", { provider });
}

export function setAiKey(provider: string, key: string) {
  return invoke<AiKeyStatus>("set_ai_key", { provider, key });
}

export function clearAiKey(provider: string) {
  return invoke<AiKeyStatus>("clear_ai_key", { provider });
}

export function testAiConnection(provider: string) {
  return invoke<void>("test_ai_connection", { provider });
}

export function gatewayCatalog() {
  return invoke<GatewayModel[]>("gateway_catalog");
}

export function listAiModels() {
  return invoke<string[]>("list_ai_models");
}

/** Prices per million tokens for these models with the active provider. Unknown ones are left out. */
export function aiModelPrices(ids: string[]) {
  return invoke<Record<string, ModelPrice>>("ai_model_prices", { ids });
}

export function installSite(id: number) {
  return invoke<void>("install_site", { id });
}

export function openDefaultApps() {
  return invoke<void>("open_default_apps");
}

export function setViewport(viewport: {
  width: number;
  height: number;
  cutout: boolean;
  homeBar: boolean;
  /** Standalone installed app, with safe-area insets and no browser chrome. */
  installed: boolean;
  /** iOS keyboard over the page while a text field is focused. */
  keyboard: boolean;
  insets: { top: number; right: number; bottom: number; left: number };
  maxInsets: { top: number; right: number; bottom: number; left: number };
  /** `none`, `notch`, `island`, or `punch`. */
  cutoutStyle: string;
  /** `ios`, `android`, or `desktop`. */
  platform: string;
  /** User agent and touch the page should report. An empty user agent keeps the host browser. */
  browser: {
    userAgent: string;
    navigatorPlatform: string;
    maxTouchPoints: number;
    mobile: boolean;
    clientPlatform: string;
    clientPlatformVersion: string;
    model: string;
  };
}) {
  const { insets, maxInsets, browser, ...rest } = viewport;
  return invoke<void>("set_viewport", {
    ...rest,
    insetTop: insets.top,
    insetRight: insets.right,
    insetBottom: insets.bottom,
    insetLeft: insets.left,
    maxInsetTop: maxInsets.top,
    maxInsetRight: maxInsets.right,
    maxInsetBottom: maxInsets.bottom,
    maxInsetLeft: maxInsets.left,
    userAgent: browser.userAgent,
    navigatorPlatform: browser.navigatorPlatform,
    maxTouchPoints: browser.maxTouchPoints,
    mobile: browser.mobile,
    clientPlatform: browser.clientPlatform,
    clientPlatformVersion: browser.clientPlatformVersion,
    clientModel: browser.model,
  });
}

export function clearViewport() {
  return invoke<void>("clear_viewport");
}

/** Device bar height in CSS pixels, after its controls wrap. */
export function setViewportBar(height: number) {
  return invoke<void>("set_viewport_bar", { height });
}

export function installedBrowsers() {
  return invoke<ExternalBrowser[]>("installed_browsers");
}

export function openInBrowser(kind: string, url: string) {
  return invoke<void>("open_in_browser", { kind, url });
}

export function listCookies(id: number) {
  return invoke<SiteCookie[]>("list_cookies", { id });
}

export function setCookie(id: number, name: string, value: string) {
  return invoke<void>("set_cookie", { id, name, value });
}

export function deleteCookie(id: number, name: string, domain: string, path: string) {
  return invoke<void>("delete_cookie", { id, name, domain, path });
}

export function clearSiteData(id: number) {
  return invoke<SiteDataCleared>("clear_site_data", { id });
}

export function listLocalStorage(id: number) {
  return invoke<StoragePair[]>("list_local_storage", { id });
}

export function setLocalStorage(id: number, key: string, value: string) {
  return invoke<void>("set_local_storage", { id, key, value });
}

export function deleteLocalStorage(id: number, key: string) {
  return invoke<void>("delete_local_storage", { id, key });
}

export function setTabsMuted(ids: number[], muted: boolean) {
  return invoke<void>("set_tabs_muted", { ids, muted });
}

export function toggleSelectedMuted() {
  return invoke<void>("toggle_selected_muted");
}

export function sleepTab(id: number) {
  return invoke<void>("sleep_tab", { id });
}

export function sleepOtherTabs(id: number) {
  return invoke<void>("sleep_other_tabs", { id });
}

export function neverSleepSite(id: number) {
  return invoke<void>("never_sleep_site", { id });
}

// Split view

export function splitWith(id: number) {
  return invoke<void>("split_with", { id });
}

export function openInSplit(url: string) {
  return invoke<number>("open_in_split", { url });
}

export function swapSplit() {
  return invoke<void>("swap_split");
}

export function exitSplit() {
  return invoke<void>("exit_split");
}

export function setSplitRatio(ratio: number) {
  return invoke<void>("set_split_ratio", { ratio });
}

export function setDevtoolsRatio(ratio: number) {
  return invoke<void>("set_devtools_ratio", { ratio });
}

// Tab groups

export function createGroup(ids: number[]) {
  return invoke<number>("create_group", { ids });
}

export function addToGroup(ids: number[], groupId: number) {
  return invoke<void>("add_to_group", { ids, groupId });
}

export function removeFromGroup(ids: number[]) {
  return invoke<void>("remove_from_group", { ids });
}

export function updateGroup(id: number, change: { name?: string; color?: TabGroupColor; collapsed?: boolean }) {
  return invoke<void>("update_group", { id, ...change });
}

export function ungroup(id: number) {
  return invoke<void>("ungroup", { id });
}

export function closeGroup(id: number) {
  return invoke<void>("close_group", { id });
}

export function newTabInGroup(id: number) {
  return invoke<number>("new_tab_in_group", { id });
}

/** Saves the group's tabs as a new folder under Other bookmarks. */
export function saveGroupToBookmarks(id: number) {
  return invoke<BookmarkNode>("save_group_to_bookmarks", { id });
}

/** Opens every link in a bookmark folder as one tab group named after the folder. */
export function openFolderAsGroup(id: string) {
  return invoke<number>("open_folder_as_group", { id });
}

/** Groups loose tabs that share a site. Returns how many groups were made or grew. */
export function groupBySite() {
  return invoke<number>("group_by_site");
}

export function ctrlHeld() {
  return invoke<boolean>("ctrl_held");
}

export function onTabSwitcherStep(handler: (step: number) => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen<number>("tab-switcher-step", (event) => handler(event.payload));
}

/** Ctrl+scroll or Ctrl+Plus / Ctrl+Minus / Ctrl+0 while the tab overview is open. */
export function onTabOverviewZoom(handler: (change: "in" | "out" | "reset") => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen<string>("tab-overview-zoom", (event) => {
    if (event.payload === "in" || event.payload === "out" || event.payload === "reset") {
      handler(event.payload);
    }
  });
}

/** Drags the tab overview. `width` and `height` are CSS px. `left` and `top` keep the opposite edge still. */
export function resizePopup(width: number, height: number, left: boolean, top: boolean) {
  return invoke<void>("resize_popup", { width, height, left, top });
}

// Peek

export function peekState() {
  return invoke<PeekInfo | null>("peek_state");
}

export function closePeek() {
  return invoke<void>("close_peek");
}

/** Shows a web address in a peek card over the current window. */
export function peekUrl(url: string) {
  return invoke<void>("peek_url", { url });
}

export function peekToTab() {
  return invoke<number>("peek_to_tab");
}

export function peekToSplit() {
  return invoke<number>("peek_to_split");
}

export function onPeekChanged(handler: (info: PeekInfo | null) => void): Promise<UnlistenFn> {
  return listen<PeekInfo | null>("peek-changed", (event) => handler(event.payload));
}

export function zoomTab(id: number, change: "in" | "out" | "reset") {
  return invoke<number>("zoom_tab", { id, change });
}

export type FindOptions = {
  caseSensitive?: boolean;
  wholeWord?: boolean;
  /** Move to the next or previous match. False searches again from the top of the view. */
  step?: boolean;
  /** Jump to this match instead of stepping. */
  select?: number;
  /** Include each match's location and surrounding text. */
  list?: boolean;
};

export function findInPage(id: number, query: string, backwards = false, options: FindOptions = {}) {
  return invoke<FindResult>("find_in_page", { id, query, backwards, ...options });
}

export function findInTabs(query: string, caseSensitive: boolean, wholeWord: boolean) {
  return invoke<FindTabResult[]>("find_in_tabs", { query, caseSensitive, wholeWord });
}

export function clearFind(id: number) {
  return invoke<void>("clear_find", { id });
}

export function openDevtools(id: number) {
  return invoke<void>("open_devtools", { id });
}

/** Developer tools for this window's browser chrome, the Tauri UI webview. */
export function openUiDevtools() {
  return invoke<void>("open_ui_devtools");
}

export function onTabsChanged(handler: (snapshot: TabsSnapshot) => void): Promise<UnlistenFn> {
  return listen<TabsSnapshot>("tabs-changed", (event) => handler(event.payload));
}

export function onStatusChanged(handler: (status: StatusSnapshot) => void): Promise<UnlistenFn> {
  return listen<StatusSnapshot>("status-changed", (event) => handler(event.payload));
}

export function onStatusText(handler: (status: StatusText) => void): Promise<UnlistenFn> {
  return listen<StatusText>("status-text", (event) => handler(event.payload));
}

export function onBrowserCommand(handler: (command: BrowserCommand) => void): Promise<UnlistenFn> {
  // A plain `listen` hears every window. This UI only hears commands addressed to it.
  return getCurrentWebview().listen<BrowserCommand>("browser-command", (event) => handler(event.payload));
}

/** The browser window `label` belongs to. Popups are their own windows, owned by one. */
function ownerWindowLabel(label: string) {
  if (label.startsWith("extpopup-")) return label.slice("extpopup-".length);
  if (label.startsWith("popup-")) return label.slice("popup-".length).replace(/-\d+$/, "");
  return label;
}

/** Sends a command to this window's browser UI from a popup or a `ce://` page. */
export function sendUiCommand(command: BrowserCommand) {
  const label = ownerWindowLabel(getCurrentWindow().label);
  const ui = label === "main" ? "ui" : label.replace(/^main-/, "ui-");
  return emitTo(ui, "browser-command", command);
}

// Popups

/** A button, a click point, or a rectangle, in this webview's CSS px. */
export type PopupAnchor = HTMLElement | { x: number; y: number } | PopupRect;

export type PopupOptions = {
  params?: string;
  /** Defaults to the side that opens onto the page: left of a right-hand toolbar, right of a
   * left-hand one, and below other buttons. A bottom toolbar flips upward on its own.
   * `point` is a click point. */
  placement?: PopupPlacement;
  focus?: boolean;
  /** Opens beside the popup that asks instead of replacing it. */
  child?: boolean;
  /** Replaces this popup and keeps the menus it was opened from. */
  replace?: boolean;
  minWidth?: number;
};

function visiblePopupTarget(element: HTMLElement | null) {
  if (!element?.isConnected || getComputedStyle(element).visibility !== "visible") return false;
  const box = element.getBoundingClientRect();
  return box.width > 0 && box.height > 0 && box.right > 0 && box.bottom > 0 &&
    box.left < window.innerWidth && box.top < window.innerHeight;
}

function popupTarget(element: HTMLElement) {
  // An asynchronous action can outlive the button that started it.
  const current = !element.isConnected && element.id ? document.getElementById(element.id) ?? element : element;
  const overflow = current.closest<HTMLElement>("[data-overflow-anchor]")?.dataset.overflowAnchor;
  const target = overflow ? document.getElementById(overflow) : current;
  if (visiblePopupTarget(target)) return target;

  // Editing in a narrow window can hide both the actions and their overflow button.
  if (current.closest("#address-bar") || current.id.startsWith("address-")) {
    return ["address-overflow", "address-menu", "address-field"]
      .map((id) => document.getElementById(id))
      .find(visiblePopupTarget);
  }
  return null;
}

function anchorRect(anchor: PopupAnchor): PopupRect {
  if (anchor instanceof HTMLElement) {
    const box = anchor.getBoundingClientRect();
    return { x: box.left, y: box.top, width: box.width, height: box.height };
  }
  if ("width" in anchor) return anchor;
  return { x: anchor.x, y: anchor.y, width: 0, height: 0 };
}

function defaultPlacement(anchor: PopupAnchor, rect: PopupRect): PopupPlacement {
  if (anchor instanceof HTMLElement) {
    return "bottom-end";
  }
  return rect.width || rect.height ? "bottom-end" : "point";
}

/** Opens a popup beside `anchor`. It sizes itself to its content once that has rendered.
 * Resolves false when the target disappeared or the request closed the same popup. */
export function openPopup(kind: PopupKind, anchor: PopupAnchor, options: PopupOptions = {}) {
  if (anchor instanceof HTMLElement) {
    const target = popupTarget(anchor);
    if (!target) return Promise.resolve(false);
    anchor = target;
  }
  const rect = anchorRect(anchor);
  const request: PopupRequest = {
    kind,
    params: options.params ?? "",
    anchor: rect,
    placement: options.placement ?? defaultPlacement(anchor, rect),
    focus: options.focus ?? true,
    child: options.child ?? false,
    replace: options.replace ?? false,
    minWidth: options.minWidth ?? 0,
  };
  return invoke<boolean>("open_popup", { request });
}

/** Closes every popup of this window. */
export function closePopup() {
  return invoke<void>("close_popup");
}

/** Keeps the calling popup open when focus leaves it. Escape or its own close still close it. */
export function setPopupPinned(pinned: boolean) {
  return invoke<void>("set_popup_pinned", { pinned });
}

/** Closes the popup this page is in and the submenus opened from it. */
export function closeThisPopup() {
  return invoke<void>("close_popup", { scope: "this" });
}

/** Closes the submenus opened from this popup. It stays open. */
export function closeSubmenus() {
  return invoke<void>("close_popup", { scope: "above" });
}

/** Reports this popup's content size, in CSS px. `ready` is false while it shows a placeholder. */
export function popupMeasured(token: number, width: number, height: number, ready: boolean) {
  return invoke<void>("popup_measured", { token, width, height, ready });
}

/** What this popup window should show, when it booted after it was asked. */
export function popupCurrent() {
  return invoke<PopupShow | null>("popup_current");
}

export function onPopupShow(handler: (show: PopupShow) => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen<PopupShow>("popup-show", (event) => handler(event.payload));
}

export function onPopupHide(handler: () => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen("popup-hide", () => handler());
}

export function onPopupChanged(handler: (change: PopupChange) => void): Promise<UnlistenFn> {
  return listen<PopupChange>("popup-changed", (event) => handler(event.payload));
}

export function sendOmniboxState(state: OmniboxState) {
  return emit("omnibox-state", state);
}

export function onOmniboxState(handler: (state: OmniboxState) => void): Promise<UnlistenFn> {
  return listen<OmniboxState>("omnibox-state", (event) => handler(event.payload));
}

export function sendOmniboxReady() {
  return emit("omnibox-ready");
}

export function onOmniboxReady(handler: () => void): Promise<UnlistenFn> {
  return listen("omnibox-ready", () => handler());
}

export function sendOmniboxPick(suggestion: OmniboxSuggestion) {
  return emit("omnibox-pick", suggestion);
}

export function onOmniboxPick(handler: (suggestion: OmniboxSuggestion) => void): Promise<UnlistenFn> {
  return listen<OmniboxSuggestion>("omnibox-pick", (event) => handler(event.payload));
}

/** Paints a theme on this webview and tells the others. Nothing is written until `commit`. */
export function sendThemePreview(theme: string | null, commit = false) {
  applyThemePreview(theme, commit);
  return emit("theme-preview", { theme, commit } satisfies ThemePreview);
}

export function onThemePreview(handler: (preview: ThemePreview) => void): Promise<UnlistenFn> {
  return listen<ThemePreview>("theme-preview", (event) => handler(event.payload));
}

/** Paints a UI font on this webview and tells the others. Nothing is written until `commit`. */
export function sendFontPreview(font: string | null, commit = false) {
  applyFontPreview(font, commit);
  return emit("font-preview", { font, commit } satisfies FontPreview);
}

export function onFontPreview(handler: (preview: FontPreview) => void): Promise<UnlistenFn> {
  return listen<FontPreview>("font-preview", (event) => handler(event.payload));
}

// Built-in page tools

export function capturePagePng(id: number, fullPage: boolean, loadLazy: boolean, path: string) {
  return invoke<PageCaptureResult>("capture_page_png", { id, fullPage, loadLazy, path });
}

export function copyPagePng(id: number, fullPage: boolean, loadLazy: boolean) {
  return invoke<PageCaptureResult>("copy_page_png", { id, fullPage, loadLazy });
}

export function captureRegion(id: number) {
  return invoke<PageCaptureResult>("capture_region", { id });
}

export function storeVisiblePng(id: number) {
  return invoke<PageCaptureResult>("store_visible_png", { id });
}

export function lastCapturePng() {
  return invoke<string>("last_capture_png");
}

export function saveEditedPng(data: string, path: string) {
  return invoke<void>("save_edited_png", { data, path });
}

export function copyEditedPng(data: string) {
  return invoke<void>("copy_edited_png", { data });
}

export function startRecording(id: number, kind: "tab" | "area" | "window", path: string) {
  return invoke<void>("start_recording", { id, kind, path });
}

export function stopRecording() {
  return invoke<void>("stop_recording");
}

export function onRecordingStatus(handler: (status: RecordingStatus) => void): Promise<UnlistenFn> {
  return listen<RecordingStatus>("recording-status", (event) => handler(event.payload));
}

export function listMedia() {
  return invoke<MediaElement[]>("list_media");
}

export function setAllMediaMuted(muted: boolean) {
  return invoke<void>("set_all_media_muted", { muted });
}

export function controlMedia(
  tab: number,
  index: number,
  action: "play" | "pause" | "seek" | "mute" | "unmute",
  time?: number,
) {
  return invoke<void>("control_media", { tab, index, action, time });
}

export function pageMedia(id: number) {
  return invoke<PageMedia[]>("page_media", { id });
}

export function downloadPageMedia(id: number, urls: string[]) {
  return invoke<number>("download_page_media", { id, urls });
}

export function savePageHtml(id: number, path: string) {
  return invoke<void>("save_page_html", { id, path });
}

export function savePageMarkdown(id: number, path: string) {
  return invoke<void>("save_page_markdown", { id, path });
}

export function writeTextFile(path: string, text: string) {
  return invoke<void>("write_text_file", { path, text });
}

/** Adds a file this browser just wrote to the download list. That also opens the downloads panel. */
export function recordCompletedDownload(url: string, path: string, mimeType: string) {
  return invoke<void>("record_completed_download", { url, path, mimeType });
}

export function ocrVisible(id: number) {
  return invoke<string>("ocr_visible", { id });
}

export function ocrRegion(id: number) {
  return invoke<string>("ocr_region", { id });
}


export function openSavedFile(path: string) {
  return invoke<void>("open_saved_file", { path });
}

export function showSavedFile(path: string) {
  return invoke<void>("show_saved_file", { path });
}

export function requestPageTool(request: PageToolRequest) {
  return emit("page-tool-request", request);
}

export function onPageToolRequest(handler: (request: PageToolRequest) => void): Promise<UnlistenFn> {
  return listen<PageToolRequest>("page-tool-request", (event) => handler(event.payload));
}

/** Label of the browser window this webview belongs to. */
export function currentWindowLabel() {
  return ownerWindowLabel(getCurrentWindow().label);
}

/** Asks where to save a file. Returns null when the dialog is cancelled. */
export async function chooseSavePath(defaultPath: string, name: string, extensions: string[]) {
  const path = await save({ defaultPath, filters: [{ name, extensions }] });
  return path ?? null;
}

// Bookmarks

export function listBookmarks() {
  return invoke<BookmarkTree>("list_bookmarks");
}

export function addBookmark(
  parentId: string,
  title: string,
  url: string | null,
  index?: number,
  separator = false,
) {
  return invoke<BookmarkNode>("add_bookmark", { parentId, title, url, index, separator });
}

export function updateBookmark(id: string, title: string, url: string | null) {
  return invoke<void>("update_bookmark", { id, title, url });
}

/** Inserts a copy of a bookmark or folder on the row after it. */
export function duplicateBookmark(id: string) {
  return invoke<BookmarkNode>("duplicate_bookmark", { id });
}

/** Remembers a bookmark or folder. Paste can be used until something else is copied. */
export function copyBookmark(id: string) {
  return invoke<BookmarkClipboard>("copy_bookmark", { id });
}

/** The bookmark or folder Copy last stored. Null when nothing has been copied. */
export function bookmarkClipboard() {
  return invoke<BookmarkClipboard | null>("bookmark_clipboard");
}

/**
 * Inserts a new copy of the last Copy.
 * `targetId` is the row under the pointer: a folder receives it at the bottom, anything else on the next row.
 * With no target, it goes at the bottom of `parentId`.
 */
export function pasteBookmark(parentId: string, targetId?: string | null) {
  return invoke<BookmarkNode>("paste_bookmark", { parentId, targetId: targetId ?? null });
}

export function moveBookmark(id: string, parentId: string, index?: number) {
  return invoke<void>("move_bookmark", { id, parentId, index });
}

/** Reorders the bookmarks in a folder. Dividers stay put. */
export function sortBookmarks(parentId: string, sort: BookmarkSort) {
  return invoke<void>("sort_bookmarks", { parentId, sort });
}

export function deleteBookmark(id: string) {
  return invoke<void>("delete_bookmark", { id });
}

/** Deletes several bookmarks with one Undo toast. */
export function deleteBookmarks(ids: string[]) {
  return invoke<void>("delete_bookmarks", { ids });
}

export function findBookmark(url: string) {
  return invoke<BookmarkNode | null>("find_bookmark", { url });
}

export async function importBookmarksHtml() {
  const path = await open({
    multiple: false,
    directory: false,
    filters: [{ name: "Bookmark file", extensions: ["html", "htm"] }],
  });
  if (typeof path !== "string") {
    return null;
  }
  return invoke<number>("import_bookmarks_html", { path });
}

export async function exportBookmarksHtml() {
  const path = await save({
    defaultPath: "bookmarks.html",
    filters: [{ name: "Bookmark file", extensions: ["html"] }],
  });
  if (!path) {
    return false;
  }
  await invoke<void>("export_bookmarks_html", { path });
  return true;
}

export function onBookmarksChanged(handler: (tree: BookmarkTree) => void): Promise<UnlistenFn> {
  return listen<BookmarkTree>("bookmarks-changed", (event) => handler(event.payload));
}

/** Cached icons by host. Missing hosts are fetched in the background and arrive through `onFaviconsChanged`. */
export function siteFavicons(urls: string[]) {
  return invoke<Record<string, string>>("site_favicons", { urls });
}

export function onFaviconsChanged(handler: (icon: SiteFavicon) => void): Promise<UnlistenFn> {
  return listen<SiteFavicon>("favicons-changed", (event) => handler(event.payload));
}

// Downloads

export function listDownloads() {
  return invoke<DownloadItem[]>("list_downloads");
}

export function computerName() {
  return invoke<string>("computer_name");
}

export function pauseDownload(id: number) {
  return invoke<void>("pause_download", { id });
}

export function resumeDownload(id: number) {
  return invoke<void>("resume_download", { id });
}

export function cancelDownload(id: number) {
  return invoke<void>("cancel_download", { id });
}

export function openDownload(id: number) {
  return invoke<void>("open_download", { id });
}

/** Opens the print dialog for a finished download, or asks Windows to print it. */
export function printDownload(id: number) {
  return invoke<void>("print_download", { id });
}

export function showDownloadInFolder(id: number) {
  return invoke<void>("show_download_in_folder", { id });
}

/** Renames a finished download on disk. The new name is the file name only, not a path. */
export function renameDownload(id: number, name: string) {
  return invoke<void>("rename_download", { id, name });
}

/** Starts a Windows file drag for a finished download. Resolves when the drop ends. */
export function dragDownload(id: number) {
  return invoke<void>("drag_download", { id });
}

export function removeDownload(id: number) {
  return invoke<void>("remove_download", { id });
}

export function clearDownloads() {
  return invoke<void>("clear_downloads");
}

/** Opens the configured download folder in Explorer, creating it if missing. */
export function openDownloadsFolder() {
  return invoke<void>("open_downloads_folder");
}

export function onDownloadsChanged(handler: (items: DownloadItem[]) => void): Promise<UnlistenFn> {
  return listen<DownloadItem[]>("downloads-changed", (event) => handler(event.payload));
}

export function onDownloadStarted(handler: () => void): Promise<UnlistenFn> {
  return listen("download-started", () => handler());
}

// History

export function listHistory() {
  return invoke<HistoryItem[]>("list_history");
}

export function removeHistory(id: number) {
  return invoke<void>("remove_history", { id });
}

/** Drops history whose last visit falls in `[since, until]`. Omit both to clear everything. */
export function clearHistory(range?: { since?: number; until?: number }) {
  return invoke<void>("clear_history", {
    since: range?.since,
    until: range?.until,
  });
}

/** The next visit to what `text` resolves to began with the address typed into the address bar. */
export function noteTyped(text: string) {
  return invoke<void>("note_typed", { text });
}

export function siteInfo(id: number) {
  return invoke<SiteInfo>("site_info", { id });
}

export function sendOmniboxRemove(index: number) {
  return emit("omnibox-remove", index);
}

export function onOmniboxRemove(handler: (index: number) => void): Promise<UnlistenFn> {
  return listen<number>("omnibox-remove", (event) => handler(event.payload));
}

export function onHistoryChanged(handler: (items: HistoryItem[]) => void): Promise<UnlistenFn> {
  return listen<HistoryItem[]>("history-changed", (event) => handler(event.payload));
}

// Settings

export function listKeywords() {
  return invoke<Keyword[]>("list_keywords");
}

export function saveKeywords(keywords: Keyword[]) {
  return invoke<Keyword[]>("save_keywords", { keywords });
}

export function onKeywordsChanged(handler: (keywords: Keyword[]) => void): Promise<UnlistenFn> {
  return listen<Keyword[]>("keywords-changed", (event) => handler(event.payload));
}

export function omniboxExtra(text: string) {
  return invoke<{ title: string; url: string; answer: boolean } | null>("omnibox_extra", { text });
}

export function listShortcuts() {
  return invoke<ShortcutBinding[]>("list_shortcuts");
}

export function saveShortcuts(bindings: ShortcutBinding[]) {
  return invoke<ShortcutBinding[]>("save_shortcuts", { bindings });
}

export function resetShortcut(action: string) {
  return invoke<ShortcutBinding[]>("reset_shortcut", { action });
}

export function resetShortcuts() {
  return invoke<ShortcutBinding[]>("reset_shortcuts");
}

export function onShortcutsChanged(handler: (bindings: ShortcutBinding[]) => void): Promise<UnlistenFn> {
  return listen<ShortcutBinding[]>("shortcuts-changed", (event) => handler(event.payload));
}

export function getPageRules() {
  return invoke<PageRules>("get_page_rules");
}

export function updateSiteControl(host: string, patch: SitePatch) {
  return invoke<PageRules>("update_site_control", { host, patch });
}

export function saveUserScript(script: UserScript) {
  return invoke<PageRules>("save_user_script", { script });
}

export function deleteUserScript(id: string) {
  return invoke<PageRules>("delete_user_script", { id });
}

export function onPageRulesChanged(handler: (rules: PageRules) => void): Promise<UnlistenFn> {
  return listen<PageRules>("page-rules-changed", (event) => handler(event.payload));
}

export function getScripting() {
  return invoke<ScriptFile>("get_scripting");
}

export function savePageScript(script: PageScript) {
  return invoke<ScriptFile>("save_page_script", { script });
}

export function deletePageScript(id: string) {
  return invoke<ScriptFile>("delete_page_script", { id });
}

export function onScriptingChanged(handler: (file: ScriptFile) => void): Promise<UnlistenFn> {
  return listen<ScriptFile>("scripting-changed", (event) => handler(event.payload));
}

export function pyodideReady() {
  return invoke<boolean>("pyodide_ready");
}

export function runPageScript(
  tabId: number,
  language: string,
  source: string,
  expression = false,
  runId = 0,
) {
  return invoke<ScriptRun>("run_page_script", { tabId, language, source, expression, runId });
}

/** Interrupts a run started with the same `runId`. */
export function stopPageScript(tabId: number, runId: number) {
  return invoke<void>("stop_page_script", { tabId, runId });
}

export function getSettings() {
  return invoke<BrowserSettings>("get_settings");
}

export function saveSettings(settings: BrowserSettings) {
  return invoke<BrowserSettings>("save_settings", { settings });
}

/** Records built-in pin location, pin status, and toolbar order on this profile when they are missing. */
export function ensureBuiltinToolbar(tools: BuiltinToolbarSeed[]) {
  return invoke<BrowserSettings>("ensure_builtin_toolbar", { tools });
}

export function defaultDownloadDir() {
  return invoke<string>("default_download_dir");
}

/** A free path for `name` in the download folder. Adds ` (1)`, ` (2)` and so on when the name is taken. */
export function uniqueDownloadPath(name: string) {
  return invoke<string>("unique_download_path", { name });
}

/** Settings as a new profile gets them. */
export function defaultSettings() {
  return invoke<BrowserSettings>("default_settings");
}

export function backdropSupport() {
  return invoke<BackdropSupport>("backdrop_support");
}

export function applicationPath(reveal: boolean) {
  return invoke<string>("application_path", { reveal });
}

export function updateStatus() {
  return invoke<UpdateStatus>("update_status");
}

export function checkForUpdate() {
  return invoke<UpdateStatus>("check_for_update");
}

/** Downloads and runs the installer. The browser closes and the new version opens. */
export function installUpdate() {
  return invoke<void>("install_update");
}

export function releaseNotes(version: string) {
  return invoke<ReleaseNotes>("release_notes", { version });
}

export function onUpdateStatus(handler: (status: UpdateStatus) => void): Promise<UnlistenFn> {
  return listen<UpdateStatus>("update-status", (event) => handler(event.payload));
}

export async function chooseFolder(title: string, defaultPath?: string) {
  const path = await open({ directory: true, multiple: false, title, defaultPath });
  return typeof path === "string" ? path : null;
}

export function onSettingsChanged(handler: (settings: BrowserSettings) => void): Promise<UnlistenFn> {
  return listen<BrowserSettings>("settings-changed", (event) => handler(event.payload));
}

export function getWindowsColorScheme() {
  return invoke<WindowsColorScheme>("windows_color_scheme");
}

/** Writes Windows light or dark mode. Sites that support `prefers-color-scheme` follow it. */
export function setWindowsColorScheme(scheme: WindowsColorScheme) {
  return invoke<WindowsColorScheme>("set_windows_color_scheme", { scheme });
}

export function onWindowsColorScheme(handler: (scheme: WindowsColorScheme) => void): Promise<UnlistenFn> {
  return listen<WindowsColorScheme>("windows-color-scheme", (event) => handler(event.payload));
}

export function getUserStyles() {
  return invoke<UserStyles>("get_user_styles");
}

export function saveUserStyles(css: string) {
  return invoke<UserStyles>("save_user_styles", { css });
}

export function reloadUserStyles() {
  return invoke<UserStyles>("reload_user_styles");
}

export function showUserStyles() {
  return invoke<void>("show_user_styles");
}

export function showSyncFolder() {
  return invoke<void>("show_sync_folder");
}

export function defaultUserStyles() {
  return invoke<string>("default_user_styles");
}

export function onUserStylesChanged(handler: (styles: UserStyles) => void): Promise<UnlistenFn> {
  return listen<UserStyles>("user-styles-changed", (event) => handler(event.payload));
}

export function syncStatus() {
  return invoke<SyncStatus>("sync_status");
}

export function createSyncFolder(path: string) {
  return invoke<SyncStatus>("create_sync_folder", { path });
}

export function selectSyncFolder(path: string) {
  return invoke<SyncStatus>("select_sync_folder", { path });
}

export function clearSyncFolder() {
  return invoke<SyncStatus>("clear_sync_folder");
}

export function onSyncStatus(handler: (status: SyncStatus) => void): Promise<UnlistenFn> {
  return listen<SyncStatus>("sync-status", (event) => handler(event.payload));
}

export function listSyncConflicts() {
  return invoke<SyncConflict[]>("list_sync_conflicts");
}

export function resolveSyncConflict(id: string, choice: "mine" | "theirs" | "merge" | "adopt") {
  return invoke<void>("resolve_sync_conflict", { id, choice });
}

export function cleanSyncOverlaps() {
  return invoke<void>("clean_sync_overlaps");
}

export function onSyncConflicts(handler: (conflicts: SyncConflict[]) => void): Promise<UnlistenFn> {
  return listen<SyncConflict[]>("sync-conflicts", (event) => handler(event.payload));
}

export function exportProfileArchive(path: string, password: string) {
  return invoke<void>("export_profile_archive", { path, password });
}

export function importProfileArchive(path: string, password: string) {
  return invoke<ImportedProfile>("import_profile_archive", { path, password });
}

export function searchHistory(query: string) {
  return invoke<HistoryHit[]>("search_history", { query });
}

export function checkBookmarkHealth() {
  return invoke<BookmarkHealthReport>("check_bookmark_health");
}

export function onBookmarkHealth(handler: (progress: BookmarkHealthProgress) => void): Promise<UnlistenFn> {
  return listen<BookmarkHealthProgress>("bookmark-health", (event) => handler(event.payload));
}

export async function pickSyncFolder(title: string) {
  const path = await open({ directory: true, multiple: false, title });
  if (path == null) {
    return null;
  }
  if (typeof path === "string" && path.trim()) {
    return path;
  }
  const detail = typeof path === "string" ? "an empty path" : JSON.stringify(path);
  throw new Error(`Couldn't read the selected folder. The dialog returned ${detail}.`);
}

export function listProfiles() {
  return invoke<BrowserProfile[]>("list_profiles");
}

/** Profiles that are stored on this computer. Guest is a temporary window, so it is left out. */
export function storedProfiles(profiles: BrowserProfile[]) {
  return profiles.filter((profile) => !profile.ephemeral);
}

export function onProfilesChanged(handler: (profiles: BrowserProfile[]) => void): Promise<UnlistenFn> {
  return listen<BrowserProfile[]>("profiles-changed", (event) => handler(event.payload));
}

export function createProfile(name: string) {
  return invoke<BrowserProfile[]>("create_profile", { name });
}

export function copyProfile(id: string, name: string, parts: ProfileCopyPart[]) {
  return invoke<BrowserProfile[]>("copy_profile", { id, name, parts });
}

/** Copies fine-tune sizes from another profile. Theme, font, and zoom stay. */
export function importStyleMetrics(profileId: string) {
  return invoke<BrowserSettings>("import_style_metrics", { profileId });
}

export function openProfile(id: string) {
  return invoke<void>("open_profile", { id });
}

export function installProfileShortcut(id: string) {
  return invoke<BrowserProfile[]>("install_profile_shortcut", { id });
}

export function saveProfileShortcut(id: string, path: string) {
  return invoke<void>("save_profile_shortcut", { id, path });
}

export function deleteProfile(id: string) {
  return invoke<BrowserProfile[]>("delete_profile", { id });
}

export function listProfileIcons() {
  return invoke<ProfileIconChoice[]>("list_profile_icons");
}

export function listProfileIconColors() {
  return invoke<ProfileIconChoice[]>("list_profile_icon_colors");
}

export function setProfileIcon(id: string, iconId: string, path?: string) {
  return invoke<BrowserProfile[]>("set_profile_icon", { id, iconId, path });
}

export function setProfileIconColor(id: string, colorId: string) {
  return invoke<BrowserProfile[]>("set_profile_icon_color", { id, colorId });
}

export function pinProfileTaskbar(id: string) {
  return invoke<BrowserProfile[]>("pin_profile_taskbar", { id });
}

export function unpinProfileTaskbar(id: string) {
  return invoke<BrowserProfile[]>("unpin_profile_taskbar", { id });
}

export async function pickProfileIcon() {
  const path = await open({
    title: "Choose an icon",
    multiple: false,
    directory: false,
    filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "gif", "bmp", "ico"] }],
  });
  return typeof path === "string" ? path : null;
}

// Window

export function minimizeWindow() {
  return getCurrentWindow().minimize();
}

export function toggleMaximizeWindow() {
  return getCurrentWindow().toggleMaximize();
}

export function closeWindow() {
  return getCurrentWindow().close();
}

export function isWindowMaximized() {
  return getCurrentWindow().isMaximized();
}

export function onWindowResized(handler: () => void) {
  return getCurrentWindow().onResized(() => handler());
}

// Agent

export function agentStart(tabId: number, goal: string, options?: AgentStartOptions) {
  return invoke<number>("agent_start", { tabId, goal, options: options ?? null });
}

/** Replaces a user message and drops the chat after it, then runs again from there. */
export function agentEditMessage(runId: number, stepIndex: number | null, text: string) {
  return invoke<void>("agent_edit_message", { runId, stepIndex, text });
}

/** Sends a follow-up. A finished run continues with its history, in `tabId` when its own tab closed. */
export function agentContinue(runId: number, text: string, tabId?: number, attachments?: AgentAttachment[]) {
  return invoke<void>("agent_continue", {
    runId,
    text,
    tabId: tabId ?? null,
    attachments: attachments?.length ? attachments : null,
  });
}

/** Reads a local image or text file into an agent attachment. */
export function readAttachmentFile(path: string) {
  return invoke<AgentAttachment>("read_attachment_file", { path });
}

/** Opens a file picker for agent attachments (images and text-like files). */
export async function pickAgentFiles(): Promise<AgentAttachment[]> {
  const picked = await open({
    multiple: true,
    title: "Attach files",
    filters: [
      {
        name: "Images and text",
        extensions: ["png", "jpg", "jpeg", "webp", "gif", "txt", "md", "json", "csv", "log", "html", "htm", "css", "js", "ts", "tsx", "jsx"],
      },
    ],
  });
  const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
  if (!paths) {
    return [];
  }
  const out: AgentAttachment[] = [];
  for (const path of paths) {
    out.push(await readAttachmentFile(path));
  }
  return out;
}

export function agentSetAutonomy(runId: number, autonomy: AgentAutonomy) {
  return invoke<void>("agent_set_autonomy", { runId, autonomy });
}

export function agentSetAccess(runId: number, access: AgentAccess) {
  return invoke<void>("agent_set_access", { runId, access });
}

/** Visible windows the desktop picker can offer. Does not grant the agent control. */
export function listDesktopWindows() {
  return invoke<DesktopWindowInfo[]>("list_desktop_windows");
}

/** Installed programs the desktop picker can offer. Does not grant the agent permission to open them. */
export function listDesktopPrograms() {
  return invoke<DesktopProgramRef[]>("list_desktop_programs");
}

export function agentUpdatePlan(runId: number, plan: AgentPlanItem[]) {
  return invoke<void>("agent_update_plan", { runId, plan });
}

/** Allows this risk kind for the rest of the run (not payment/upload/budget). */
export function agentAllowRisk(runId: number, risk: string) {
  return invoke<void>("agent_allow_risk", { runId, risk });
}

/** Steers a run from the cockpit: `retry`, `skip`, `replan`, or `verify`. */
export function agentCockpit(runId: number, action: "retry" | "skip" | "replan" | "verify") {
  return invoke<void>("agent_cockpit", { runId, action });
}

export function agentDeleteRun(runId: number) {
  return invoke<void>("agent_delete_run", { runId });
}

/** One run with all its steps. */
export function agentRun(runId: number) {
  return invoke<AgentRun | null>("agent_run", { runId });
}

/** Saves a run's page actions as a flow and opens it. Returns the flow id. */
export function agentSaveFlow(runId: number) {
  return invoke<string>("agent_save_flow", { runId });
}

export function onAgentDelta(handler: (delta: AgentDelta) => void): Promise<UnlistenFn> {
  return listen<AgentDelta>("agent-delta", (event) => handler(event.payload));
}

export function agentTools() {
  return invoke<AgentToolRecipe[]>("agent_tools");
}

export function agentSaveTools(previous: AgentToolRecipe[], tools: AgentToolRecipe[]) {
  return invoke<AgentToolRecipe[]>("agent_save_tools", { previous, tools });
}

export function agentTestTool(test: AgentToolTest) {
  return invoke<string>("agent_test_tool", { ...test });
}

export function agentMemory() {
  return invoke<AgentMemoryItem[]>("agent_memory");
}

export function agentMemorySave(item: AgentMemoryItem) {
  return invoke<AgentMemoryItem>("agent_memory_save", { item });
}

export function agentMemoryDelete(id: string) {
  return invoke<void>("agent_memory_delete", { id });
}

export function onAgentMemoryChanged(handler: (items: AgentMemoryItem[]) => void): Promise<UnlistenFn> {
  return listen<AgentMemoryItem[]>("agent-memory-changed", (event) => handler(event.payload));
}

export function agentStop(runId: number) {
  return invoke<void>("agent_stop", { runId });
}

export function agentStopDesktop() {
  return invoke<boolean>("agent_stop_desktop");
}

export function agentAnswer(runId: number, approvalId: number, allow: boolean) {
  return invoke<void>("agent_answer", { runId, approvalId, allow });
}

/** Accepts or dismisses the JavaScript dialog the run is waiting on. */
export function agentAnswerDialog(runId: number, accept: boolean, text = "") {
  return invoke<void>("agent_answer_dialog", { runId, accept, text });
}

export function agentReply(runId: number, text: string, attachments?: AgentAttachment[]) {
  return invoke<void>("agent_reply", {
    runId,
    text,
    attachments: attachments?.length ? attachments : null,
  });
}

export function agentTakeOver(runId: number) {
  return invoke<void>("agent_take_over", { runId });
}

export function agentResume(runId: number) {
  return invoke<void>("agent_resume", { runId });
}

export function agentRuns() {
  return invoke<AgentRun[]>("agent_runs");
}

export function agentClear() {
  return invoke<void>("agent_clear");
}

export function agentShowTab(tabId: number) {
  return invoke<void>("agent_show_tab", { tabId });
}

export function agentRateStep(runId: number, stepIndex: number, rating: number, note = "", saveCorrection = false) {
  return invoke<AgentRun>("agent_rate_step", { runId, stepIndex, rating, note, saveCorrection });
}

export function agentSetRunGold(runId: number, gold: boolean) {
  return invoke<AgentRun>("agent_set_run_gold", { runId, gold });
}

export function agentPreviewPromptContext(url: string, goal: string) {
  return invoke<PromptMemorySelection>("agent_preview_prompt_context", { url, goal });
}

export function currentWebviewLabel() {
  return getCurrentWebview().label;
}

export function agentTabFrame(tabId: number) {
  return invoke<AgentTabFrame | null>("agent_tab_frame", { tabId });
}

export function agentPickTarget(tabId: number, mode: "element" | "list" = "element") {
  return invoke<AgentPickedTarget | null>("agent_pick_target", { tabId, mode });
}

export function agentSetAssertions(runId: number, assertions: AssertionSpec[]) {
  return invoke<AgentRun>("agent_set_assertions", { runId, assertions });
}

export function agentRunAssertions(runId: number, one?: AssertionSpec) {
  return invoke<AssertionResult[]>("agent_run_assertions", { runId, one: one ?? null });
}

export function agentDraftPlaybook(runId: number, stepIndices?: number[] | null, useAi = false) {
  return invoke<PlaybookDraft>("agent_draft_playbook", { runId, stepIndices: stepIndices ?? null, useAi });
}

export function agentPromotePlaybook(runId: number, draft: PlaybookDraft) {
  return invoke<Flow>("agent_promote_playbook", { runId, draft });
}

export function agentCaptureDiagnostics(tabId: number) {
  return invoke<AgentDiagnostics>("agent_capture_diagnostics", { tabId });
}

export function agentAuditImage(imageId: string) {
  return invoke<string | null>("agent_audit_image", { imageId });
}

export function agentAuditLog(limit = 80, tab?: number | null, since?: number | null) {
  return invoke<AuditEntry[]>("agent_audit_log", { limit, tab: tab ?? null, since: since ?? null });
}

export function onAutomationAudit(handler: (entry: AuditEntry) => void): Promise<UnlistenFn> {
  return listen<AuditEntry>("automation-audit", (event) => handler(event.payload));
}

export function agentForkRun(runId: number, stepIndex: number, options: ForkOptions = {}) {
  return invoke<number>("agent_fork_run", { runId, stepIndex, options });
}

export function agentDemoStart(
  tabId: number,
  goal: string,
  scope: "tab" | "tabs" | "browser" | "desktop" = "tab",
  tabIds: number[] = [],
) {
  return invoke<AgentDemoState>("agent_demo_start", { tabId, goal, scope, tabIds });
}

export function agentDemoStop(options: DemoDistillOptions) {
  return invoke<DistilledDemo | null>("agent_demo_stop", { options });
}

export function agentDemoCurrent() {
  return invoke<AgentDemoState | null>("agent_demo_current");
}

export function onAgentDemoChanged(handler: (demo: AgentDemoState | null) => void): Promise<UnlistenFn> {
  return listen<AgentDemoState | null>("agent-demo-changed", (event) => handler(event.payload));
}

export function agentTrainingSummary() {
  return invoke<TrainingSummary>("agent_training_summary");
}

export function agentListPreferences() {
  return invoke<PreferencePair[]>("agent_list_preferences");
}

export function agentDeletePreference(id: string) {
  return invoke<boolean>("agent_delete_preference", { id });
}

export function agentPreviewScrub(runIds: number[]) {
  return invoke<ScrubPreview>("agent_preview_scrub", { runIds });
}

export async function agentExportDataset(
  kind: "sft" | "dpo",
  format: "openai_chat" | "anthropic_messages" | "unsloth_sharegpt",
  runIds: number[],
  pairIds: string[] = [],
) {
  const path = await save({
    title: kind === "dpo" ? "Export DPO JSONL" : "Export SFT JSONL",
    defaultPath: kind === "dpo" ? "agent-dpo.jsonl" : `agent-sft-${format}.jsonl`,
    filters: [{ name: "JSONL", extensions: ["jsonl"] }],
  });
  if (typeof path !== "string") {
    return null;
  }
  return invoke<DatasetExportResult>("agent_export_dataset", { kind, format, runIds, pairIds, path });
}

export async function agentExportFinetuneBundle(baseModel: string, runIds: number[]) {
  const dirPath = await open({
    title: "Choose folder for fine-tuning bundle",
    directory: true,
    multiple: false,
  });
  if (typeof dirPath !== "string") {
    return null;
  }
  return invoke<BundleExportResult>("agent_export_finetune_bundle", { dirPath, baseModel, runIds });
}

export function agentStopChildren(parentId: number) {
  return invoke<number>("agent_stop_children", { parentId });
}

export function agentSteerHelpers(parentId: number, text: string) {
  return invoke<number>("agent_steer_helpers", { parentId, text });
}

export function agentStartArena(
  tabId: number,
  goal: string,
  entries: ArenaEntry[],
  mode: "models" | "tabs",
  options?: AgentStartOptions,
) {
  return invoke<ArenaSession>("agent_start_arena", { tabId, goal, entries, mode, options: options ?? null });
}

export function agentStopArena(arenaId: string) {
  return invoke<number>("agent_stop_arena", { arenaId });
}

export function agentPickArenaWinner(arenaId: string, winnerRunId: number, closeLosers = false) {
  return invoke<void>("agent_pick_arena_winner", { arenaId, winnerRunId, closeLosers });
}

export function listAiModelsForProvider(provider: string) {
  return invoke<string[]>("list_ai_models_for_provider", { provider });
}

export function agentEvalList() {
  return invoke<EvalSuite[]>("agent_eval_list");
}

export function agentEvalSaveSuite(suite: EvalSuite) {
  return invoke<EvalSuite>("agent_eval_save_suite", { suite });
}

export function agentEvalDeleteSuite(id: string) {
  return invoke<boolean>("agent_eval_delete_suite", { id });
}

export function agentEvalPromoteRun(runId: number, suiteId: string) {
  return invoke<EvalSuite>("agent_eval_promote_run", { runId, suiteId });
}

export function agentEvalStart(suiteId: string, targets: ModelTarget[]) {
  return invoke<EvalRun>("agent_eval_start", { suiteId, targets });
}

export function agentEvalStop(evalRunId: string) {
  return invoke<void>("agent_eval_stop", { evalRunId });
}

export function agentEvalResults(suiteId?: string | null) {
  return invoke<EvalRun[]>("agent_eval_results", { suiteId: suiteId ?? null });
}

export function onAgentEvalChanged(handler: (run: EvalRun) => void): Promise<UnlistenFn> {
  return listen<EvalRun>("agent-eval-changed", (event) => handler(event.payload));
}

export function agentPromoteSchedule(runId: number, request: SchedulePromotionRequest) {
  return invoke<Flow>("agent_promote_schedule", { runId, request });
}

export function previewCronTimes(cron: string, count = 3) {
  return invoke<number[]>("preview_cron_times", { cron, count });
}

export function playbookExportPreview(source: { flowId?: string; runId?: number }) {
  return invoke<PlaybookExportPreview>("playbook_export_preview", {
    flowId: source.flowId ?? null,
    runId: source.runId ?? null,
  });
}

export async function playbookExport(
  source: { flowId?: string; runId?: number },
  format: "ceplaybook" | "playwright",
): Promise<string | null> {
  const path = await save({
    title: format === "playwright" ? "Export Playwright test" : "Export portable playbook",
    defaultPath: format === "playwright" ? "playbook.spec.ts" : "playbook.ceplaybook.json",
    filters: [
      format === "playwright"
        ? { name: "Playwright", extensions: ["ts"] }
        : { name: "CE Playbook", extensions: ["json"] },
    ],
  });
  if (typeof path !== "string") {
    return null;
  }
  return invoke<string>("playbook_export", {
    flowId: source.flowId ?? null,
    runId: source.runId ?? null,
    path,
    format,
  });
}

export async function playbookImportPreview(): Promise<PlaybookImportPreview | null> {
  const path = await open({
    title: "Import CE Playbook",
    multiple: false,
    directory: false,
    filters: [{ name: "CE Playbook", extensions: ["json"] }],
  });
  if (typeof path !== "string") {
    return null;
  }
  return invoke<PlaybookImportPreview>("playbook_import_preview", { path });
}

export function playbookImportCommit(
  bundle: PlaybookBundle,
  variableOverrides: Record<string, string> = {},
  enableTriggers = false,
) {
  return invoke<Flow>("playbook_import_commit", { bundle, variableOverrides, enableTriggers });
}

export function onAgentChanged(handler: (runs: AgentRun[]) => void): Promise<UnlistenFn> {
  return listen<AgentRun[]>("agent-changed", (event) => handler(event.payload));
}

/** Opens or closes the automations panel beside this window's pages. `open` forces a state. */
export function toggleAutomationPanel(open?: boolean) {
  return invoke<boolean>("toggle_automation_panel", { open: open ?? null });
}

/** Opens or closes the scripting panel beside this window's pages. `open` forces a state. */
export function toggleScriptingPanel(open?: boolean) {
  return invoke<boolean>("toggle_scripting_panel", { open: open ?? null });
}

/** Opens the scripting panel in its own window and closes the docked one. */
export function openScriptingWindow() {
  return invoke<void>("open_scripting_window");
}

/** Opens or closes the console beside this window's pages. `open` forces a state. */
export function toggleConsolePanel(open?: boolean) {
  return invoke<boolean>("toggle_console_panel", { open: open ?? null });
}

/** Opens the console in its own window and closes the docked one. */
export function openConsoleWindow() {
  return invoke<void>("open_console_window");
}

/** Listens to `tabId` while this window's console is open. */
export function consoleArm(window: string, tabId: number) {
  return invoke<void>("console_arm", { window, tabId });
}

/** Stops listening when this window's console is closed. */
export function consoleDisarm(window: string) {
  return invoke<void>("console_disarm", { window });
}

/** Runs `expression` in the page's main world and returns the live value. */
export function consoleEvaluate(tabId: number, expression: string) {
  return invoke<ConsoleEvaluation>("console_evaluate", { tabId, expression });
}

/** Own properties of a live console object. */
export function consoleProperties(tabId: number, objectId: string) {
  return invoke<ConsoleProperty[]>("console_properties", { tabId, objectId });
}

/** Names that complete `expression`, which is the text before the cursor. */
export function consoleComplete(tabId: number, expression: string) {
  return invoke<string[]>("console_complete", { tabId, expression });
}

/** A bounded JSON copy of a live object. */
export function consoleJson(tabId: number, objectId: string) {
  return invoke<string>("console_json", { tabId, objectId });
}

/** Scrolls a node into view and highlights it. */
export function consoleReveal(tabId: number, objectId: string) {
  return invoke<void>("console_reveal", { tabId, objectId });
}

/** Turns element picking on or off. Returns whether it is on. */
export function consolePick(tabId: number, enabled: boolean) {
  return invoke<boolean>("console_pick", { tabId, enabled });
}

export function onConsoleMessage(handler: (message: ConsoleMessage) => void) {
  return listen<ConsoleMessage>("console-message", (event) => handler(event.payload));
}

export function onConsoleCleared(handler: (message: { tabId: number }) => void) {
  return listen<{ tabId: number }>("console-cleared", (event) => handler(event.payload));
}

/** Tells every webview that this tab's console log was cleared. */
export function notifyConsoleCleared(tabId: number) {
  return emit("console-cleared", { tabId });
}

export function onConsoleReset(handler: (message: ConsoleReset) => void) {
  return listen<ConsoleReset>("console-reset", (event) => handler(event.payload));
}

export function onConsolePicked(handler: (message: ConsolePicked) => void) {
  return listen<ConsolePicked>("console-picked", (event) => handler(event.payload));
}

/** Follows the mouse until the button comes up and remembers the agent panel width. */
export function resizeAgentPanel() {
  return invoke<void>("resize_agent_panel");
}

export function collapseSidePanel(id: string, collapsed?: boolean) {
  return invoke<void>("collapse_side_panel", { id, collapsed: collapsed ?? null });
}

export function closeSidePanel(id: string) {
  return invoke<void>("close_side_panel", { id });
}

/** Keeps a docked panel open on every tab in the window, or only on the current tab. */
export function pinSidePanel(id: string, pinned: boolean) {
  return invoke<void>("pin_side_panel", { id, pinned });
}

/** Moves an open side panel to the left or right edge and remembers that side. */
export function setSidePanelEdge(id: string, side: HostPanelSide) {
  return invoke<void>("set_side_panel_edge", { id, side });
}

/** Follows the mouse and resizes one docked panel. */
export function resizeSidePanel(id: string) {
  return invoke<void>("resize_side_panel", { id });
}

/** Follows the mouse and reorders one docked panel along its edge. */
export function reorderSidePanel(id: string) {
  return invoke<void>("reorder_side_panel", { id });
}

export function nudgeSidePanel(id: string, delta: number) {
  return invoke<void>("nudge_side_panel", { id, delta });
}

/** Reports that a built-in side panel's initial render is ready to appear in the dock. */
export function notifyPanelReady() {
  return invoke<void>("panel_ready");
}

export type SidePanelsLayout = {
  label: string;
  sidePanels: SidePanelInfo[];
};

export function onSidePanelsLayout(handler: (layout: SidePanelsLayout) => void): Promise<UnlistenFn> {
  return listen<SidePanelsLayout>("side-panels-layout", (event) => handler(event.payload));
}

/** Sets the open agent panel width in CSS pixels and remembers it. */
export function setAgentPanelWidth(width: number) {
  return invoke<void>("set_agent_panel_width", { width });
}

// Automation secrets and MCP

export function automationSecretNames() {
  return invoke<string[]>("automation_secret_names");
}

export function setAutomationSecret(name: string, value: string) {
  return invoke<string[]>("set_automation_secret", { name, value });
}

export function clearAutomationSecret(name: string) {
  return invoke<string[]>("clear_automation_secret", { name });
}

export function mcpStatus() {
  return invoke<McpStatus>("mcp_status");
}

export function regenerateMcpToken() {
  return invoke<McpStatus>("regenerate_mcp_token");
}

export function onMcpChanged(handler: (status: McpStatus) => void): Promise<UnlistenFn> {
  return listen<McpStatus>("mcp-changed", (event) => handler(event.payload));
}

// Flows

export function automationsSnapshot() {
  return invoke<AutomationsSnapshot>("automations_snapshot");
}

export function onAutomationsChanged(handler: (snapshot: AutomationsSnapshot) => void): Promise<UnlistenFn> {
  return listen<AutomationsSnapshot>("automations-changed", (event) => handler(event.payload));
}

export function saveFlow(flow: Flow) {
  return invoke<Flow>("save_flow", { flow });
}

export function deleteFlow(id: string) {
  return invoke<void>("delete_flow", { id });
}

/** Starts a run and returns its id. `options` runs part of the flow or stays on the tab's page. */
export function runFlow(id: string, tabId?: number, options?: FlowRunOptions) {
  return invoke<number>("run_flow", { id, tabId: tabId ?? null, options: options ?? null });
}

export function stopFlowRun(runId: number) {
  return invoke<void>("stop_flow_run", { runId });
}

export function clearFlowRuns() {
  return invoke<void>("clear_flow_runs");
}

/** The screenshot saved when a run's step failed, as a `data:` URL. */
export function flowRunShot(runId: number, index: number) {
  return invoke<string | null>("flow_run_shot", { runId, index });
}

export function duplicateFlow(id: string) {
  return invoke<Flow>("duplicate_flow", { id });
}

export function setFlowPaused(id: string, paused: boolean) {
  return invoke<void>("set_flow_paused", { id, paused });
}

/** Asks where to save the flow and writes it there. Returns false when the dialog was closed. */
export async function exportFlow(id: string, name: string) {
  const path = await save({
    title: "Export flow",
    defaultPath: `${(name || "flow").replace(/[\\/:*?"<>|]+/g, " ").trim() || "flow"}.ceflow.json`,
    filters: [{ name: "Flow", extensions: ["json"] }],
  });
  if (!path) {
    return false;
  }
  await invoke<void>("export_flow", { id, path });
  return true;
}

/** Asks for an exported flow file and saves it as a new flow. Returns null when the dialog was closed. */
export async function importFlow() {
  const path = await open({
    title: "Import a flow",
    multiple: false,
    directory: false,
    filters: [{ name: "Flow", extensions: ["json"] }],
  });
  if (typeof path !== "string") {
    return null;
  }
  return invoke<Flow>("import_flow", { path });
}

/** Lets the user click the element a step should use in the tab. Null when cancelled. */
export function flowPickTarget(tabId: number) {
  return invoke<FlowTarget | null>("flow_pick_target", { tabId });
}

/** Looks for a step's element in the tab and outlines it when found. */
export function flowTestTarget(tabId: number, target: FlowTarget) {
  return invoke<FlowTargetTest>("flow_test_target", { tabId, target });
}

/** Records in the tab. With `flowId`, saving adds the steps to the end of that flow. */
export function startFlowRecording(tabId: number, flowId?: string) {
  return invoke<void>("start_flow_recording", { tabId, flowId: flowId ?? null });
}

/** Ends the flow recording. `save` stores the steps and returns the id of the flow that holds them. */
export function stopFlowRecording(save: boolean) {
  return invoke<string | null>("stop_flow_recording", { save });
}

export function removeRecordedStep(index: number) {
  return invoke<void>("recording_remove_step", { index });
}

export function flowPlaywright(id: string) {
  return invoke<string>("flow_playwright", { id });
}

export function flowStepControl(runId: number, action: "next" | "continue" | "skip" | "abort") {
  return invoke<void>("flow_step_control", { runId, action });
}

export function flowSetBreakpoints(runId: number, indices: number[]) {
  return invoke<void>("flow_set_breakpoints", { runId, indices });
}

export function openAutomations(section?: string) {
  return invoke<void>("open_automations", { section: section ?? null });
}

// Extraction

export function extractPick(tabId: number) {
  return invoke<ExtractPick | null>("extract_pick", { tabId });
}

/** Lets the user pick a list on the page, then reads, saves and shows it. `null` when they cancel. */
export function extractPickSave(tabId: number, options: ExtractOptions) {
  return invoke<DatasetInfo | null>("extract_pick_save", { tabId, options });
}

export function extractRun(tabId: number, spec: ExtractSpec, options: ExtractOptions) {
  return invoke<DatasetInfo>("extract_run", { tabId, spec, options });
}

export function extractAi(tabId: number, instruction: string, options: ExtractOptions) {
  return invoke<DatasetInfo>("extract_ai", { tabId, instruction, options });
}

export function extractCrawl(urls: string[], spec: ExtractSpec | null, instruction: string, name: string) {
  return invoke<DatasetInfo>("extract_crawl", { urls, spec, instruction, name });
}

export function extractSniff(tabId: number) {
  return invoke<SniffedEndpoint[]>("extract_sniff", { tabId });
}

export function extractEndpoint(tabId: number, url: string, name: string) {
  return invoke<DatasetInfo>("extract_endpoint", { tabId, url, name });
}

export function getDataset(id: string) {
  return invoke<Dataset>("get_dataset", { id });
}

export function deleteDataset(id: string) {
  return invoke<void>("delete_dataset", { id });
}

export function renameDataset(id: string, name: string) {
  return invoke<void>("rename_dataset", { id, name });
}

export function copyDataset(id: string, format: DatasetFormat) {
  return invoke<void>("copy_dataset", { id, format });
}

export async function exportDataset(id: string, format: DatasetFormat, name: string) {
  const path = await save({
    title: "Export dataset",
    defaultPath: `${name || "dataset"}.${format}`,
    filters: [{ name: format.toUpperCase(), extensions: [format] }],
  });
  if (!path) {
    return false;
  }
  await invoke<void>("export_dataset", { id, format, path });
  return true;
}

// Debug HUD. The backend refuses these while the Debug HUD extension is off.

/** Shows or hides this window's debug HUD. Resolves to whether it is now shown. */
export function debugToggleHud() {
  return invoke<boolean>("debug_toggle_hud");
}

/** The IPC records and log lines the backend still holds. */
export function debugSnapshot() {
  return invoke<DebugSnapshot>("debug_snapshot");
}

export function debugClear(target: DebugFeedTarget) {
  return invoke<void>("debug_clear", { target });
}

/** Logs this webview's console errors and warnings in the backend feed, under stream `console`. */
export function debugRecordConsole(batch: DebugConsoleEntry[]) {
  return invoke<void>("debug_record_console", { batch });
}

export function debugWebviews() {
  return invoke<DebugWebview[]>("debug_webviews");
}

/** Draws a border around the webview `label` until it is cleared, or clears it when `label`
 * already has it. Resolves to whether `label` is outlined now. */
export function debugOutline(label: string) {
  return invoke<boolean>("debug_outline", { label });
}

export function debugClearOutline() {
  return invoke<void>("debug_clear_outline");
}

/** Docked tools for a tab, the WebView2 inspector window for any other webview. */
export function debugOpenDevtools(label: string) {
  return invoke<void>("debug_open_devtools", { label });
}

export function debugReloadWebview(label: string) {
  return invoke<void>("debug_reload_webview", { label });
}

export function debugPaths() {
  return invoke<DebugPaths>("debug_paths");
}

/** Only paths that `debugPaths` reported can be shown. */
export function debugRevealPath(path: string) {
  return invoke<void>("debug_reveal_path", { path });
}

/** New IPC records and log lines, sent to this HUD in batches. */
export function onDebugFeed(handler: (feed: DebugFeed) => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen<DebugFeed>("debug-feed", (event) => handler(event.payload));
}

/** The webview the outline window is drawn around now. */
export function onDebugOutline(handler: (label: string) => void): Promise<UnlistenFn> {
  return getCurrentWebview().listen<string>("debug-outline", (event) => handler(event.payload));
}

/** Moves this borderless window with the pointer until the button is released. */
export function startWindowDrag() {
  return getCurrentWindow().startDragging();
}

/** Resizes this borderless window from its bottom-right corner until the button is released. */
export function startWindowResize() {
  return getCurrentWindow().startResizeDragging("SouthEast");
}

/** This window's content size in CSS px. */
export async function windowLogicalSize() {
  const appWindow = getCurrentWindow();
  const [size, scale] = await Promise.all([appWindow.innerSize(), appWindow.scaleFactor()]);
  return size.toLogical(scale);
}

export function setWindowLogicalSize(width: number, height: number) {
  return getCurrentWindow().setSize(new LogicalSize(width, height));
}

import type {
  Step,
  StepsCaptureTarget,
  StepsControlsMode,
  StepsExportFormat,
  StepsExportRequest,
  StepsSessionEntry,
  StepsSessionPatch,
  StepsSessionView,
  StepsSettings,
  StepsStartRequest,
  StepsState,
  StepsStatus,
} from "@type/browser";

export function stepsState() {
  return invoke<StepsState>("steps_state");
}

export function stepsSave(settings: StepsSettings) {
  return invoke<StepsState>("steps_save", { settings });
}

export function stepsStart(request: StepsStartRequest = {}) {
  return invoke<StepsStatus>("steps_start", { request });
}

export function stepsTargets() {
  return invoke<StepsCaptureTarget[]>("steps_targets");
}

export function stepsStop() {
  return invoke<StepsSessionEntry>("steps_stop");
}

export function stepsPause() {
  return invoke<StepsStatus>("steps_pause");
}

export function stepsResume() {
  return invoke<StepsStatus>("steps_resume");
}

export function stepsStatus() {
  return invoke<StepsStatus>("steps_status");
}

export function stepsSetMask(masked: boolean) {
  return invoke<StepsStatus>("steps_set_mask", { masked });
}

export function stepsAddComment(text: string) {
  return invoke<void>("steps_add_comment", { text });
}

export function stepsAddScreenshot() {
  return invoke<void>("steps_add_screenshot");
}

export function stepsSetControlsMode(mode: StepsControlsMode) {
  return invoke<void>("steps_controls_mode", { mode });
}

export function stepsLibrary() {
  return invoke<StepsSessionEntry[]>("steps_library");
}

export function stepsSession(id: string) {
  return invoke<StepsSessionView>("steps_session", { id });
}

export function stepsUpdateSession(patch: StepsSessionPatch) {
  return invoke<StepsSessionView>("steps_update_session", { patch });
}

export function stepsRename(id: string, title: string) {
  return invoke<StepsSessionView>("steps_rename", { id, title });
}

export function stepsInsertComment(id: string, index: number, text: string) {
  return invoke<StepsSessionView>("steps_insert_comment", { id, index, text });
}

export function stepsDelete(id: string) {
  return invoke<void>("steps_delete", { id });
}

export function stepsImage(id: string, file: string) {
  return invoke<string>("steps_image", { id, file });
}

export function stepsExport(request: StepsExportRequest) {
  return invoke<string>("steps_export", { request });
}

export function stepsCopyText(id: string) {
  return invoke<void>("steps_copy_text", { id });
}

const EXPORT_FILTERS: Record<StepsExportFormat, { name: string; extension: string }> = {
  html: { name: "Web page", extension: "html" },
  markdown: { name: "Markdown", extension: "md" },
  text: { name: "Text file", extension: "txt" },
  pdfView: { name: "PDF", extension: "pdf" },
  pdfPrint: { name: "PDF", extension: "pdf" },
  video: { name: "Video", extension: "mp4" },
  zip: { name: "ZIP archive", extension: "zip" },
};

export async function chooseStepsExportPath(title: string, format: StepsExportFormat) {
  const filter = EXPORT_FILTERS[format];
  const stem = title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "Steps";
  return save({
    defaultPath: `${stem}.${filter.extension}`,
    filters: [{ name: filter.name, extensions: [filter.extension] }],
  });
}

export async function chooseStepsFolder(current: string) {
  const picked = await open({ directory: true, defaultPath: current || undefined });
  return typeof picked === "string" ? picked : null;
}

export function onStepsSettings(handler: (settings: StepsSettings) => void) {
  return listen<StepsSettings>("steps-settings", (event) => handler(event.payload));
}

export function onStepsStatus(handler: (status: StepsStatus) => void) {
  return listen<StepsStatus>("steps-status", (event) => handler(event.payload));
}

export function onStepsStep(handler: (step: Step) => void) {
  return listen<Step>("steps-step", (event) => handler(event.payload));
}

export function onStepsSaved(handler: (entry: StepsSessionEntry) => void) {
  return listen<StepsSessionEntry>("steps-saved", (event) => handler(event.payload));
}

export function onStepsError(handler: (message: string) => void) {
  return listen<string>("steps-error", (event) => handler(event.payload));
}
