export type TabInfo = {
  id: number;
  /** Display URL. Internal pages use `ce://<page>`. */
  url: string;
  title: string;
  favicon: string | null;
  pinned: boolean;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  zoom: number;
  /** False for restored tabs whose page has not been loaded yet. */
  loaded: boolean;
  /** Browser window that shows this tab. The first window is `main`. */
  window: string;
  /** The page is playing sound. */
  audible: boolean;
  /** Muted by the user. Background muting from settings does not set this. */
  muted: boolean;
  /** The page is suspended until the tab is shown again. */
  sleeping: boolean;
  groupId: number | null;
  /** Seconds between automatic reloads. Zero is off. */
  refreshSecs: number;
  /** Compare the page text before each reload and mark the tab when it differs. */
  watchChanges: boolean;
  /** The watched page changed since this tab was last selected. */
  changed: boolean;
  /** An InPrivate tab. It is not saved and it is left out of history. */
  ephemeral: boolean;
  /** Page errors since the last navigation. */
  errors: number;
  /** A site notification arrived since this tab was last selected. */
  notified: boolean;
  /** The page stopped answering. Cleared on the next navigation, or once it recovers. */
  unresponsive: boolean;
  /** `#rrggbb` from the site's theme color or favicon. */
  accent: string | null;
  /** Registrable domain of an http(s) page, such as `example.co.uk`. Empty for other pages. */
  site: string;
  /** When the tab was last selected, in milliseconds since 1970. Zero until it is shown. */
  lastActive: number;
  /** Load progress from 0 to 100. */
  progress: number;
  /** Why the page can't be shown. The browser UI draws this in place of the page. */
  failure: TabFailure | null;
  /** Bytes the page used just before it went to sleep. Zero while awake or when unknown. */
  sleepSaved: number;
  /** An agent, flow, or MCP client is driving this page. */
  automated: boolean;
};

/** One tab's place in a strip, in screen CSS pixels along the strip axis. */
export type TabStripSlot = {
  /** Strip index, the way `moveTab` counts it. */
  index: number;
  start: number;
  end: number;
};

/** Where a window's tab strip is on screen, so a dragged tab can land on it. */
export type TabStripLayout = {
  /** `x` for the top strip, `y` for the sidebar. */
  axis: "x" | "y";
  x: number;
  y: number;
  width: number;
  height: number;
  slots: TabStripSlot[];
};

/** Pointer position while a tab is dragged, in screen CSS pixels. `id` is null when the drag ends. */
export type TabDragHover = {
  id: number | null;
  x: number;
  y: number;
  /** Later events replace earlier ones. */
  token: number;
};

export type TabFailureKind = "crashed" | "offline" | "dns" | "certificate" | "timeout" | "refused" | "other";

export type TabFailure = {
  kind: TabFailureKind;
  /** Address that failed, so Retry can load it again. */
  url: string;
  /** WebView2 error name, for example `HOST_NAME_NOT_RESOLVED`. */
  code: string;
  /** Extra text, such as the certificate issuer and expiry. */
  detail: string;
};

/** One tab as it was when it closed. */
export type ClosedTab = {
  url: string;
  title: string;
  favicon: string | null;
  pinned: boolean;
  index: number;
  window: string;
};

export type ClosedGroup = {
  name: string;
  color: TabGroupColor;
  container: string;
};

/** A closed tab, a closed group, or tabs closed together. Restored as one. */
export type ClosedEntry = {
  id: number;
  /** Milliseconds since 1970. */
  closedAt: number;
  kind: "tab" | "group" | "batch";
  group: ClosedGroup | null;
  tabs: ClosedTab[];
};

export type SplitView = {
  left: number;
  right: number;
  /** Share of the page area the left tab takes, 0.2 to 0.8. */
  ratio: number;
};

export type DevtoolsDock = {
  /** Share of the page area the pages keep. Either panel can shrink to 10% of the window width. */
  ratio: number;
  /** The column is on screen. Fullscreen keeps the dock open with this false. */
  visible: boolean;
};

export type PageViewport = {
  /** CSS pixels. The page view is this size. */
  width: number;
  height: number;
  /** Black cutout over the top of the page. */
  cutout: boolean;
  /** Home indicator along the bottom of the page. */
  homeBar: boolean;
  /** Installed standalone web app. The page extends under the status bar and home indicator. */
  installed: boolean;
  /** An iOS keyboard slides up over the page when a text field is focused, and its keys type into that field. */
  keyboard: boolean;
};

export type WindowTabs = {
  label: string;
  activeId: number | null;
  fullscreen: boolean;
  split: SplitView | null;
  /** Docked page inspector. Null until the user opens it. */
  devtools: DevtoolsDock | null;
  /** Address of the open peek, if any. */
  peekUrl: string | null;
  /** Fixed CSS size of the tab that has DevTools open. Null on every other tab. */
  viewport: PageViewport | null;
  /** The agent panel is in the dock, including while its rail is collapsed. */
  agentPanel: boolean;
  /** The automations panel is in the dock, including while its rail is collapsed. */
  automationPanel: boolean;
  /** The scripting panel is in the dock, including while its rail is collapsed. */
  scriptingPanel: boolean;
  /** The console panel is in the dock, including while its rail is collapsed. */
  consolePanel: boolean;
  /** Sum of the docked columns, in CSS pixels. Zero when the dock is closed. */
  sidePanelWidth: number;
  /** `left` or `right` when every open column shares that side. Empty when the dock is closed or split across both sides. */
  sidePanelEdge: "" | "left" | "right";
  /** Open panels, nearest to the page first within each edge. */
  sidePanels: SidePanelInfo[];
};

/** One docked panel. `width` is the expanded column; a collapsed panel is a rail. */
export type SidePanelInfo = {
  id: string;
  title: string;
  edge: "left" | "right";
  width: number;
  collapsed: boolean;
  resizable: boolean;
  /** Open on every tab in the window, including tabs opened later. */
  pinned: boolean;
  /** The panel's document has finished its initial load and is ready on screen. */
  loaded: boolean;
};

export type ExternalBrowser = {
  id: string;
  name: string;
};

export type SiteCookie = {
  name: string;
  value: string;
  domain: string;
  path: string;
};

export type NetworkSpeed = {
  online: boolean;
  name: string;
  kind: "wifi" | "ethernet" | "other" | "offline";
  downBps: number;
  upBps: number;
  /** Negotiated link speed, bits per second. Zero when unknown. */
  linkBps: number;
  /** Wi-Fi signal 0–100. Null on a wired link. */
  signal: number | null;
  /** Round trip to the default gateway, milliseconds. Null until a probe lands. */
  rttMs: number | null;
  /** Round trip to 1.1.1.1, milliseconds. Null until a probe lands. */
  pingMs: number | null;
  /** Mean gap between consecutive public pings, milliseconds. Null until two land. */
  jitterMs: number | null;
  /** IPv4 of the connected adapter, or IPv6 when it has no IPv4. */
  ipAddress: string | null;
  /** Address a public server sees for this connection. */
  externalIp: string | null;
};

export type SpeedTestPhase = "latency" | "download" | "upload";

export type SpeedTestProgress = {
  phase: SpeedTestPhase;
  bytes: number;
  /** Bytes per second for the phase in progress. */
  bps: number;
};

/** Finished capacity test. Rates are bytes per second. */
export type SpeedTestResult = {
  downBps: number;
  upBps: number;
  latencyMs: number | null;
  /** Unix milliseconds when the test finished. */
  at: number;
};

export type AiProviderId = "vercel" | "local";

export type AiProviderSlot = {
  endpoint: string;
  model: string;
  /** `low`, `medium`, or `high`. Empty keeps the provider default. */
  thinking: string;
};

export type AiProviders = {
  vercel: AiProviderSlot;
  /** Inactive slots retained for settings compatibility. */
  openai: AiProviderSlot;
  claude: AiProviderSlot;
  custom: AiProviderSlot;
  local: AiProviderSlot;
};

/** Whether a provider key is saved. The key itself never crosses the bridge. */
export type AiKeyStatus = {
  hasKey: boolean;
  /** Last four characters, when a saved key could be read. */
  hint: string;
  /** A matching environment variable is set and no saved key is in use. */
  fromEnv: boolean;
  /** Ciphertext is present but this Windows user cannot read it. */
  unreadable: boolean;
};

export type StoragePair = {
  key: string;
  value: string;
};

/** Result of clearing a site's cookies, storage and service workers. */
export type SiteDataCleared = {
  /** Registrable domain whose data was removed, such as `example.com`. */
  site: string;
  cookies: number;
};

export type TabGroupColor = "grey" | "blue" | "red" | "yellow" | "green" | "pink" | "purple" | "cyan" | "orange";

export type TabGroup = {
  id: number;
  name: string;
  color: TabGroupColor;
  collapsed: boolean;
  window: string;
  /** Empty uses the default profile. */
  container: string;
};

export type TabsSnapshot = {
  tabs: TabInfo[];
  activeId: number | null;
  /** Selected tabs in strip order. Includes the active tab whenever one is open. */
  selectedIds: number[];
  canReopen: boolean;
  fullscreen: boolean;
  /** One entry per browser window, with that window's active tab. */
  windows: WindowTabs[];
  groups: TabGroup[];
};

export type DarkMode = {
  enabled: boolean;
  /** Percent, 50 to 150. */
  brightness: number;
  contrast: number;
};

/** Controls stored for one site. A rule for a host also covers its subdomains. */
export type SiteControl = {
  forceInteraction: boolean;
  cleanPage: boolean;
  dark: DarkMode;
  /** Empty keeps the browser's normal user agent. */
  userAgent: string;
  /** 1 leaves the page's own speed. */
  videoSpeed: number;
  blockScript: boolean;
  blockImages: boolean;
  blockFonts: boolean;
  /** CSS selectors hidden by the element zapper. */
  hidden: string[];
  /** `default`, `none`, `origin` or `same-origin`. */
  referrer: ReferrerMode;
  /** Page zoom in percent remembered for this site. Zero follows the default page zoom. */
  zoom: number;
  /** Ctrl+scroll over the page does not zoom this site. Older files omit this. */
  pageZoomDomain: boolean;
  /** Full addresses on this site where Ctrl+scroll over the page does not zoom. */
  pageZoomUrls: string[];
};

export type ReferrerMode = "default" | "none" | "origin" | "same-origin";

export type UserScript = {
  id: string;
  name: string;
  enabled: boolean;
  /** Empty matches every site. */
  hosts: string[];
  css: string;
  js: string;
};

export type ScriptLanguage = "javascript" | "typescript" | "python" | "css";

/** `domain` runs on every page of the host. `url` runs only on the stored address. */
export type ScriptScope = "domain" | "url";

/** One script stored for a site in `scripting.json`. */
export type PageScript = {
  id: string;
  name: string;
  /** Host without a leading `www.`. Subdomains of this host match too. */
  domain: string;
  /** Full page address, without a hash or a trailing slash. */
  url: string;
  /** Where the script runs. Older files omit this and run on the whole domain. */
  scope: ScriptScope;
  language: ScriptLanguage;
  enabled: boolean;
  /** Run again each time a matching page loads. */
  runOnLoad: boolean;
  source: string;
  /** JavaScript emitted for JavaScript and TypeScript. The stylesheet for CSS. Empty for Python. */
  compiled: string;
};

export type ScriptFile = {
  scripts: PageScript[];
};

export type ScriptLog = {
  level: string;
  text: string;
};

export type ScriptRun = {
  logs: ScriptLog[];
  value: string | null;
  error: string | null;
};

/** One property inside a console preview. */
export type ConsolePreviewEntry = {
  name: string;
  type: string;
  value: string;
};

/** A value from the page, either a primitive or a live object. */
export type ConsoleValue = {
  type: string;
  subtype: string;
  className: string;
  description: string;
  value: unknown;
  objectId: string;
  overflow: boolean;
  preview: ConsolePreviewEntry[];
};

export type ConsoleStackFrame = {
  functionName: string;
  url: string;
  line: number;
  column: number;
};

export type ConsoleTable = {
  columns: string[];
  rows: string[][];
};

/** A console API call or an uncaught exception from the page. */
export type ConsoleMessage = {
  tabId: number;
  id: number;
  level: string;
  timestamp: number;
  origin: string;
  args: ConsoleValue[];
  stack: ConsoleStackFrame[];
  text: string;
  table: ConsoleTable | null;
};

/** The value of an expression run in the page. */
export type ConsoleEvaluation = {
  error: boolean;
  value: ConsoleValue;
  stack: ConsoleStackFrame[];
  text: string;
};

export type ConsoleProperty = {
  name: string;
  value: ConsoleValue;
};

export type ConsoleReset = {
  tabId: number;
  url: string;
  /** Wall time in milliseconds. Rows logged after this belong to the new document. */
  at: number;
};

export type ConsolePicked = {
  tabId: number;
  value: ConsoleValue;
};

export type PageRules = {
  sites: Record<string, SiteControl>;
  scripts: UserScript[];
};

/** Absent fields stay as they are. */
export type SitePatch = {
  forceInteraction?: boolean;
  cleanPage?: boolean;
  darkEnabled?: boolean;
  brightness?: number;
  contrast?: number;
  userAgent?: string;
  videoSpeed?: number;
  blockScript?: boolean;
  blockImages?: boolean;
  blockFonts?: boolean;
  hide?: string;
  clearHidden?: boolean;
  referrer?: ReferrerMode;
  /** Percent. Zero forgets the site's zoom. */
  zoom?: number;
  /** Ctrl+scroll over the page does not zoom this site. */
  pageZoomDomain?: boolean;
  /**
   * When set, `pageUrl` is added to or removed from the full-address list.
   * `true` turns page zoom off for that address.
   */
  pageZoomUrl?: boolean;
  /** Full page address used with `pageZoomUrl`. */
  pageUrl?: string;
};

export type PeekInfo = {
  window: string;
  url: string;
  title: string;
  favicon: string | null;
};

export type ProfileMode = { ephemeral: boolean; minimal: boolean };

export type BrowserCommand =
  | "guest-print"
  | "exit-guest"
  | `address-action:${string}`
  | `activate-extension:${string}`
  | "focus-address"
  | "new-tab"
  | "find"
  | "find-all"
  | "bookmark"
  | "downloads"
  | "palette"
  | "tab-search"
  | "shortcut-sheet"
  | "tab-switcher"
  | "tab-switcher-back"
  | "tab-overview";

export type PopupKind =
  | "guest-menu"
  | "guest-tab"
  | "downloads"
  | "history"
  | "bookmark-edit"
  | "bookmark-folder"
  | "bookmarks-bar-menu"
  | "bookmarks-bar-overflow"
  | "bookmark-add"
  | "bookmark-rename"
  | "tab-menu"
  | "address-bar-ellipsis-menu"
  | "address-overflow"
  | "extensions-menu"
  | "status"
  | "omnibox"
  | "page-capture"
  | "media-grid"
  | "extract"
  | "ad-blocker"
  | "extension-pin"
  | "pin-menu"
  | "tab-group"
  | "tab-group-menu"
  | "page-controls"
  | "clear-site-data"
  | "network"
  | "network-speed"
  | "toast"
  | "tab-search"
  | "tab-switcher"
  | "tab-overview"
  | "tab-hover"
  | "shortcut-sheet"
  | "unresponsive"
  | "site-info"
  | "http-confirm"
  | "find-all"
  | "profile-switcher"
  | "permission";

/** Windows app theme. Sites that support `prefers-color-scheme` follow this. */
export type WindowsColorScheme = "light" | "dark";

/** A theme shown over the saved one. `commit` stores it before the settings file catches up. */
export type ThemePreview = {
  theme: string | null;
  commit: boolean;
};

/** A UI font shown over the saved one. `commit` stores it before the settings file catches up. */
export type FontPreview = {
  font: string | null;
  commit: boolean;
};

/**
 * Where a popup sits against its anchor. `bottom-*` hangs below (or above, near the bottom of
 * the screen), `right-start`/`left-start` sit beside it with matching tops, `point` puts the
 * top-left corner on a click, and `center` puts the popup in the middle of the window.
 */
export type PopupPlacement =
  | "bottom-start"
  | "bottom-end"
  | "bottom-center"
  | "right-start"
  | "left-start"
  | "point"
  | "center";

/** Logical px in the webview that asks for the popup. */
export type PopupRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type PopupRequest = {
  kind: PopupKind;
  /** URL query string read by the popup page. For `extension` it is the extension id. */
  params?: string;
  /** Button or point the popup hangs from. A point has no width or height. */
  anchor: PopupRect;
  placement?: PopupPlacement;
  /** Popups that take focus close when they lose it. */
  focus?: boolean;
  /** Opens beside the popup that asks instead of replacing it. */
  child?: boolean;
  /** Replaces the popup that asks and keeps the menus under it. */
  replace?: boolean;
  /** Logical px. The popup is at least this wide. */
  minWidth?: number;
};

/** What a popup window shows. Its size report carries `token`. */
export type PopupShow = {
  kind: PopupKind;
  params: string;
  token: number;
  /** 0 for a popup opened from the browser UI, one more for each submenu. */
  level: number;
};

export type PopupChange = {
  kind: PopupKind | null;
  params: string | null;
};

export type BookmarkNode = {
  id: string;
  title: string;
  /** Null for folders and dividers. */
  url: string | null;
  /** Null for links and dividers. */
  children: BookmarkNode[] | null;
  /** A divider has no address and no children. */
  separator: boolean;
  addedAt: number;
};

export type BookmarkTree = {
  bar: BookmarkNode;
  other: BookmarkNode;
};

/** One-shot order for the bookmarks directly inside a folder. */
export type BookmarkSort = "name" | "foldersTop" | "foldersBottom";

/** A bookmark or folder waiting to be pasted. Each paste inserts a new copy. */
export type BookmarkClipboard = {
  kind: "link" | "folder";
  title: string;
};

/** A cached site icon. `host` is the lowercase URL hostname. `dataUrl` is a PNG data URL. */
export type SiteFavicon = {
  host: string;
  dataUrl: string;
};

export type DownloadState = "inProgress" | "paused" | "completed" | "cancelled" | "interrupted";

export type DownloadItem = {
  id: number;
  agentRun?: { id: number; started: number };
  url: string;
  fileName: string;
  path: string;
  mimeType: string;
  totalBytes: number | null;
  receivedBytes: number;
  state: DownloadState;
  startedAt: number;
  finishedAt: number | null;
  canResume: boolean;
  /** Saved with range requests instead of the single WebView2 download. */
  accelerated: boolean;
  ranges: { start: number; end: number; received: number }[];
  /** Windows name of the computer that saved this file. Empty when an older list could not tell. */
  computerName: string;
  /** The finished file is no longer on this computer. */
  missing: boolean;
};

export type HistoryItem = {
  id: number;
  url: string;
  title: string;
  visitCount: number;
  lastVisited: number;
  /** Visits that began with the address typed into the address bar. */
  typedCount: number;
};

export type HostPanelSide = "left" | "right";

export type SearchEngine =
  | "google"
  | "bing"
  | "duckduckgo"
  | "brave"
  | "startpage"
  | "kagi"
  | "mojeek"
  | "custom";

/** How one file type opens inside the browser. */
export type FileHandler = {
  /** Lowercase extension without a dot, such as `pdf`. */
  extension: string;
  /** Page opened in a tab. The file is placed on that page's file input. Empty when `native` is set. */
  url: string;
  /** Element id of the file input. Empty uses the first file input on the page. */
  inputId: string;
  /** Profile id that opens this type when another program opens the file. Empty uses an open profile, or the default profile. A file opened from this profile, including its downloads, stays in this window. */
  profile: string;
  /** Opens the file in Edge's PDF viewer. Only pdf uses this. */
  native: boolean;
};

/** Legacy toolbar edge retained for saved profiles. */
export type ToolbarSide = "top" | "right";

/** Where folders and bookmarks sit on the bookmarks bar. */
export type BookmarksBarAlign = "left" | "center" | "right";

/** The bookmark the editor last placed, or the folder created after it. */
export type BookmarkEditorLastPlace = {
  parentId: string;
  /** Empty when a folder was just created: the next bookmark goes at the end of `parentId`. */
  bookmarkId: string;
  /** Index of that bookmark. The next one uses this when the bookmark is gone. */
  index: number;
};

/** Stroke of a bookmark divider. */
export type BookmarkDividerLine = "solid" | "dashed" | "dotted" | "double";

/** Ends of a bookmark divider. */
export type BookmarkDividerShape = "square" | "round" | "pill";

/** Default pin for one built-in tool. A profile records this when it has no choice of its own yet. */
export type BuiltinToolbarSeed = {
  id: string;
  /** New tools default to the address row. */
  address: boolean;
};

/** Where a tool or extension is shown. Any combination can be set. All clear means unpinned. */
export type ToolbarPlacement = {
  /** Shown next to the address bar. */
  primary: boolean;
  /** Legacy secondary pins are displayed as primary pins. */
  secondary: boolean;
  /** Shown inside the address field, to the left of the bookmark star. */
  ab: boolean;
};

export type DeskDriveKeyStatus = {
  entries: [slot: string, label: string][];
  profiles: { role: string; adapter: string; provider: string; origin: string; required: boolean }[] | null;
};
export type DeskDriveKeyInput = { slot: string; label: string; key: string; approvedOrigin?: string };

export type DeskDriveTargeting = {
  automationMs: number;
  ocr: boolean;
  endpoint: string;
  model: string;
  allowRemote: boolean;
};
export type DeskDriveTargetingStatus = { automation: boolean; ocr: boolean };
export type DeskDriveIconResult = {
  icon: string;
  outcome: "hit" | "miss" | "falsePositive" | "absent" | "unresolved" | "invalid" | "error";
  elapsedMs: number;
};

export type DeskDriveConfig = {
  targeting: DeskDriveTargeting;
  routes: string;
  credentials: Record<string, string>;
  microphone: string;
  textOnly: boolean;
  synthesis: string;
  voice: string;
  speechModel: string;
  speechEndpoint: string;
  scale: number;
  offset: number;
  focusBorder: boolean;
  focusBorderWidth: number;
  focusBorderColor: string;
  bottom: boolean;
};
export type DeskDriveMicResult = { text: string; peak: number; error: string | null };
export type DeskDriveMicUpdate = { id: number } & Partial<DeskDriveMicResult>;
export interface DeskDriveDebugFeed {
  enabled: boolean;
  revision: number;
  rows: {
    id: number;
    turn: number;
    request: number;
    observation: number;
    bounds: {x:number; y:number; width:number; height:number} | null;
    at: number;
    kind: string;
    text: string;
    model: string;
    elapsed: number | null;
    hasImage: boolean;
    audioMs: number | null;
  }[];
}

export type DeskDriveAction = "clearConversation" | "start" | "stop" | "status" | "showNumbers" | "sources" | "previewSource" | "source" | "devices" | "inputLevels" | "test" | "pause" | "resume" | "edit" | "command" | "cancel" | "confirm" | "reject" | "mic" | "mute" | "expand" | "settings" | "playback" | "meter" | "stopMeter";
export type DeskDriveSession = {
  activity?: string | null;
  hasStarted?: boolean;
  source?: string;
  history?: {command: string | null; answer: string | null}[];
  id: number;
  state: "idle" | "starting" | "ready" | "listening" | "running" | "paused" | "editing" | "reviewing" | "terminated" | "offline";
  level?: number;
  muted?: boolean;
  speaking?: boolean;
  recording?: boolean;
  microphone?: string;
  scale?: number;
  textOnly?: boolean;
  partial?: string;
  command?: string;
  answer?: string;
  action?: string;
  error?: string;
  review?: {id: number; summary: string};
};
export type BrowserSettings = {
  deskDrive: DeskDriveConfig;
  searchEngine: SearchEngine;
  customSearchUrl: string;
  homePage: string;
  startup: "restore" | "home";
  /** URLs pinned every time this profile starts. */
  pinnedTabs: string[];
  /** Empty means the system Downloads folder. */
  downloadDir: string;
  askWhereToSave: boolean;
  /** Files of 8 MB or more use four connections when the server accepts ranges. */
  accelerateDownloads: boolean;
  /** Empty keeps the name the site suggested. */
  downloadNameTemplate: string;
  showBookmarksBar: boolean;
  /** Folder icons on the bookmarks bar. Off leaves folder titles only. Site favicons always show. */
  bookmarksBarFolderIcons: boolean;
  /** Where folders and bookmarks sit on the bookmarks bar. */
  bookmarksBarAlign: BookmarksBarAlign;
  /** Text size of bookmarks on the bar, in rem. */
  bookmarksBarTextSize: number;
  /** Side padding of bookmarks on the bar, in rem. Top and bottom get half. */
  bookmarksBarPadding: number;
  /** Text size of rows in a bookmark folder menu, in rem. */
  bookmarkFolderTextSize: number;
  /** Side padding of rows in a bookmark folder menu, in rem. Top and bottom get half. */
  bookmarkFolderPadding: number;
  /** Text size of the bookmarks bar context menu, in rem. */
  bookmarksBarMenuTextSize: number;
  /** Side padding of rows in the bookmarks bar context menu, in rem. Top and bottom get half. */
  bookmarksBarMenuPadding: number;
  /** Favicon and folder icon on the bookmarks bar, in rem. */
  bookmarksBarIconSize: number;
  /** Minimum height of a bookmarks bar item, in rem. */
  bookmarksBarHeight: number;
  /** Space on each side of a vertical divider on the bookmarks bar, in rem. */
  bookmarksBarDividerPadding: number;
  /** Width of a vertical divider on the bookmarks bar, in CSS pixels. */
  bookmarksBarDividerThickness: number;
  /** How much of the bar height a vertical divider fills, as a percent. */
  bookmarksBarDividerLength: number;
  /** Stroke of a vertical divider on the bookmarks bar. */
  bookmarksBarDividerLine: BookmarkDividerLine;
  /** Ends of a vertical divider on the bookmarks bar. */
  bookmarksBarDividerShape: BookmarkDividerShape;
  /** Icon in a bookmark folder menu, in rem. */
  bookmarkFolderIconSize: number;
  /** Retired single padding above and below a plain horizontal divider. */
  bookmarkDividerPadding: number;
  /** Space above a plain horizontal divider, in rem. */
  bookmarkDividerPaddingTop: number;
  /** Space below a plain horizontal divider, in rem. */
  bookmarkDividerPaddingBottom: number;
  /** Space above a horizontal divider that has a label, in rem. */
  bookmarkDividerLabelPaddingTop: number;
  /** Space below a horizontal divider that has a label, in rem. */
  bookmarkDividerLabelPaddingBottom: number;
  /** Space at each end of a horizontal bookmark divider, in rem. */
  bookmarkDividerInset: number;
  /** Width of a horizontal bookmark divider, in CSS pixels. */
  bookmarkDividerThickness: number;
  /** How much of the row a horizontal bookmark divider fills, as a percent. */
  bookmarkDividerLength: number;
  /** Stroke of a horizontal bookmark divider. */
  bookmarkDividerLine: BookmarkDividerLine;
  /** Ends of a horizontal bookmark divider. */
  bookmarkDividerShape: BookmarkDividerShape;
  /** Icon in the bookmarks bar context menu, in rem. */
  bookmarksBarMenuIconSize: number;
  /** Width of the bookmarks bar context menu, in CSS pixels at 100% UI size. */
  bookmarksBarMenuWidth: number;
  /** Text size of the bookmark editor, in rem. */
  bookmarkEditorTextSize: number;
  /** Padding around the bookmark editor, in rem. */
  bookmarkEditorPadding: number;
  /** Side padding of a row in the bookmark editor, in rem. Top and bottom get half. */
  bookmarkEditorRowPadding: number;
  /** Favicon in the bookmark editor's place list, in rem. */
  bookmarkEditorIconSize: number;
  /** Height of the place list in the bookmark editor, in rem. */
  bookmarkEditorListHeight: number;
  /** Width of the bookmark editor, in CSS pixels at 100% UI size. */
  bookmarkEditorWidth: number;
  /**
   * Bookmark the editor last saved. A new bookmark is placed beside it.
   * Null when the editor has not saved one yet. An older file omits this.
   */
  bookmarkEditorLastPlace: BookmarkEditorLastPlace | null;
  /** The status bar under every page. */
  showStatusBar: boolean;
  /** Memory, time and the other status readings. Off leaves the version and zoom. */
  statusStats: boolean;
  theme: string;
  colorMode: "dark" | "light" | "system";
  /** Browser UI font. `system` keeps Segoe UI. */
  uiFont: string;
  /** Font for the agent panel and ce://agent. Defaults to Atkinson Hyperlegible. */
  agentFont: string;
  uiZoom: number;
  /** Default website zoom, as a percent. */
  pageZoom: number;
  /** Shared sync folder. Empty when sync is off. This path stays on this computer. */
  syncFolder: string;
  /** Last choices in the Print to PDF editor. */
  /** Last choices in the Page to PNG popover. */
  pageCapture: PageCaptureSettings;
  /** Last choices in the Webpage to Markdown popover. */
  pageMarkdown: PageMarkdownSettings;
  /** Extension ids left off the toolbars. Empty means every enabled extension stays pinned. */
  hiddenToolbarExtensions: string[];
  /** Tools without a saved pin default to the address row unless explicitly hidden. */
  toolbarPlacements: Record<string, ToolbarPlacement>;
  /** Order of pinned toolbar icons. Empty keeps the built-in order, then extensions. */
  toolbarOrder: string[];
  /** Built-in tool ids the user turned off. Empty means every built-in tool stays on. */
  disabledBuiltinTools: string[];
  /**
   * True after dev-tool defaults have been applied.
   * An older file omits this. A dev build leaves Debug HUD on. A release build turns it off until it is enabled.
   */
  devToolsSettled: boolean;
  /** Legacy toolbar orientation retained for saved profiles. */
  verticalToolbar: boolean;
  /** Edge where the tools toolbar sits. Empty until an older file is read, which uses `verticalToolbar`. */
  toolbarSide: ToolbarSide | "";
  /** Legacy toolbar label preference. */
  verticalToolbarLabels: boolean;
  /** Ctrl+Shift+T toggles the pinned icons beside the address field. */
  showToolsToolbar: boolean;
  /** Tint the active tab and address bar from the site's color. */
  siteAccent: boolean;
  /** Site theme color or favicon along the top of pinned tabs. */
  pinTabBorder: boolean;
  /** Active AI provider. */
  aiProvider: AiProviderId;
  /** Endpoint and model remembered for each provider. Keys are not included. */
  aiProviders: AiProviders;
  disabledGatewayModels: string[];
  /** Restores the window and focuses the address bar. */
  summonHotkey: string;
  /** On battery, background tabs sleep sooner and the visible page stays near 30 frames a second. */
  batterySaver: boolean;
  /** Built-in ad blocker. */
  adblock: AdblockSettings;
  /** `horizontal` puts tabs above the address bar, `vertical` in a sidebar on the left. */
  tabLayout: "horizontal" | "vertical";
  /** The vertical sidebar shows icons only. */
  verticalTabsCollapsed: boolean;
  /** Width of the expanded vertical sidebar in CSS pixels, 160 to 400. */
  verticalTabsWidth: number;
  /** Tabs that are not on screen are muted. */
  muteBackgroundTabs: boolean;
  /** Shift+click on a link opens it in a peek instead of a new tab. */
  peekOnShiftClick: boolean;
  tabSleep: TabSleepSettings;
  /** Closing the last tab in a window closes that window. The last window quits. On unless turned off. */
  closeWindowWithLastTab: boolean;
  /** Drop `utm_*` and other click identifiers from URLs. */
  stripTracking: boolean;
  /** Add stable noise to canvas, WebGL and audio reads. */
  fingerprintShield: boolean;
  /** Load `http` pages over `https` unless the site is excepted. */
  httpsOnly: boolean;
  /** Hosts that may stay on `http`. */
  httpsExceptions: string[];
  /** Save page text on this computer so history search can match words from the page. */
  indexPageText: boolean;
  /** Ctrl+Tab order: `strip` follows the tab strip, `recent` goes to the last used tab first. */
  tabCycleOrder: "strip" | "recent";
  /** In recent order, Ctrl+Tab shows a switcher with thumbnails until Ctrl is released. */
  tabSwitcher: boolean;
  /** Windows draws this behind the tab strip and toolbars. */
  windowBackdrop: "none" | "mica" | "acrylic";
  /** Check for a new version at startup and once a day. */
  autoUpdate: boolean;
  /** Version that last ran. */
  lastSeenVersion: string;
  /** Resting on a tab shows a small preview of its page. */
  tabHoverPreview: boolean;
  /** Console errors on a page draw the red line along the bottom of its tab. */
  tabConsoleErrors: boolean;
  /** Preferred width of a horizontal tab, in CSS pixels. Tabs shrink when the strip is full. */
  tabWidth: number;
  /** Text size of a tab title, in rem. */
  tabItemTextSize: number;
  /** Side padding of a tab, in rem. Top and bottom get half. */
  tabItemPadding: number;
  /** Text size of the tab context menu, in rem. */
  tabMenuTextSize: number;
  /** Side padding of rows in the tab context menu, in rem. Top and bottom get half. */
  tabMenuPadding: number;
  /** Minimum height of a horizontal tab, in rem. */
  tabItemHeight: number;
  /** Favicon on a tab, in rem. The close icon is 0.875 times this. */
  tabIconSize: number;
  /** Icon in the tab context menu, in rem. */
  tabMenuIconSize: number;
  /** Minimum height of a tab context menu row, in rem. Zero keeps the height of the text and padding. */
  tabMenuHeight: number;
  /** Width of the tab context menu, in CSS pixels at 100% UI size. */
  tabMenuWidth: number;
  /** Text size of shared menu rows, in rem. */
  menuTextSize: number;
  /** Side padding of shared menu rows, in rem. */
  menuPadding: number;
  /** Height of a shared menu row, in rem. */
  menuHeight: number;
  /** Icon in a shared menu row, in rem. */
  menuIconSize: number;
  /** Height of the address bar, in rem. */
  toolbarHeight: number;
  /** Address-bar and side-strip buttons, in rem. */
  toolbarButtonSize: number;
  /** Icons in those buttons, in rem. */
  toolbarIconSize: number;
  /** Height of the address field, in rem. */
  addressHeight: number;
  /** Text in the address field, in rem. */
  addressTextSize: number;
  /** Height of an omnibox suggestion, in rem. */
  omniboxRowHeight: number;
  /** Title in an omnibox suggestion, in rem. */
  omniboxTextSize: number;
  /** Icon in an omnibox suggestion, in rem. */
  omniboxIconSize: number;
  /** Address beside an omnibox title, in rem. */
  omniboxUrlSize: number;
  /** Width of the downloads panel, in CSS pixels at 100% UI size. */
  downloadsPanelWidth: number;
  /** File name in the downloads panel, in rem. */
  downloadsTextSize: number;
  /** Side padding of a downloads panel row, in rem. */
  downloadsPadding: number;
  /** Top and bottom padding of a downloads panel row, in rem. */
  downloadsRowPadding: number;
  /** File icon in the downloads panel, in rem. */
  downloadsIconSize: number;
  /** Width of the history popover, in CSS pixels at 100% UI size. */
  historyPanelWidth: number;
  /** Title in the history popover, in rem. */
  historyTextSize: number;
  /** Host and time in the history popover, in rem. */
  historyMetaSize: number;
  /** Side padding of a history popover row, in rem. */
  historyPadding: number;
  /** Top and bottom padding of a history popover row, in rem. */
  historyRowPadding: number;
  /** Favicon in the history popover, in rem. */
  historyIconSize: number;
  /** Corner or edge of the page area where toasts appear. */
  toastPosition: ToastPosition;
  /** Opens these file types in a browser tab. */
  fileHandlers: FileHandler[];
  /** Width of the docked side column, in CSS pixels. The agent panel opens no wider than 720. The automations panel may be saved wider, up to half the page. */
  agentPanelWidth: number;
  /** Edge of the page the docked agent panel sits on. */
  agentPanelEdge: HostPanelSide;
  /** Prompts offered in the agent panel. */
  agentSuggestions: string[];
  /** Hosts the agent will not read, screenshot, or answer about. Also blocked for automation. */
  aiBlockedSites: string[];
  /** Tokens of prompt text sent to the model. Older text is shortened to fit. 256 to 1,000,000. Default 128,000. */
  aiMaxInputTokens: number;
  /** Tokens a reply may use. 64 to 128,000. Default 16,384. */
  aiMaxOutputTokens: number;
  /** Agent, recorded flows, schedules, and the MCP server. */
  automation: AutomationSettings;
};

export type AutomationSettings = {
  enabled: boolean;
  /** Model for the agent. Blank uses the AI provider's model. */
  agentModel: string;
  /** Actions one agent run may take before it stops. */
  maxSteps: number;
  /** Ask before purchases, sends, deletes, uploads, and similar actions. */
  confirmSensitive: boolean;
  /** When not empty, automation may only open these hosts without asking. */
  allowedSites: string[];
  /** Hosts automation never touches. */
  blockedSites: string[];
  /** Send a screenshot with each step. Off sends the text snapshot only. */
  screenshotsToModel: boolean;
  mcpEnabled: boolean;
  mcpPort: number;
  /** MCP clients may read pages but not click, type, or navigate. */
  mcpReadOnly: boolean;
  /** MCP clients may run scripts in pages. */
  mcpAllowEvaluate: boolean;
  /** Scheduled flows and monitors run. */
  schedulerEnabled: boolean;
  /** Scheduled runs wait while the PC is on battery. */
  pauseOnBattery: boolean;
  /** Autonomy new agent runs start with. */
  defaultAutonomy: AgentAutonomy;
  /** Helper agents one run may have working at once, 0 to 6. Zero turns helpers off. */
  maxParallelAgents: number;
  /** The agent keeps notes across runs and reads them back. */
  agentMemory: boolean;
  /** Windows notification when a background run finishes or needs you. */
  agentNotify: boolean;
  /** The agent may run JavaScript in pages. */
  agentAllowScript: boolean;
  /** Show the model's reply as it is written. */
  streamReplies: boolean;
  /** The agent may use the mouse and keyboard outside the browser. */
  desktopControl: boolean;
  /** Guardrail profile id pinned per host (without leading `www.`). */
  domainProfiles?: Record<string, string>;
};

export type ToastPosition = "top-left" | "top-center" | "top-right" | "bottom-left" | "bottom-center" | "bottom-right";

/** One on-screen page in a status snapshot. */
export type StatusPage = {
  id: number;
  /** Renderer working set, in bytes. Null when it could not be matched. */
  tabUsed: number | null;
  /** Another open tab can share this renderer. */
  tabShared: boolean;
  /** JavaScript heap, in bytes, when the renderer process was not matched. */
  tabHeap: number | null;
  siteHost: string;
  siteAllTimeMs: number;
  tabSessionMs: number;
  /** The page is on screen, so the clocks keep counting from this snapshot. */
  shown: boolean;
};

/** Memory and time for the status bar. The flat fields are the focused window's active tab. */
export type StatusSnapshot = {
  version: string;
  startedAt: number;
  systemUsed: number;
  systemTotal: number;
  appUsed: number;
  tabUsed: number | null;
  tabShared: boolean;
  tabHeap: number | null;
  siteHost: string;
  siteAllTimeMs: number;
  tabSessionMs: number;
  batterySaver: boolean;
  pages: StatusPage[];
};

export type StatusText = {
  tabId: number;
  text: string;
};

/** Choices kept for the password generator, in the profile's `password.json`. */
export type Keyword = {
  keyword: string;
  title: string;
  /** `%s` is replaced with the query. */
  url: string;
};

export type ShortcutBinding = {
  action: string;
  label: string;
  /** One token, or two for a chord. Empty unbinds the action. */
  keys: string[];
  /** Cheat sheet heading. Filled by the browser and never saved. */
  category?: string;
};

export type TabSleepSettings = {
  enabled: boolean;
  /** Minutes a tab stays off screen before it sleeps, 5 to 720. */
  minutes: number;
  /** Older settings files may still contain this. Pinned tabs never sleep, and load clears it. */
  sleepPinned: boolean;
  /** Hosts that never sleep, lowercase and without a leading `www.`. */
  neverSleepSites: string[];
};

export type PermissionGrant = {
  origin: string;
  kind: "camera" | "microphone" | "location" | "notifications" | string;
  /** `allow` (every visit), `session` (until the browser exits), `deny`, or `asked`. */
  state: "allow" | "deny" | "session" | "asked" | string;
  /** WASAPI endpoint id. Empty uses the Windows default capture device. */
  deviceId: string;
  /** Friendly name matched against the page's device list. */
  deviceLabel: string;
};

export type MicrophoneDevice = {
  id: string;
  label: string;
  isDefault: boolean;
};

export type MicrophoneLevel = {
  deviceId: string;
  /** Peak from 0 to 1. */
  level: number;
};

export type MicrophoneCapture = {
  tabId: number;
  active: boolean;
};

export type Container = {
  id: string;
  name: string;
  color: TabGroupColor;
};

export type NetworkHeader = {
  name: string;
  value: string;
};

export type NetworkEntry = {
  id: number;
  method: string;
  url: string;
  kind: string;
  status: number | null;
  /** Unix milliseconds when the response arrived. */
  time: number;
  /** Milliseconds from the request start until the response, when the start was seen. */
  durationMs: number | null;
  requestHeaders: NetworkHeader[];
  responseHeaders: NetworkHeader[];
};

export type AdblockSettings = {
  enabled: boolean;
  /** Hosts where blocking is paused, lowercase and without a leading `www.`. */
  allowedSites: string[];
  sponsoredDisabledSites: string[];
  elementRules: Record<string, string[]>;
};

export type AdblockElementAction = "pick" | "preview" | "clear" | "apply";
export type AdblockElementResult = { choices?: string[]; matches?: number };

/** One kind of request blocked from a host, such as scripts or images. */
export type AdblockKind = {
  kind: string;
  count: number;
};

/** A host with requests blocked on the current page. */
export type AdblockHost = {
  host: string;
  count: number;
  /** Blocklist domain that matched. Same as `host` when the host itself is listed. */
  rule: string;
  kinds: AdblockKind[];
};

/** Requests blocked in a tab since its current page started loading. */
export type AdblockStats = {
  tabId: number;
  blocked: number;
  hosts: AdblockHost[];
};

export type PageCaptureSettings = {
  /** The whole document, not only what is on screen. */
  fullPage: boolean;
  /** Scroll through the page first so lazy images load. */
  loadLazy: boolean;
};

/** `article` keeps the main content. `page` keeps the whole document. */
export type MarkdownScope = "article" | "page";

export type PageMarkdownSettings = {
  scope: MarkdownScope;
  images: boolean;
  links: boolean;
  /** Title and source URL above the content. */
  header: boolean;
};

export type RecordingStatus = {
  running: boolean;
  secondsLeft: number;
  path: string | null;
  error: string | null;
};

export type MediaElement = {
  tabId: number;
  index: number;
  kind: string;
  /** Media address. Often a blob URL. */
  label: string;
  /** Title or accessible name on the element itself. */
  title: string;
  /** Poster image address, when the page set one. */
  poster: string;
  current: number;
  duration: number;
  paused: boolean;
  muted: boolean;
  /** 0 to 1. */
  volume: number;
  playbackRate: number;
  width: number;
  height: number;
  ended: boolean;
  tabTitle: string;
  tabUrl: string;
  favicon: string | null;
  site: string;
};

export type PageMedia = {
  url: string;
  kind: string;
  width: number;
  height: number;
};

export type PageCaptureResult = {
  /** Set when the image was saved to a file. */
  path: string | null;
  width: number;
  height: number;
  /** The page was taller than the capture limit, so the image stops early. */
  truncated: boolean;
};

/**
 * Sent by a built-in extension popover to its toolbar button. The button runs the job in the
 * browser UI, because a save dialog takes focus and closes the popover.
 */
export type PageToolRequest =
  | {
      tool: "page-capture";
      action:
        | "save"
        | "copy"
        | "region"
        | "edit"
        | "record-tab"
        | "record-area"
        | "record-window"
        | "stop-record"
        | "media"
        | "save-html"
        | "save-markdown"
        | "ocr"
        | "ocr-region";
      /** Browser window whose toolbar should run the job. */
      window: string;
      tabId: number;
      title: string;
      url: string;
      fullPage: boolean;
      loadLazy: boolean;
    };

export type UserStyles = {
  css: string;
  /** Path of this profile's styles.css. */
  path: string;
};

export type SyncStatus = {
  folder: string;
  error: string | null;
  /** True when `error` is a failure to write one of the files in the sync folder. */
  saveError: boolean;
  /** The Default profile chooses the folder. Other profiles follow it. */
  editable: boolean;
};

export type SyncConflict = {
  id: string;
  path: string;
  label: string;
  time: number;
  summary: string;
  canMerge: boolean;
  /** Numbered extra such as `history-text(1).json`. Empty for an edit conflict. */
  copy: string;
  /** True when the extra file matches the real file. */
  identical: boolean;
  /** False when the numbered file is the only copy. */
  canonicalPresent: boolean;
};

export type ImportedProfile = {
  id: string;
  name: string;
};

export type HistoryHit = HistoryItem & {
  /** Words from the page around the match. Empty when the title or address matched. */
  snippet: string;
};

export type BookmarkHealthBookmark = {
  id: string;
  title: string;
  url: string;
};

export type BookmarkDuplicateGroup = {
  url: string;
  bookmarks: BookmarkHealthBookmark[];
};

export type BookmarkHealthLink = {
  id: string;
  title: string;
  url: string;
  /** `dead`, `blocked`, or `unreachable`. */
  status: string;
  detail: string;
};

export type BookmarkHealthReport = {
  duplicates: BookmarkDuplicateGroup[];
  failed: BookmarkHealthLink[];
  checked: number;
};

export type BookmarkHealthProgress = {
  done: number;
  total: number;
};

/**
 * One part of a profile the copy dialog can include.
 * Keep this list in step with `COPY_PARTS` in `src-tauri/src/profiles.rs`.
 */
export type ProfileCopyPart =
  | "search"
  | "history"
  | "appearance"
  | "downloads"
  | "bookmarks"
  | "cookies"
  | "logins"
  | "siteData"
  | "tabs"
  | "startup"
  | "openTabs"
  | "privacy"
  | "adblock"
  | "ai"
  | "system"
  | "shortcuts"
  | "automation"
  | "window"
  | "icon";

export type BrowserProfile = {
  id: string;
  name: string;
  current: boolean;
  /** A Start menu shortcut exists for this profile. */
  startMenu: boolean;
  /** A taskbar shortcut exists for this profile. */
  taskbar: boolean;
  /** `default`, a preset id, `custom`, or `guest`. */
  iconId: string;
  /** PNG data URL of the icon used for the window, Start menu, and taskbar. */
  icon: string;
  /** Background color id. Empty keeps the icon's own color. */
  iconColor: string;
  /** Guest is a temporary private window. It is not saved with the other profiles. */
  ephemeral: boolean;
};

export type ProfileIconChoice = {
  id: string;
  label: string;
  /** PNG data URL. */
  icon: string;
  /** Background colors apply. Browser marks keep their own colors. */
  colorable: boolean;
};

export type OmniboxSuggestion = {
  kind: "search" | "url" | "bookmark" | "tab" | "history" | "answer" | "command";
  commandId?: string;
  group?: string;
  hint?: string;
  title: string;
  url: string;
  /** Set for `tab` suggestions: switching selects the open tab. */
  tabId?: number;
  /** Set for `history` suggestions, so Shift+Delete can remove the entry. */
  historyId?: number;
};

export type UpdateStatus = {
  current: string;
  /** A newer version that is ready to install. */
  available: string | null;
  /** Release notes for `available`. */
  notes: string;
  checking: boolean;
  installing: boolean;
  error: string | null;
  /** Milliseconds since 1970 of the last finished check. Zero before the first one. */
  checkedAt: number;
};

export type ReleaseNotes = {
  version: string;
  name: string;
  /** Markdown from the release page. */
  body: string;
  publishedAt: string;
  url: string;
};

export type BackdropSupport = {
  mica: boolean;
  acrylic: boolean;
  /** The setting asks for a backdrop the open window was not created for. A restart shows it. */
  restartNeeded: boolean;
};

/** One match for the results panel. */
export type FindHit = {
  index: number;
  before: string;
  text: string;
  after: string;
  /** A heading, a line in an editor, or how far down the page the match is. */
  location: string;
};

/** Text matches on one page. `index` is the highlighted match, or -1. */
export type FindResult = {
  count: number;
  index: number;
  /** Filled when the results panel is open. */
  hits?: FindHit[];
};

/** Matches in one tab for "Find in all tabs". */
export type FindTabResult = {
  id: number;
  title: string;
  url: string;
  /** Null when the tab was not searched. */
  count: number | null;
  /** Why the tab was not searched, such as `Not loaded`. */
  skipped: string;
};

export type CertificateInfo = {
  subject: string;
  issuer: string;
  /** Seconds since 1970. */
  validFrom: number;
  validTo: number;
  /** For example `TLS 1.3`. */
  protocol: string;
  cipher: string;
  keyExchange: string;
};

/** Connection, permissions and stored data for the site in one tab. */
export type SiteInfo = {
  url: string;
  host: string;
  /** `https://example.com`. Empty for pages that are not http or https. */
  origin: string;
  security: "secure" | "neutral" | "insecure" | "insecure-broken" | "unknown" | string;
  certificate: CertificateInfo | null;
  /** The certificate error for this host was passed this session. */
  certificateException: boolean;
  permissions: PermissionGrant[];
  /** Null when the page is not loaded. */
  cookies: number | null;
  /** Bytes in local storage, IndexedDB and caches. Null when unknown. */
  storageBytes: number | null;
  adsBlocked: number;
};

export type OmniboxState = {
  suggestions: OmniboxSuggestion[];
  selected: number;
};

// Automation

export type AgentStepKind = "think" | "action" | "tool" | "approved" | "blocked" | "error" | "user" | "answer";

/** `ask` waits for approval on sensitive actions. `auto` lets sends and new sites go ahead. `full` asks only before payments and uploads. */
export type AgentAutonomy = "ask" | "auto" | "full";

export type StepFeedback = {
  /** 1 = thumbs up, -1 = thumbs down, 0 = neutral. */
  rating: number;
  note: string;
  at: number;
};

/** One in-memory viewport capture at the agent's screenshot resolution. */
export type AgentTabFrame = {
  dataUrl: string;
  width: number;
  height: number;
};

export type AgentPickedTarget = {
  id: string;
  mode: "element" | "list" | (string & {});
  label: string;
  url: string;
  ref?: number | null;
  target?: FlowTarget | null;
  html: string;
  thumb?: string | null;
  extractSpec?: ExtractSpec | null;
  previewRows?: Record<string, unknown>[];
};

export type InjectedMemoryRef = {
  id: string;
  category: AgentMemoryCategory;
  site: string;
  text: string;
  score: number;
  reason: string;
};

export type PromptMemorySelection = {
  formatted: string;
  items: InjectedMemoryRef[];
  budgetUsed: number;
  budgetMax: number;
};

export type AssertionKind =
  | "urlMatch"
  | "textPresent"
  | "textAbsent"
  | "selectorCount"
  | "elementState"
  | "datasetSchema"
  | "outputJsonSchema"
  | "aiCheck";

export type AssertionSpec = {
  id: string;
  label: string;
  kind: AssertionKind;
  soft?: boolean;
  onFail?: "fail" | "retry";
  pattern?: string;
  mode?: string;
  text?: string;
  selector?: string;
  min?: number | null;
  max?: number | null;
  target?: FlowTarget | null;
  attr?: string;
  expected?: string;
  timeoutSecs?: number;
  minRows?: number;
  maxRows?: number | null;
  requiredColumns?: string[];
  nonEmptyColumns?: string[];
  requiredKeys?: string[];
  condition?: string;
};

export type AssertionResult = {
  id: string;
  label: string;
  kind: string;
  passed: boolean;
  soft: boolean;
  detail: string;
  actual: string;
  evaluatedAt: number;
};

export type VariableSpec = {
  name: string;
  label: string;
  kind: "text" | "url" | "number" | "date" | "secret" | "file";
  defaultValue: string;
  required: boolean;
  description: string;
};

export type PlaybookDraft = {
  runId: number;
  name: string;
  description: string;
  startUrl: string;
  steps: FlowStep[];
  variableSpecs: VariableSpec[];
  variables: Record<string, string>;
  assertions: AssertionSpec[];
  allowPasswordAutofill: boolean;
};

export type FlowBreakpoint = {
  index: number;
  kind: string;
  label: string;
  reason: string;
  risk: string;
  locatorBy: string;
  dryOk: boolean;
};

export type AgentArtifact = {
  kind: "dataset" | "file" | "table" | "json";
  title: string;
  datasetId?: string;
  columns?: string[];
  rowsPreview?: Record<string, unknown>[];
  totalRows?: number;
  path?: string;
  name?: string;
  mime?: string;
  preview?: string;
  data?: unknown;
};

export type AuditEntry = {
  at: number;
  source: string;
  tab: number;
  url: string;
  action: string;
  detail: string;
  /** Present while the original Look screenshot is available in this session. */
  imageId?: string;
};

export type ConsoleDiagnostic = {
  level: string;
  text: string;
  url: string;
  line: number;
  at: number;
};

export type AgentDiagnostics = {
  tabId: number;
  url: string;
  consoleErrors: ConsoleDiagnostic[];
  failedRequests: NetworkEntry[];
  endpoints: SniffedEndpoint[];
};

export type AgentStep = {
  kind: AgentStepKind;
  text: string;
  detail: string;
  /** Small JPEG data URL of the page after this step. */
  thumb: string | null;
  /** Milliseconds since 1970. */
  at: number;
  /** Pointer, as fractions of the viewport. Null when this step didn't point. */
  px: number | null;
  py: number | null;
  px2: number | null;
  py2: number | null;
  /** Model messages that existed before this user message. Omitted on older runs. */
  transcriptAt?: number | null;
  /** Page URL when the step ran. */
  url?: string;
  /** Tool name for deterministic diffing/filtering. */
  toolName?: string;
  /** Start index into recorded flow steps produced by this step. */
  flowStepStart?: number | null;
  /** End index (exclusive) into recorded flow steps produced by this step. */
  flowStepEnd?: number | null;
  turnId?: number | null;
  feedback?: StepFeedback | null;
  artifact?: AgentArtifact | null;
};

/** A dialog, download, or new tab the panel shows during a run. */
export type AgentNotice = {
  kind: string;
  text: string;
  detail: string;
  tabId: number;
};

export type AgentApproval = {
  id: number;
  /** `confirm` asks allow or deny. `question` asks for a typed answer. */
  kind: "confirm" | "question";
  prompt: string;
  /** What a `confirm` could do. Blank for questions. */
  risk: "" | "open" | "send" | "destructive" | "payment" | "upload" | "script" | "budget" | "desktop";
};

export type AgentRunStatus = "running" | "waiting" | "paused" | "done" | "failed" | "stopped";

export type AgentPlanItem = {
  text: string;
  status: "pending" | "active" | "done" | "skipped";
};

export type AgentRun = {
  id: number;
  /** `agent` for runs started from the panel, `mcp` for actions from an MCP client. */
  source: "agent" | "mcp";
  tabId: number;
  window: string;
  goal: string;
  status: AgentRunStatus;
  /** Empty for older finished runs in a list; `agentRun` loads them. */
  steps: AgentStep[];
  stepCount: number;
  approval: AgentApproval | null;
  result: string;
  started: number;
  /** Zero while the run is active. */
  finished: number;
  actions: number;
  maxSteps: number;
  autonomy: AgentAutonomy;
  /** Model override. Blank uses the agent model from Settings. */
  model: string;
  tokensIn: number;
  tokensOut: number;
  /** Tokens before the run asks to keep going. Zero has no limit. */
  budget: number;
  plan: AgentPlanItem[];
  /** The run that started this one as a helper. */
  parent: number | null;
  background: boolean;
  /** Page actions that can be saved as a flow. */
  flowSteps: number;
  startUrl: string;
  access: AgentAccess;
  /** A JavaScript dialog waiting on this run's tab. */
  dialog: AgentNotice | null;
  /** The download the last page action started. */
  download: AgentNotice | null;
  /** The tab or window the last page action opened. */
  openedTab: AgentNotice | null;
  /** Live tabs opened by this run or its page actions. */
  openedTabIds?: number[];
  /** Latest desktop screenshot, as a small JPEG data URL. */
  screen: string | null;
  /** Title of the window in `screen`, when the shot is one window. */
  screenLabel?: string;
  /** Risk kinds already allowed for the rest of this run. */
  allowedRisks: string[];
  /** Research source URLs collected during the run. */
  sources: string[];
  profileId?: string;
  gold?: boolean;
  rating?: number;
  tags?: string[];
  injectedMemoryIds?: string[];
  hardStop?: boolean;
  maxCostUsd?: number;
  assertions?: AssertionSpec[];
  verifications?: AssertionResult[];
  promotedFlowId?: string | null;
  forkedFrom?: ForkOrigin | null;
  provider?: string;
  arenaId?: string | null;
  arenaLabel?: string | null;
  messages?: HelperMessage[];
};

export type HelperMessage = {
  fromId: number;
  toId: number;
  kind: string;
  text: string;
  at: number;
};

export type ModelTarget = {
  provider: string;
  model: string;
  thinking?: string;
};

export type ArenaEntry = {
  label: string;
  provider?: string;
  model: string;
  thinking?: string;
  tabId?: number | null;
};

export type ArenaSession = {
  arenaId: string;
  mode: "models" | "tabs";
  runIds: number[];
};

export type EvalCase = {
  id: string;
  name: string;
  goal: string;
  startUrl: string;
  sourceRunId?: number | null;
  access?: AgentAccess | null;
  maxSteps: number;
  checks: AssertionSpec[];
  judgeRubric: string;
};

export type EvalSuite = {
  id: string;
  name: string;
  description: string;
  cases: EvalCase[];
  created: number;
  updated: number;
};

export type EvalCellResult = {
  caseId: string;
  target: ModelTarget;
  runId?: number | null;
  status: string;
  deterministicPass: boolean;
  judgeScore?: number | null;
  judgeRationale: string;
  actions: number;
  latencyMs: number;
  tokensIn: number;
  tokensOut: number;
  costUsd: number;
  error: string;
};

export type EvalRun = {
  id: string;
  suiteId: string;
  targets: ModelTarget[];
  status: "running" | "done" | "stopped" | "failed";
  started: number;
  finished: number;
  results: EvalCellResult[];
};

export type SchedulePromotionRequest = {
  name?: string;
  mode: "steps" | "ai";
  triggerKind: "interval" | "daily" | "weekly" | "cron" | "pageChange";
  minutes?: number;
  time?: string;
  days?: number[];
  cron?: string;
  notifyMode: "always" | "onChange" | "onFail";
  monitorPrompt?: string;
  background?: boolean;
};

export type SanitizeFinding = {
  category: string;
  location: string;
  detail: string;
};

export type PlaybookBundle = {
  cePlaybook: number;
  exportedAt: number;
  minAppVersion: string;
  kind: "flow" | "agent-recipe" | "hybrid";
  metadata: {
    name: string;
    description: string;
    sourceHost: string;
    tags: string[];
  };
  recipe: Record<string, unknown>;
  baseline?: {
    stepCount: number;
    assertionCount: number;
    expectedColumns: string[];
  } | null;
  integrity: {
    sha256: string;
  };
};

export type PlaybookExportPreview = {
  bundle: PlaybookBundle;
  findings: SanitizeFinding[];
  playwrightPreview: string;
};

export type PlaybookImportPreview = {
  bundle: PlaybookBundle;
  validIntegrity: boolean;
  missingSecrets: string[];
  capabilityWarnings: string[];
  variableSpecs: VariableSpec[];
};

export type ForkOrigin = {
  runId: number;
  stepIndex: number;
  atUrl: string;
  mode: "new_tab_at_url" | "replay_prefix" | "current_tab" | (string & {});
};

export type ForkOptions = {
  promptOverride?: string | null;
  model?: string | null;
  autonomy?: AgentAutonomy | null;
  access?: AgentAccess | null;
  tabMode?: "new_tab_at_url" | "replay_prefix" | "current_tab";
  assertions?: AssertionSpec[] | null;
};

export type AgentDemoState = {
  tabId: number;
  goal: string;
  site: string;
  steps: FlowStep[];
  started: number;
  /** `tab`, `tabs`, `browser`, or `desktop`. */
  scope?: "tab" | "tabs" | "browser" | "desktop" | string;
  /** Pages a tabs or browser demonstration is watching. */
  tabIds?: number[];
};

export type DemoDistillOptions = {
  saveSkill: boolean;
  saveGoldTrajectory: boolean;
  saveFlow: boolean;
};

export type DistilledDemo = {
  skill: AgentMemoryItem | null;
  trajectoryId: string | null;
  flow: Flow | null;
  summary: string;
  stepCount: number;
};

export type PreferencePair = {
  id: string;
  runId: number;
  turnId: number;
  reason: string;
  url: string;
  promptSummary: string;
  chosenText: string;
  rejectedText: string;
  note: string;
  created: number;
};

export type CuratedRunInfo = {
  runId: number;
  goal: string;
  url: string;
  turns: number;
  gold: boolean;
  created: number;
  source: string;
};

export type TrainingSummary = {
  curatedRuns: CuratedRunInfo[];
  totalTurns: number;
  preferenceCount: number;
};

export type ScrubPreviewSample = {
  runId: number;
  category: string;
  snippet: string;
};

export type ScrubPreview = {
  runCount: number;
  turnCount: number;
  redactions: number;
  categories: string[];
  samples: ScrubPreviewSample[];
};

export type DatasetExportResult = {
  path: string;
  records: number;
  redactions: number;
  format: string;
};

export type BundleExportResult = {
  dir: string;
  trainCount: number;
  valCount: number;
  dpoCount: number;
  redactions: number;
  files: string[];
};

/** A window the user picked for desktop control. `id` is the HWND as a decimal string. */
export type DesktopWindowRef = {
  id: string;
  title: string;
  exe: string;
};

/** A visible top-level window the desktop picker can offer. */
export type DesktopWindowInfo = DesktopWindowRef & {
  left: number;
  top: number;
  width: number;
  height: number;
  minimized: boolean;
};

/** A program the agent may start. `path` is the file Permissions saved, not a path the model chooses. */
export type DesktopProgramRef = {
  name: string;
  exe: string;
  path: string;
  /** Left out of the permissions list. An @ mention can still allow it for one task. */
  hidden?: boolean;
  /** This task's @ mention allows the program even when Permissions does not. */
  mentioned?: boolean;
};

/** What a run may reach. Tools outside it are not offered to the model. */
export type AgentAccess = {
  /** `site` keeps the run on one site. `browser` lets it go anywhere automation may. */
  sites: "site" | "browser";
  /** The site a `site` run is held to. Blank fills in from the first web page. */
  site: string;
  /** Allow reading and navigating without clicking, typing, scripts, or mutating pages. */
  readOnly: boolean;
  /** Ask mode: look at the current page only. No clicks, typing, navigation, or other tools. */
  viewOnly?: boolean;
  /**
   * Load another website or a search in this tab.
   * Off, the run stays on the current domain and can only change pages by clicking.
   */
  pageNavigation: boolean;
  /** Open, switch, read and close other tabs. */
  tabs: boolean;
  /** History, bookmarks, downloads and saved flows. */
  browserData: boolean;
  /** Save files to Downloads and upload local files to pages. */
  files: boolean;
  clipboard: boolean;
  memory: boolean;
  helpers: boolean;
  /** Run JavaScript in pages, when Settings also allows it. */
  scripts: boolean;
  notifications: boolean;
  /** Use the mouse and keyboard outside the browser, when Settings also allows it. */
  desktop: boolean;
  /** `desktop` is every monitor. `windows` is only `allowedWindows`. */
  desktopScope?: "desktop" | "windows";
  /** Windows a `windows` run may control. Empty with `desktop` means every monitor. */
  allowedWindows?: DesktopWindowRef[];
  /** Programs this run may start. Empty means it cannot open any program. */
  allowedPrograms?: DesktopProgramRef[];
  /** Trigger password manager autofill (such as Bitwarden) without reading passwords. */
  passwordAutofill: boolean;
  /**
   * When not empty, the only other tabs the run may switch to, read or list.
   * Its own tab and tabs it opens stay reachable. Empty allows every tab in the window.
   */
  allowedTabs?: number[];
};

/** US dollars per million tokens. */
export type GatewayModel = {
  id: string;
  name: string;
  provider: string;
  kind: string;
  supported: boolean;
  noTraining: string;
  zdr: string;
  regions: string[];
  tags: string[];
};

export type ModelPrice = {
  input: number;
  output: number;
  /** Runs on this computer, so it costs nothing per token. */
  local: boolean;
};

/** A file or image the user attaches to an agent message. */
export type AgentAttachment = {
  id: string;
  kind: "image" | "text";
  name: string;
  mediaType: string;
  /** Image: base64 without a `data:` prefix. Text: UTF-8 body. */
  data: string;
};

export type AgentStartOptions = {
  autonomy?: AgentAutonomy;
  model?: string;
  background?: boolean;
  /** Other tabs whose text the agent reads before it starts. */
  contextTabs?: number[];
  budget?: number;
  maxSteps?: number;
  maxCostUsd?: number;
  hardStop?: boolean;
  profileId?: string;
  pinnedTargets?: AgentPickedTarget[];
  assertions?: AssertionSpec[];
  maxVerifyRetries?: number;
  provider?: string;
  arenaId?: string | null;
  arenaLabel?: string | null;
  /** Guidance for the model, such as from a slash command. Not shown as part of the goal. */
  instructions?: string;
  access?: AgentAccess;
  /** Images and text files included with the opening message. */
  attachments?: AgentAttachment[];
};

/** The model's reply as it is written. Empty text clears it. */
export type AgentDelta = {
  runId: number;
  text: string;
  thinking: string;
};

/** How a memory note is classified. Blank is uncategorized. */
export type AgentMemoryCategory = "" | "preference" | "procedure" | "fact" | "correction" | "skill";

/** A user-configured agent tool. Saved flows are referenced by ID. */
export type AgentToolRecipe = {
  name: string;
  description: string;
  enabled: boolean;
  kind: "page" | "transform" | "flow";
  operation: "markdown" | "text" | "links" | "table" | "unique" | "sort" | "filter" | "pretty_json" | "compact_json" | "run";
  site: string;
  selector: string;
  exclude: string;
  includeLinks: boolean;
  includeImages: boolean;
  includeTables: boolean;
  flowId: string;
  filter: string;
};

export type AgentToolTest = {
  recipe: AgentToolRecipe;
  tabId: number | null;
  args: { input?: string; offset?: number; vars?: Record<string, string> };
  confirmFlow: boolean;
};

/** A note the agent keeps across runs. */
export type AgentMemoryItem = {
  id: string;
  text: string;
  /** Host the note is about. Blank applies everywhere. */
  site: string;
  /** Shown to the agent in every run. */
  pinned: boolean;
  created: number;
  used: number;
  /** Preference, site procedure, fact, correction, or skill. Blank for older notes. */
  category: AgentMemoryCategory;
  /** Page the note came from, when known. */
  sourceUrl: string;
  /** Run that created the note. Zero when the user added it. */
  sourceRun: number;
  /** When to review or drop the note. Zero never expires. */
  expires: number;
  trigger?: string;
  source?: string;
  rating?: number;
  successCount?: number;
  failCount?: number;
  disabled?: boolean;
};

export type McpStatus = {
  enabled: boolean;
  running: boolean;
  port: number;
  /** Address MCP clients connect to. */
  url: string;
  /** Bearer token clients send. Stored with DPAPI on this computer. */
  token: string;
  error: string | null;
  /** `mcp.json` entry for Cursor and other MCP clients. */
  config: string;
  /** Tool calls served since the browser started. */
  calls: number;
};

/** How a recorded step finds its element again. Each field is tried until one matches a single element. */
export type FlowTarget = {
  role: string;
  name: string;
  text: string;
  testId: string;
  css: string;
  xpath: string;
  tag: string;
  /** Plain description for AI healing, such as `the Add to cart button`. */
  description: string;
  /** Origin of the frame that holds the element. Empty is the top page. */
  frame: string;
};

export type FlowStepKind =
  | "navigate"
  | "click"
  | "type"
  | "press"
  | "select"
  | "scroll"
  | "hover"
  | "wait"
  | "waitFor"
  | "back"
  | "extract"
  | "ai"
  | "assert"
  | "notify"
  | "upload"
  | "drag"
  | "dialog"
  | "desktopClick"
  | "desktopDrag"
  | "desktopType";

export type FlowStep = {
  id: string;
  /** Unknown kinds from newer builds are kept and skipped. */
  kind: FlowStepKind | (string & {});
  target: FlowTarget | null;
  url: string;
  /** Text to type, text to wait for, or the notification body. `{{var}}` and `{{secret:name}}` are filled in. */
  text: string;
  keys: string;
  values: string[];
  seconds: number;
  /** Instruction for `ai` and `extract` steps. */
  prompt: string;
  /** Saved selector for `extract` steps. */
  spec: ExtractSpec | null;
  /** Pages an `extract` step follows through the list's Next link. */
  pages: number;
  /** Keep going when this step fails. */
  optional: boolean;
  /** Skipped by runs and left out of exports, without deleting the step. */
  disabled: boolean;
  note: string;
  /** How much an `ai` step's agent may do without asking. Blank uses the default from Settings. */
  autonomy?: AgentAutonomy | "";
  /** 2 is a double-click. 0 and 1 are one click. */
  clicks: number;
  /** CSS pixels for a click or drag that has no element. Screen pixels for a desktop step. */
  x: number | null;
  y: number | null;
  /** Where a drag ends, when it ends on an element. */
  to: FlowTarget | null;
  toX: number | null;
  toY: number | null;
  /** After this click, continue the flow in the tab it opened. */
  follow: boolean;
  healMode?: "" | "auto" | "strict" | "ask";
  assertion?: AssertionSpec | null;
  model?: string;
  budget?: number;
  access?: AgentAccess | null;
};

export type FlowTriggerKind = "interval" | "daily" | "weekly" | "cron" | "startup" | "visit" | "pageChange" | "download" | "hotkey";

export type FlowTrigger = {
  kind: FlowTriggerKind | (string & {});
  enabled: boolean;
  /** Minutes between runs for `interval` and `pageChange`. */
  minutes: number;
  /** Local time `HH:MM` for `daily` and `weekly`. */
  time: string;
  /** Days for `weekly`, 0 is Sunday. */
  days: number[];
  /** Address pattern for `visit` and file pattern for `download`. `*` matches anything. */
  pattern: string;
  /** Shortcut slot 1 to 9 for `hotkey`. */
  slot: number;
  cron?: string;
};

export type Flow = {
  id: string;
  name: string;
  description: string;
  startUrl: string;
  steps: FlowStep[];
  triggers: FlowTrigger[];
  /** Variables available as `{{name}}` in step text. */
  variables: Record<string, string>;
  /** Run in a hidden tab instead of the active tab. */
  background: boolean;
  /** Show a Windows notification with the result. */
  notify: boolean;
  /** For monitors: notify when the AI says this is true of the page. Blank notifies on any change. */
  monitorPrompt: string;
  /** Triggers don't fire while paused. Starting it by hand still works. */
  paused: boolean;
  allowPasswordAutofill?: boolean;
  variableSpecs?: VariableSpec[];
  assertions?: AssertionSpec[];
  notifyMode?: "" | "always" | "onChange" | "onFail";
  lastRun: number;
  lastStatus: string;
  created: number;
  updated: number;
};

export type FlowRunStepStatus = "ok" | "healed" | "failed" | "skipped";

export type FlowRunStep = {
  index: number;
  kind: string;
  label: string;
  status: FlowRunStepStatus;
  detail: string;
  /** A screenshot was saved when this step failed. Read it with `flowRunShot`. */
  shot: boolean;
};

export type FlowRunOptions = {
  /** First step to run. 0 runs the whole flow. */
  fromStep?: number;
  /** Last step to run. Leave out to run to the end. */
  toStep?: number | null;
  /** Stay on the page open in the chosen tab instead of loading the start address. */
  here?: boolean;
  vars?: Record<string, string>;
  mode?: "run" | "step" | "dryRun";
  breakpoints?: number[];
  breakOnRisk?: boolean;
};

export type FlowTargetTest = {
  found: boolean;
  /** The locator that matched: `testId`, `role`, `css`, `text` or `xpath`. */
  by: string;
};

export type FlowRun = {
  id: number;
  flowId: string;
  flowName: string;
  /** What started the run, such as `manual`, `daily` or `visit`. */
  trigger: string;
  status: "running" | "paused" | "done" | "failed" | "stopped";
  started: number;
  finished: number;
  steps: FlowRunStep[];
  output: string;
  /** Dataset written by the run's extract steps. */
  datasetId: string;
  /** Index of the step running now. */
  current: number | null;
  currentLabel: string;
  /** First step the run started at. 0 is the whole flow. */
  fromStep: number;
  /** Last step the run stops after. `null` runs to the end. */
  toStep: number | null;
  mode?: string;
  pendingBreakpoint?: FlowBreakpoint | null;
  verifications?: AssertionResult[];
  changed?: boolean;
  diffSummary?: string;
};

export type FlowRecording = {
  tabId: number;
  steps: FlowStep[];
  started: number;
  /** Flow the steps are added to when saved. Empty saves a new flow. */
  flowId: string;
};

export type DatasetInfo = {
  id: string;
  name: string;
  /** Page the rows came from. */
  source: string;
  columns: string[];
  rows: number;
  created: number;
  updated: number;
};

export type Dataset = DatasetInfo & {
  data: Record<string, string>[];
};

export type AutomationsSnapshot = {
  flows: Flow[];
  runs: FlowRun[];
  recording: FlowRecording | null;
  datasets: DatasetInfo[];
  /** When each flow's triggers next fire, by flow id. Missing for paused and unscheduled flows. */
  nextRuns: Record<string, number>;
  /** Why no trigger fires right now. Empty while the scheduler runs. */
  schedulerPaused: string;
};

export type ExtractField = {
  name: string;
  /** CSS selector inside each item. Empty uses the item itself. */
  selector: string;
  /** `text`, `href`, `src`, `value`, or an attribute name. */
  attr: string;
};

export type ExtractSpec = {
  /** CSS selector that matches every item in the list. */
  item: string;
  fields: ExtractField[];
};

export type ExtractPick = {
  spec: ExtractSpec;
  preview: Record<string, string>[];
};

export type ExtractOptions = {
  name: string;
  /** Pages to follow through the list's Next link. 1 reads only this page. */
  pages: number;
  /** Text of the Next link. Blank finds it automatically. */
  nextText: string;
};

export type SniffedEndpoint = {
  url: string;
  /** `fetch` or `xmlhttprequest`. */
  kind: string;
};

export type DatasetFormat = "csv" | "json" | "tsv";

// Debug HUD (dev builds only)

export type DebugIpcKind = "invoke" | "event";

export type DebugIpcRecord = {
  /** Given by the backend. 0 until it is recorded. */
  id: number;
  /** Label of the webview that made the call or received the event. */
  webview: string;
  kind: DebugIpcKind;
  /** Command or event name. */
  name: string;
  /** Unix ms. */
  startedAt: number;
  /** `null` for events. */
  durationMs: number | null;
  ok: boolean;
  argsPreview: string;
  resultPreview: string;
  error: string;
  /** Size of the result or event payload as JSON. */
  bytes: number;
};

/** `console` lines are console errors and warnings from frontend webviews. */
export type DebugLogStream = "stdout" | "stderr" | "console";

export type DebugConsoleLevel = "error" | "warn" | "uncaught" | "rejection";

/** A console message or uncaught error from a frontend webview, before the backend logs it. */
export type DebugConsoleEntry = {
  level: DebugConsoleLevel;
  text: string;
  /** Unix ms. */
  at: number;
  /** `file:line:column` when the browser gave one. Empty otherwise. */
  source: string;
};

export type DebugLogLine = {
  id: number;
  /** Unix ms. */
  at: number;
  stream: DebugLogStream;
  /** The `area` in `eprintln!("area: message")`. Empty when the line has none. */
  area: string;
  text: string;
};

export type DebugSnapshot = {
  ipc: DebugIpcRecord[];
  logs: DebugLogLine[];
};

export type DebugFeedTarget = "ipc" | "logs";

export type DebugFeed =
  | { kind: "ipc"; records: DebugIpcRecord[] }
  | { kind: "log"; lines: DebugLogLine[] }
  | { kind: "cleared"; target: DebugFeedTarget };

export type DebugWebviewKind = "ui" | "tab" | "popup" | "extpopup" | "devtools" | "agent" | "peek" | "script" | "debug" | "other";

export type DebugWebview = {
  label: string;
  /** Label of the native window that hosts it. */
  window: string;
  kind: DebugWebviewKind;
  tabId: number | null;
  url: string;
  /** Physical px inside the host window. */
  x: number;
  y: number;
  width: number;
  height: number;
  /** Physical px on the virtual screen. */
  screenX: number;
  screenY: number;
  /** Moved off screen or outside its window, such as a background tab or an idle popup. */
  parked: boolean;
  windowVisible: boolean;
  /** The debug outline is drawn around it now. */
  outlined: boolean;
};

export type DebugStoreFile = {
  name: string;
  path: string;
  bytes: number;
  /** Unix ms. 0 when the file system does not say. */
  modified: number;
};

export type DebugPaths = {
  profile: string;
  rootDataDir: string;
  dataRoot: string;
  dataDir: string;
  profileDir: string;
  /** Files directly inside `dataDir`, such as `settings.json` and `session.json`. */
  files: DebugStoreFile[];
};

export type StepsScope = "monitor" | "window";

export type StepsImageFormat = "png" | "jpeg";

export type StepsPhase = "idle" | "recording" | "paused" | "stopping";

export type StepsControlsMode = "pill" | "comment" | "hidden";

export type StepsSettings = {
  enabled: boolean;
  hotkey: string;
  /** Empty uses steps-recorder in Settings Sync, or the Documents default without sync. */
  folder: string;
  /** What each screenshot shows: the whole screen or only the window that was used. */
  scope: StepsScope;
  imageFormat: StepsImageFormat;
  /** 40 to 100. */
  jpegQuality: number;
  /** The recording stops on its own at this many steps. 10 to 2000. */
  maxSteps: number;
  highlightColor: string;
  captureKeyboard: boolean;
  /** Typed text is never stored, only that something was typed. Password fields are always masked. */
  maskAllText: boolean;
  /** Program file names whose windows are never recorded. */
  excludedApps: string[];
  minimizeOnStart: boolean;
  includeSystemInfo: boolean;
};

export type StepsState = {
  settings: StepsSettings;
  /** The folder sessions are saved to, with the default filled in. */
  folder: string;
};

export type StepsStartRequest = {
  /** Applied before capture starts. Omit to inherit the saved privacy setting. */
  masked?: boolean;
  /** Empty uses the saved setting. */
  scope?: StepsScope | "";
  title?: string;
  /** A screen or window id from the capture list. Empty follows the pointer. */
  target?: string;
};

export type StepsCaptureTarget = {
  id: string;
  kind: "display" | "window";
  label: string;
};

export type StepsStatus = {
  phase: StepsPhase;
  sessionId: string;
  steps: number;
  elapsedMs: number;
  masked: boolean;
  /** Description of the newest step. */
  last: string;
  maxSteps: number;
};

export type StepKind =
  | "click"
  | "doubleClick"
  | "rightClick"
  | "middleClick"
  | "drag"
  | "scroll"
  | "type"
  | "keys"
  | "focus"
  | "comment"
  | "screenshot";

export type StepElement = {
  name: string;
  controlType: string;
  automationId: string;
  parent: string;
  parentType: string;
  password: boolean;
};

/** A spot on a screenshot, as fractions of its width and height. */
export type StepPoint = {
  x: number;
  y: number;
};

/** A box on a screenshot, as fractions of its width and height. */
export type StepFrame = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type StepAnnotationKind = "arrow" | "box" | "text" | "blur";

/** Drawn on top of a screenshot. Corners are fractions of the image. */
export type StepAnnotation = {
  id: string;
  kind: StepAnnotationKind;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  color: string;
  text: string;
};

export type Step = {
  id: string;
  kind: StepKind;
  /** Milliseconds since the recording started, without pauses. */
  at: number;
  /** Unix milliseconds. */
  timestamp: number;
  description: string;
  /** The description was written by hand, so it is not rewritten. */
  edited: boolean;
  note: string;
  app: string;
  exe: string;
  window: string;
  element: StepElement | null;
  click: StepPoint | null;
  dragTo: StepPoint | null;
  target: StepFrame | null;
  text: string;
  masked: boolean;
  keys: string;
  /** How many times `keys` was pressed in a row. */
  count: number;
  /** Wheel notches. Positive is up or right. */
  scroll: number;
  horizontal: boolean;
  /** File name in the session folder. Empty for comments. */
  image: string;
  thumb: string;
  width: number;
  height: number;
  annotations: StepAnnotation[];
};

export type StepsMonitor = {
  width: number;
  height: number;
  /** Percent. */
  scale: number;
  primary: boolean;
};

export type StepsSystemInfo = {
  os: string;
  appVersion: string;
  monitors: StepsMonitor[];
};

export type StepsSession = {
  id: string;
  title: string;
  titleEdited: boolean;
  createdAt: number;
  endedAt: number;
  durationMs: number;
  scope: StepsScope;
  imageFormat: StepsImageFormat;
  highlightColor: string;
  system: StepsSystemInfo | null;
  steps: Step[];
};

export type StepsCounts = {
  clicks: number;
  typing: number;
  keys: number;
  scrolls: number;
  switches: number;
  comments: number;
  screenshots: number;
  /** Steps whose typed text was masked. */
  hidden: number;
};

export type StepsAppUse = {
  app: string;
  exe: string;
  steps: number;
  /** One-based step numbers. */
  first: number;
  last: number;
};

export type StepsSection = {
  app: string;
  window: string;
  /** One-based step numbers. */
  from: number;
  to: number;
};

export type StepsPause = {
  /** One-based step number the pause came after. */
  after: number;
  ms: number;
};

export type StepsSummary = {
  title: string;
  overview: string;
  durationMs: number;
  stepCount: number;
  counts: StepsCounts;
  apps: StepsAppUse[];
  sections: StepsSection[];
  pauses: StepsPause[];
};

export type StepsSessionView = {
  session: StepsSession;
  summary: StepsSummary;
  folder: string;
};

export type StepsSessionEntry = {
  id: string;
  title: string;
  createdAt: number;
  durationMs: number;
  stepCount: number;
  apps: string[];
  /** Thumbnail file name of the first step with a screenshot. */
  thumb: string;
  folder: string;
};

export type StepEdit = {
  id: string;
  description: string;
  edited: boolean;
  note: string;
  annotations: StepAnnotation[];
};

/** Steps that are left out are deleted. The order given is the new order. */
export type StepsSessionPatch = {
  id: string;
  title?: string;
  steps?: StepEdit[];
};

export type StepsExportFormat = "html" | "markdown" | "text" | "pdfView" | "pdfPrint" | "video" | "zip";

export type StepsExportRequest = {
  id: string;
  format: StepsExportFormat;
  path: string;
  highlight: boolean;
  notes: boolean;
  systemInfo: boolean;
};
