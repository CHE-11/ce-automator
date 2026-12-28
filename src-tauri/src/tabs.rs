use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::webview::{
    Color, NewWindowFeatures, NewWindowResponse, PageLoadEvent, WebviewWindowBuilder,
};
use tauri::window::WindowBuilder;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    Webview, WebviewBuilder, WebviewUrl, Wry,
};
use url::Url;

use crate::{devtools, history, paths, session, settings, webview2};

pub const WINDOW: &str = "main";
pub const UI: &str = "ui";
const MAX_CLOSED: usize = 25;
const DEFAULT_UI_HEIGHT: f64 = 84.0;
/// Keep in sync with the unnavigated-window check in `vendor/wry`. WebView2 rejects DevTools
/// on a document that was navigated before `SetNewWindow`.
const PENDING_NEW_WINDOW: &str = "about:blank#ce-new-window";
/// Restored pinned tabs wait this long, so the selected page loads first.
const PIN_LOAD_DELAY: Duration = Duration::from_millis(1500);
/// Building a page view blocks the main thread. A new tab's address bar gets the keyboard first.
const NEW_TAB_VIEW_DELAY: Duration = Duration::from_millis(50);
/// Gap between two restored pinned tabs starting to load.
const PIN_LOAD_GAP: Duration = Duration::from_millis(750);
/// Longest wait for a loading page before the next restored pinned tab starts anyway.
const PIN_LOAD_WAIT: Duration = Duration::from_secs(6);
const PIN_QUIET_POLL: Duration = Duration::from_millis(200);
const ZOOM_LEVELS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];
pub const GROUP_COLORS: &[&str] = &[
    "grey", "blue", "red", "yellow", "green", "pink", "purple", "cyan", "orange",
];
/// Chromium args for every WebView2 environment. Setting them replaces wry's defaults,
/// including `--autoplay-policy=no-user-gesture-required`, so that flag is repeated here.
/// `user-gesture-required` drops speaker audio that starts after the click returns, which
/// is how a call plays the other person. `AUTOPLAY_GUARD_SCRIPT` is what keeps a page quiet
/// until a click or key press inside it. Selecting the tab does not count.
///
/// `browser_args` adds the debugging port the docked inspector loads from.
/// Edge's PDF viewer (`msPdfOOUI`) stays enabled so a local PDF opens in that viewer.
///
/// `AcceptCHFrame` is the HTTP/2 client-hint notice Google sends before the first byte.
/// WebView2 aborts that navigation so it can send the hints, then the follow-up never
/// starts, and mail.google.com and cloud.google.com stay blank. With the frame ignored,
/// the first response is kept. Later requests still learn hints from `Accept-CH`.
const WEBVIEW_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msSmartScreenProtection,AcceptCHFrame --autoplay-policy=no-user-gesture-required";
/// Logical px between the two split panes. The browser UI shows through it as the divider.
const SPLIT_GAP: f64 = 6.0;
/// Share of the page area kept for pages when developer tools are docked. The tools take the rest.
const DEVTOOLS_RATIO: f64 = 0.62;
/// Either panel can shrink until it is this fraction of the window width.
const DEVTOOLS_PANEL_MIN: f64 = 0.1;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub pinned: bool,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    /// False for restored tabs whose page view has not been created yet.
    pub loaded: bool,
    /// Browser window that shows this tab. `main` is the first window.
    pub window: String,
    /// The page is playing sound.
    pub audible: bool,
    /// Muted by the user. Background muting from settings does not set this.
    pub muted: bool,
    /// The page view is suspended until the tab is shown again.
    pub sleeping: bool,
    pub group_id: Option<u32>,
    /// Seconds between automatic reloads. Zero is off.
    pub refresh_secs: u32,
    /// Compare the page text before each reload and mark the tab when it differs.
    pub watch_changes: bool,
    /// The watched page changed since this tab was last selected.
    pub changed: bool,
    /// An InPrivate tab. It is not saved and it is left out of history.
    pub ephemeral: bool,
    /// Page errors since the last navigation. Not written into the session.
    pub errors: u32,
    /// A site notification arrived since this tab was last selected. Not written into the session.
    pub notified: bool,
    /// The page stopped answering. Not written into the session.
    pub unresponsive: bool,
    /// `#rrggbb` from the site's theme color or favicon. Not written into the session.
    pub accent: Option<String>,
    /// Registrable domain of an http(s) page, such as `example.co.uk`. Empty for other pages.
    pub site: String,
    /// When the tab was last selected, in milliseconds since 1970. Zero until it is shown.
    pub last_active: u64,
    /// Load progress from 0 to 100. 100 once the page has finished.
    pub progress: u8,
    /// Why the page can't be shown. The browser UI draws this in place of the page.
    pub failure: Option<TabFailure>,
    /// Bytes the page used just before it went to sleep. Zero while awake or when unknown.
    pub sleep_saved: u64,
    /// An automation run is driving this page. Not written into the session.
    pub automated: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TabFailure {
    /// `crashed`, `offline`, `dns`, `certificate`, `timeout`, `refused` or `other`.
    pub kind: String,
    /// Address that failed, so Retry can load it again.
    pub url: String,
    /// WebView2 error name, for example `HOST_NAME_NOT_RESOLVED`.
    pub code: String,
    /// Extra text, such as the certificate issuer and expiry.
    pub detail: String,
}

/// One tab as it was when it closed.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub pinned: bool,
    /// Position in its strip when it closed.
    pub index: usize,
    pub window: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ClosedGroup {
    pub name: String,
    pub color: String,
    pub container: String,
}

/// A closed tab, a closed group, or tabs closed together, restored as one.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ClosedEntry {
    pub id: u32,
    /// Milliseconds since 1970.
    pub closed_at: u64,
    /// `tab`, `group` or `batch`.
    pub kind: String,
    pub group: Option<ClosedGroup>,
    pub tabs: Vec<ClosedTab>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitInfo {
    pub left: u32,
    pub right: u32,
    pub ratio: f64,
}

/// Docked inspector for one window. Absent until the user opens it.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevtoolsDock {
    /// Share of the page area the pages keep. Tools take the rest.
    pub ratio: f64,
    /// The column is on screen. Fullscreen keeps the dock open with this false.
    pub visible: bool,
}

/// CSS pixel size of the page view. The webview itself is this size, centered under the device bar.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageViewport {
    pub width: u32,
    pub height: u32,
    /// Black cutout over the top of the page, like an iPhone island.
    pub cutout: bool,
    /// Home indicator along the bottom of the page.
    pub home_bar: bool,
    /// Installed standalone web app. The page extends under the status bar and home indicator.
    pub installed: bool,
    /// iOS keyboard over the page while a text field is focused.
    pub keyboard: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowTabs {
    pub label: String,
    pub active_id: Option<u32>,
    pub fullscreen: bool,
    pub split: Option<SplitInfo>,
    /// Docked page inspector. Empty until the user opens it.
    pub devtools: Option<DevtoolsDock>,
    /// Address of the open peek, if any.
    pub peek_url: Option<String>,
    /// Set while the page view is a fixed CSS size. Empty uses the whole page area.
    pub viewport: Option<PageViewport>,
    /// The agent panel is in the dock, including while its rail is collapsed.
    pub agent_panel: bool,
    /// The automations panel is in the dock, including while its rail is collapsed.
    pub automation_panel: bool,
    /// The scripting panel is in the dock, including while its rail is collapsed.
    pub scripting_panel: bool,
    /// The console panel is in the dock, including while its rail is collapsed.
    pub console_panel: bool,
    /// Sum of the docked columns, in CSS pixels. Zero when the dock is closed.
    pub side_panel_width: f64,
    /// `left` or `right` when every open column shares that side. Empty when the dock is closed or split across both sides.
    pub side_panel_edge: String,
    /// Open panels, nearest to the page first within each edge.
    pub side_panels: Vec<SidePanelInfo>,
}

/// One docked panel beside the pages. `width` is the expanded column; a collapsed panel draws a rail instead.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidePanelInfo {
    pub id: String,
    pub title: String,
    pub edge: String,
    pub width: f64,
    pub collapsed: bool,
    pub resizable: bool,
    /// Open on every tab in the window, including tabs opened later.
    pub pinned: bool,
    /// The panel's document has finished its initial load and is ready on screen.
    pub loaded: bool,
}

/// Panel list written to `session.json`. Older files omit it and start with an empty dock.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DockRecord {
    pub id: String,
    pub title: String,
    pub edge: String,
    pub width: f64,
    pub collapsed: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabGroup {
    pub id: u32,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    pub window: String,
    /// Empty uses the default profile. Otherwise a container id.
    pub container: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabsSnapshot {
    pub tabs: Vec<TabInfo>,
    pub active_id: Option<u32>,
    /// Selected tabs in strip order. Includes the active tab whenever one is open.
    pub selected_ids: Vec<u32>,
    pub can_reopen: bool,
    pub fullscreen: bool,
    pub windows: Vec<WindowTabs>,
    pub groups: Vec<TabGroup>,
}

fn group_color(raw: &str) -> String {
    if GROUP_COLORS.contains(&raw) {
        raw.to_string()
    } else {
        "grey".to_string()
    }
}

pub fn group_color_owned(raw: &str) -> String {
    group_color(raw)
}

struct Tab {
    info: TabInfo,
    /// Loaded when the page view is created. A restored tab holds this until its view is built.
    pending_url: Option<Url>,
    webview: Option<String>,
    /// The first navigation finished, so the webview can cover the page without a white frame.
    painted: bool,
    /// The next main-frame navigation should park this page. Set before `info.url` changes,
    /// because the navigation event then sees the address it is already going to.
    /// A page that has already painted is not parked; it stays up while the next one loads.
    blank_next: bool,
    /// Parked while a new document replaces a failure, so the error stays up until that document paints.
    blank: bool,
    /// The current title belongs to `info.url`, not the page this tab showed before.
    title_ready: bool,
    /// A restored, refreshed, or auto-reloaded pinned tab. That load is not a history visit.
    /// A click or an address the user typed clears it.
    history_quiet: bool,
    /// Address this tab was restored with. A download of that file is cancelled until the user
    /// opens the tab, reloads, or navigates.
    restore_address: Option<String>,
    /// The restored address is already in the download list. No page view until the user opens it.
    hold_download: bool,
    /// Last time the page was on screen. The sleep timer counts from here.
    last_shown: Instant,
    applied_bounds: Option<crate::engine::PageBounds>,
    device_chrome_applied: bool,
    /// Last time the page started or stopped playing sound. The sleep timer also counts from
    /// here: a player is silent between tracks, during ads and while it buffers, and suspending
    /// it then leaves audio running with a frozen picture when the tab is shown again.
    last_heard: Instant,
    meeting_live: bool,
    /// The controller was made invisible to suspend the page. It must be made visible before it is shown.
    hidden: bool,
    /// Mute state last sent to the page view, so unchanged tabs skip the COM call.
    applied_mute: Option<bool>,
    /// When the auto-refresh interval last fired.
    last_refresh: Instant,
    /// Text fingerprint from the previous watched reload.
    content_mark: Option<String>,
    /// The accent came from theme-color, so a later favicon does not replace it.
    accent_locked: bool,
    /// Resident bookmarks page parked off the strip. The webview stays loaded.
    shelf: bool,
    preloaded_new_tab: bool,
    /// Side panels open on this tab. Switching tabs shows that tab's dock and leaves this one in place.
    panels: Vec<DockEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    Full,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy)]
struct Split {
    left: u32,
    right: u32,
    ratio: f64,
}

struct DevtoolsState {
    /// Tabs that have their own dock. Switching tabs does not add one.
    tabs: HashSet<u32>,
    /// Tab whose dock is still attaching.
    pending: Option<u32>,
    ready: bool,
    ratio: f64,
    /// Tab the inspector webview is aimed at.
    tab: Option<u32>,
    page: Option<String>,
    epoch: u64,
    job: u64,
    inflight: bool,
}

impl DevtoolsState {
    fn new() -> Self {
        Self {
            tabs: HashSet::new(),
            pending: None,
            ready: false,
            ratio: DEVTOOLS_RATIO,
            tab: None,
            page: None,
            epoch: 0,
            job: 0,
            inflight: false,
        }
    }

    fn wants(&self, id: u32) -> bool {
        self.tabs.contains(&id) || self.pending == Some(id)
    }

    /// The dock is on screen for `active`. Another tab's dock stays closed.
    fn visible_for(&self, active: Option<u32>) -> bool {
        active.is_some_and(|id| self.tabs.contains(&id) && self.ready && self.tab == Some(id))
    }

    /// Drops `id`. `true` when this window has no dock left.
    fn release(&mut self, id: u32) -> bool {
        self.tabs.remove(&id);
        if self.pending == Some(id) {
            self.cancel_work();
            self.pending = None;
        }
        if self.tab == Some(id) {
            self.ready = false;
        }
        self.tabs.is_empty() && self.pending.is_none()
    }

    /// Drops in-flight inspector work. The returned epoch is the only one allowed to finish.
    fn cancel_work(&mut self) -> u64 {
        self.job = self.job.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
        self.inflight = false;
        self.epoch
    }
}

/// Built-in panels that can share the dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidePanel {
    #[allow(dead_code)]
    None,
    Automations,
    Scripting,
    Console,
}

pub const AGENT_PANEL_ID: &str = "agent";
pub const AUTOMATIONS_PANEL_ID: &str = "automations";
pub const SCRIPTING_PANEL_ID: &str = "scripting";
pub const CONSOLE_PANEL_ID: &str = "console";
/// Collapsed rail, in CSS pixels. The panel chrome uses this same width.
pub const PANEL_RAIL: f64 = 36.0;
/// Header above an expanded panel webview, in CSS pixels.
pub const PANEL_HEADER: f64 = 32.0;
/// Page-facing strip left free of the content webview so the UI can drag it.
pub const PANEL_SEAM: f64 = 6.0;
/// Pages keep at least this much width before a new panel collapses.
pub const PANEL_PAGE_MIN: f64 = 320.0;

impl SidePanel {
    pub fn dock_id(self) -> &'static str {
        match self {
            Self::Automations => AUTOMATIONS_PANEL_ID,
            Self::Scripting => SCRIPTING_PANEL_ID,
            Self::Console => CONSOLE_PANEL_ID,
            Self::None => "",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Automations => "Automations",
            Self::Scripting => "Scripting",
            Self::Console => "Console",
            Self::None => "",
        }
    }
}

/// One panel in a window's dock. `width` is the expanded size. `min` and `resizable` are not saved.
#[derive(Debug, Clone)]
pub struct DockEntry {
    pub id: String,
    pub title: String,
    pub edge: PanelEdge,
    pub width: f64,
    pub collapsed: bool,
    pub min: f64,
    pub resizable: bool,
    /// Every tab in the window holds a copy of this entry. Changes apply to all copies.
    pub pinned: bool,
}

/// Which side of the page area a host panel occupies. Built-in panels stay on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelEdge {
    Right,
    Left,
}

/// Device preview for one tab. It is shown only while that tab has DevTools open.
#[derive(Clone, PartialEq, Eq)]
struct TabViewport {
    size: (u32, u32),
    cutout: bool,
    home: bool,
    installed: bool,
    keyboard: bool,
    insets: [u32; 4],
    max_insets: [u32; 4],
    style: String,
    platform: String,
    browser: crate::webview2::PageBrowser,
}

impl TabViewport {
    /// A screencast size, before the device bar has chosen a phone or tablet.
    fn sized(size: (u32, u32)) -> Self {
        Self {
            size,
            cutout: true,
            home: true,
            installed: false,
            keyboard: false,
            insets: [0; 4],
            max_insets: [0; 4],
            style: "none".to_string(),
            platform: "desktop".to_string(),
            browser: crate::webview2::PageBrowser::none(),
        }
    }
}

struct WindowChrome {
    label: String,
    ui: String,
    active: Option<u32>,
    ui_height: f64,
    /// Width of the vertical tab sidebar. Zero with horizontal tabs.
    ui_left: f64,
    /// Width of the vertical tool strip. Zero when that strip is hidden.
    ui_right: f64,
    /// Height of the status bar. Zero when it is hidden.
    ui_bottom: f64,
    fullscreen: bool,
    /// Toast view drawn over the bottom of the pages. Menus open and close without touching it.
    toast: Option<String>,
    /// Page views on screen and where each one sits.
    shown: Vec<(String, Slot)>,
    resize_pending: bool,
    resize_running: bool,
    split: Option<Split>,
    devtools: DevtoolsState,
    /// Device preview for each tab that has turned it on. Another tab stays full size until
    /// its own DevTools opens a preview.
    viewports: HashMap<u32, TabViewport>,
    /// Tabs whose preview was just closed. A late screencast frame must not open it again.
    viewport_quiet: HashMap<u32, Instant>,
    /// Height of the device bar in CSS pixels. It grows when the controls wrap.
    viewport_bar: f64,
    /// Resident bookmarks tab for this window. Its page stays loaded while shelved.
    bookmarks: Option<u32>,
    /// The window is closing, so the resident bookmarks tab is destroyed with the rest.
    discarding: bool,
}

impl WindowChrome {
    fn queue_resize(&mut self) -> bool {
        self.resize_pending = true;
        !std::mem::replace(&mut self.resize_running, true)
    }

    fn take_resize(&mut self) -> bool {
        self.resize_running = std::mem::take(&mut self.resize_pending);
        self.resize_running
    }

    fn new(label: &str, ui: &str) -> Self {
        Self {
            label: label.to_string(),
            ui: ui.to_string(),
            active: None,
            ui_height: DEFAULT_UI_HEIGHT,
            ui_left: 0.0,
            ui_right: 0.0,
            ui_bottom: 0.0,
            fullscreen: false,
            toast: None,
            shown: Vec::new(),
            resize_pending: false,
            resize_running: false,
            split: None,
            devtools: DevtoolsState::new(),
            viewports: HashMap::new(),
            viewport_quiet: HashMap::new(),
            viewport_bar: VIEWPORT_BAR,
            bookmarks: None,
            discarding: false,
        }
    }
}

pub struct TabsState {
    tabs: Vec<Tab>,
    windows: Vec<WindowChrome>,
    /// Tabs in the multi-selection. The active tab is added when the selection is read.
    selected: Vec<u32>,
    /// Tab that a shift-click range starts from.
    anchor: Option<u32>,
    next_id: u32,
    next_window: u32,
    next_popup: u32,
    /// Oldest first. Capped at `MAX_CLOSED` entries.
    closed: Vec<ClosedEntry>,
    next_closed: u32,
    groups: Vec<TabGroup>,
    next_group: u32,
}

impl TabsState {
    fn push_closed(
        &mut self,
        kind: &str,
        group: Option<ClosedGroup>,
        tabs: Vec<ClosedTab>,
    ) -> Option<u32> {
        if tabs.is_empty() {
            return None;
        }
        self.next_closed += 1;
        let id = self.next_closed;
        self.closed.push(ClosedEntry {
            id,
            closed_at: now_ms(),
            kind: kind.to_string(),
            group,
            tabs,
        });
        if self.closed.len() > MAX_CLOSED {
            let extra = self.closed.len() - MAX_CLOSED;
            self.closed.drain(..extra);
        }
        Some(id)
    }

    fn take_closed(&mut self, id: Option<u32>) -> Option<ClosedEntry> {
        let index = match id {
            Some(id) => self.closed.iter().position(|entry| entry.id == id)?,
            None => self.closed.len().checked_sub(1)?,
        };
        Some(self.closed.remove(index))
    }

    fn strip_indexes(&self, window: &str) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                tab.info.window == window && !tab.shelf
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn pinned_count_of(&self, window: &str) -> usize {
        self.strip_indexes(window)
            .into_iter()
            .take_while(|index| self.tabs[*index].info.pinned)
            .count()
    }

    /// `local` is an index in one window's strip. Returns where that sits in `self.tabs`.
    fn global_index_of(&self, window: &str, local: usize) -> usize {
        let indexes = self.strip_indexes(window);
        indexes
            .get(local)
            .copied()
            .or_else(|| indexes.last().map(|index| index + 1))
            .or_else(|| {
                self.tabs
                    .iter()
                    .rposition(|tab| tab.info.window == window)
                    .map(|index| index + 1)
            })
            .unwrap_or(self.tabs.len())
    }

    fn local_index(&self, id: u32) -> Option<(String, usize)> {
        let index = self.index_of(id)?;
        let tab = &self.tabs[index];
        let window = tab.info.window.clone();
        let local = self
            .strip_indexes(&window)
            .iter()
            .position(|item| *item == index)?;
        Some((window, local))
    }

    fn shown_labels(&self) -> HashSet<String> {
        self.windows
            .iter()
            .flat_map(|window| window.shown.iter().map(|(label, _)| label.clone()))
            .collect()
    }

    /// Active tab, or the other half of its split. Background muting and sleep leave these alone.
    fn is_foreground(&self, id: u32) -> bool {
        let Some(window) = self.tab_window(id) else {
            return false;
        };
        let Some(chrome) = self.chrome(&window) else {
            return false;
        };
        if chrome.active == Some(id) {
            return true;
        }
        chrome.split.is_some_and(|split| {
            (split.left == id || split.right == id)
                && chrome
                    .active
                    .is_some_and(|active| active == split.left || active == split.right)
        })
    }

    fn end_split_with(&mut self, id: u32) -> Option<String> {
        for chrome in &mut self.windows {
            if chrome
                .split
                .is_some_and(|split| split.left == id || split.right == id)
            {
                chrome.split = None;
                return Some(chrome.label.clone());
            }
        }
        None
    }

    /// Pinned tabs leave their group, every group's tabs sit together, and empty groups go.
    fn normalize_groups(&mut self) {
        let groups: Vec<(u32, String)> = self
            .groups
            .iter()
            .map(|group| (group.id, group.window.clone()))
            .collect();
        for tab in &mut self.tabs {
            if tab.info.pinned {
                tab.info.group_id = None;
            }
            if let Some(id) = tab.info.group_id {
                if !groups
                    .iter()
                    .any(|(group, window)| *group == id && *window == tab.info.window)
                {
                    tab.info.group_id = None;
                }
            }
        }
        let mut order = Vec::with_capacity(self.tabs.len());
        let mut placed = HashSet::new();
        for index in 0..self.tabs.len() {
            match self.tabs[index].info.group_id {
                None => order.push(index),
                Some(group) => {
                    if placed.insert(group) {
                        let key = self.tabs[index].info.window.clone();
                        for other in index..self.tabs.len() {
                            let tab = &self.tabs[other];
                            if tab.info.group_id == Some(group)
                                && tab.info.window == key
                            {
                                order.push(other);
                            }
                        }
                        for other in index..self.tabs.len() {
                            let tab = &self.tabs[other];
                            if tab.info.group_id == Some(group)
                                && tab.info.window != key
                                && !order.contains(&other)
                            {
                                order.push(other);
                            }
                        }
                    }
                }
            }
        }
        if order.len() == self.tabs.len()
            && order.iter().enumerate().any(|(at, index)| at != *index)
        {
            let mut slots: Vec<Option<Tab>> = self.tabs.drain(..).map(Some).collect();
            self.tabs = order
                .into_iter()
                .filter_map(|index| slots[index].take())
                .collect();
        }
        let tabs = &self.tabs;
        self.groups
            .retain(|group| tabs.iter().any(|tab| tab.info.group_id == Some(group.id)));
    }

    fn index_of(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.info.id == id)
    }

    fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.info.id == id)
    }

    fn chrome(&self, label: &str) -> Option<&WindowChrome> {
        self.windows.iter().find(|window| window.label == label)
    }

    fn chrome_mut(&mut self, label: &str) -> Option<&mut WindowChrome> {
        self.windows.iter_mut().find(|window| window.label == label)
    }

    fn page_loading(&self) -> bool {
        self.tabs
            .iter()
            .any(|tab| !tab.shelf && tab.webview.is_some() && tab.info.loading)
    }

    /// First pinned tab, in strip order, that has no page view and is not in `skip`.
    fn unloaded_pin(&self, skip: &[u32]) -> Option<u32> {
        self.tabs
            .iter()
            .find(|tab| tab.info.pinned && tab.webview.is_none() && !skip.contains(&tab.info.id))
            .map(|tab| tab.info.id)
    }

    fn take_new_tab(&mut self, window: &str, group: Option<u32>) -> Option<Tab> {
        // Container groups need a controller built with their own profile.
        if self.groups.iter().any(|item| Some(item.id) == group && !item.container.is_empty()) {
            return None;
        }
        let index = self.tabs.iter().position(|tab| {
            tab.preloaded_new_tab && tab.info.window == window && tab.shelf
                && tab.info.url == paths::NEW_TAB && tab.painted && !tab.info.loading
                && tab.webview.is_some()
        })?;
        let mut tab = self.tabs.remove(index);
        tab.preloaded_new_tab = false;
        tab.shelf = false;
        Some(tab)
    }

    /// The window's resident bookmarks tab, when that tab is still open.
    fn resident_bookmarks(&self, window: &str) -> Option<u32> {
        let id = self.chrome(window)?.bookmarks?;
        self.index_of(id)?;
        Some(id)
    }

    fn is_resident_bookmarks(&self, id: u32) -> bool {
        self.tab_window(id)
            .is_some_and(|window| self.resident_bookmarks(&window) == Some(id))
    }

    fn tab_window(&self, id: u32) -> Option<String> {
        self.tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .map(|tab| tab.info.window.clone())
    }

    /// Global indexes of one window's tabs, in strip order.
    fn indexes_in(&self, window: &str) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.info.window == window)
            .map(|(index, _)| index)
            .collect()
    }

    fn active_of(&self, window: &str) -> Option<u32> {
        self.chrome(window).and_then(|chrome| chrome.active)
    }

    fn set_window_active(&mut self, window: &str, id: Option<u32>) {
        if let Some(chrome) = self.chrome_mut(window) {
            chrome.active = id;
        }
    }

    /// Dock shown beside the pages: the active tab's panels. Another tab keeps its own list.
    fn active_panels(&self, window: &str) -> &[DockEntry] {
        let Some(id) = self.active_of(window) else {
            return &[];
        };
        self.tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .map(|tab| tab.panels.as_slice())
            .unwrap_or(&[])
    }

    fn active_panels_mut(&mut self, window: &str) -> Option<&mut Vec<DockEntry>> {
        let id = self.active_of(window)?;
        let index = self.index_of(id)?;
        Some(&mut self.tabs[index].panels)
    }

    /// Copies the active tab's pinned panels onto every other tab in `window`. A tab that
    /// already has one keeps its place in that tab's dock.
    fn spread_pinned(&mut self, window: &str) {
        let Some(active) = self.active_of(window) else {
            return;
        };
        let pinned: Vec<DockEntry> = self
            .active_panels(window)
            .iter()
            .filter(|entry| entry.pinned)
            .cloned()
            .collect();
        if pinned.is_empty() {
            return;
        }
        for tab in self
            .tabs
            .iter_mut()
            .filter(|tab| tab.info.window == window && tab.info.id != active)
        {
            for entry in &pinned {
                match tab.panels.iter_mut().find(|panel| panel.id == entry.id) {
                    Some(panel) => *panel = entry.clone(),
                    None => tab.panels.push(entry.clone()),
                }
            }
        }
    }

    /// Pinned panels a new tab in `window` opens with.
    fn pinned_panels(&self, window: &str) -> Vec<DockEntry> {
        let mut pinned: Vec<DockEntry> = self.active_panels(window).to_vec();
        if !pinned.iter().any(|entry| entry.pinned) {
            pinned = self
                .tabs
                .iter()
                .find(|tab| {
                    tab.info.window == window && tab.panels.iter().any(|entry| entry.pinned)
                })
                .map(|tab| tab.panels.clone())
                .unwrap_or_default();
        }
        pinned.retain(|entry| entry.pinned);
        pinned
    }

    fn set_pinned(&mut self, window: &str, id: &str, pinned: bool) -> bool {
        let Some(panels) = self.active_panels_mut(window) else {
            return false;
        };
        let Some(entry) = panels.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if entry.pinned == pinned {
            return false;
        }
        entry.pinned = pinned;
        if pinned {
            self.spread_pinned(window);
        } else {
            self.remove_from_other_tabs(window, id);
        }
        true
    }

    /// Drops `id` from every tab in `window` except the active one.
    fn remove_from_other_tabs(&mut self, window: &str, id: &str) {
        let active = self.active_of(window);
        for tab in self
            .tabs
            .iter_mut()
            .filter(|tab| tab.info.window == window && Some(tab.info.id) != active)
        {
            tab.panels.retain(|entry| entry.id != id);
        }
    }

    fn snapshot(&self) -> TabsSnapshot {
        let main = self.chrome(WINDOW);
        TabsSnapshot {
            tabs: self
                .tabs
                .iter()
                .filter(|tab| !tab.shelf)
                .map(|tab| {
                    let mut info = tab.info.clone();
                    info.site = paths::site_of(&info.url);
                    info
                })
                .collect(),
            active_id: main.and_then(|chrome| chrome.active),
            selected_ids: self.selection_in_order(None),
            can_reopen: !self.closed.is_empty(),
            fullscreen: main.is_some_and(|chrome| chrome.fullscreen),
            windows: {
                let mut listed = Vec::with_capacity(self.windows.len());
                for index in 0..self.windows.len() {
                    let active = self.windows[index].active;
                    let panels = self
                        .tabs
                        .iter()
                        .find(|tab| Some(tab.info.id) == active)
                        .map(|tab| tab.panels.clone())
                        .unwrap_or_default();
                    let chrome = &self.windows[index];
                    listed.push(WindowTabs {
                        label: chrome.label.clone(),
                        active_id: chrome.active,
                        fullscreen: chrome.fullscreen,
                        split: chrome.split.map(|split| SplitInfo {
                            left: split.left,
                            right: split.right,
                            ratio: split.ratio,
                        }),
                        devtools: published_devtools(chrome),
                        peek_url: None,
                        viewport: published_viewport(chrome),
                        agent_panel: dock_contains_id(&panels, AGENT_PANEL_ID),
                        automation_panel: dock_contains_id(&panels, AUTOMATIONS_PANEL_ID),
                        scripting_panel: dock_contains_id(&panels, SCRIPTING_PANEL_ID),
                        console_panel: dock_contains_id(&panels, CONSOLE_PANEL_ID),
                        side_panel_width: side_panel_width(chrome.fullscreen, &panels),
                        side_panel_edge: side_panel_edge(chrome.fullscreen, &panels),
                        side_panels: published_panels(&chrome.label, chrome.fullscreen, &panels),
                    });
                }
                listed
            },
            groups: self.groups.clone(),
        }
    }

    /// Selected tabs in strip order. `window` limits the list to one window's strip and includes its active tab.
    fn selection_in_order(&self, window: Option<&str>) -> Vec<u32> {
        let selected = &self.selected;
        self.tabs
            .iter()
            .filter(|tab| !tab.shelf)
            .filter(|tab| window.is_none_or(|label| tab.info.window == label))
            .map(|tab| tab.info.id)
            .filter(|id| {
                let active = self
                    .tab_window(*id)
                    .and_then(|label| self.active_of(&label));
                selected.contains(id) || active == Some(*id)
            })
            .collect()
    }

    fn select_only(&mut self, id: u32) {
        self.selected.clear();
        self.selected.push(id);
        self.anchor = Some(id);
    }

    fn forget_tab(&mut self, id: u32, window: &str) {
        self.selected.retain(|selected| *selected != id);
        let active = self.active_of(window);
        if self.anchor == Some(id) {
            self.anchor = active.filter(|active| *active != id);
        }
        if let Some(active) = active.filter(|active| *active != id) {
            if !self.selected.contains(&active) {
                self.selected.push(active);
            }
        }
    }

    fn page_labels(&self) -> Vec<String> {
        self.tabs
            .iter()
            .filter_map(|tab| tab.webview.clone())
            .collect()
    }
}

pub struct Tabs(Mutex<TabsState>);

pub fn init(app: &AppHandle) {
    crate::engine::attach(app);
    app.manage(Tabs(Mutex::new(TabsState {
        tabs: Vec::new(),
        windows: vec![WindowChrome::new(WINDOW, UI)],
        selected: Vec::new(),
        anchor: None,
        next_id: 1,
        next_window: 1,
        next_popup: 0,
        closed: Vec::new(),
        next_closed: 0,
        groups: Vec::new(),
        next_group: 1,
    })));
}

/// Never hold this lock while calling into a webview or window getter: those wait on the
/// main thread, and WebView2 event handlers on the main thread take this lock too.
fn lock(app: &AppHandle) -> MutexGuard<'_, TabsState> {
    app.state::<Tabs>().inner().0.lock().expect("tabs lock")
}

fn with_state<T>(app: &AppHandle, change: impl FnOnce(&mut TabsState) -> T) -> T {
    let state = app.state::<Tabs>();
    let mut guard = state.inner().0.lock().expect("tabs lock");
    change(&mut guard)
}

fn published_devtools(chrome: &WindowChrome) -> Option<DevtoolsDock> {
    let active = chrome.active?;
    if !chrome.devtools.wants(active) {
        return None;
    }
    Some(DevtoolsDock {
        ratio: chrome.devtools.ratio,
        visible: chrome.devtools.visible_for(Some(active)) && !chrome.fullscreen,
    })
}

/// Device size stored for `id`, and only while that tab has DevTools open.
fn tab_viewport(chrome: &WindowChrome, id: u32) -> Option<&TabViewport> {
    if !chrome.devtools.wants(id) {
        return None;
    }
    chrome.viewports.get(&id)
}

/// Preview drawn for the active tab. Fullscreen uses the whole page.
fn shown_viewport(chrome: &WindowChrome) -> Option<&TabViewport> {
    if chrome.fullscreen {
        return None;
    }
    chrome.active.and_then(|id| tab_viewport(chrome, id))
}

fn published_viewport(chrome: &WindowChrome) -> Option<PageViewport> {
    let viewport = chrome.active.and_then(|id| tab_viewport(chrome, id))?;
    let (width, height) = viewport.size;
    Some(PageViewport {
        width,
        height,
        cutout: viewport.cutout,
        home_bar: viewport.home,
        installed: viewport.installed,
        keyboard: viewport.keyboard,
    })
}

/// Drops one tab's preview and ignores the screencast frames that follow the close.
fn quiet_viewport(chrome: &mut WindowChrome, id: u32) {
    chrome.viewports.remove(&id);
    chrome.viewport_quiet.insert(id, Instant::now());
}

pub fn snapshot(app: &AppHandle) -> TabsSnapshot {
    let mut snapshot = lock(app).snapshot();
    for window in &mut snapshot.windows {
        window.peek_url = crate::peek::url_of(app, &window.label);
    }
    snapshot
}

pub fn is_browser_label(label: &str) -> bool {
    label == WINDOW || label.starts_with("main-")
}

/// The browser window the user is typing in, or the first window. A focused popup counts as
/// the window it belongs to.
///
/// `AppHandle::get_focused_window` holds Tauri's window lock while it asks the main thread
/// about each window, which deadlocks against a main thread looking up a window.
pub fn focused_window(app: &AppHandle) -> String {
    let foreground = webview2::foreground_root_owner();
    if foreground != 0 {
        for label in browser_labels(app) {
            let hwnd = app
                .get_window(&label)
                .and_then(|window| window.hwnd().ok())
                .map_or(0, |hwnd| hwnd.0 as isize);
            if hwnd == foreground {
                return label;
            }
        }
    }
    WINDOW.to_string()
}

pub fn browser_labels(app: &AppHandle) -> Vec<String> {
    lock(app)
        .windows
        .iter()
        .map(|window| window.label.clone())
        .collect()
}

pub fn any_ui(app: &AppHandle) -> Option<Webview> {
    let labels: Vec<String> = lock(app)
        .windows
        .iter()
        .map(|window| window.ui.clone())
        .collect();
    labels.iter().find_map(|label| app.get_webview(label))
}

pub fn active_id(app: &AppHandle) -> Option<u32> {
    let window = focused_window(app);
    lock(app).active_of(&window)
}

/// Batches `emit_tabs` so a mass close paints the strip once. WebView2 pumps its
/// message loop while a page view is destroyed, and a snapshot per tab plays a
/// separate close animation.
static TAB_EMIT_HOLD: AtomicU32 = AtomicU32::new(0);
static TAB_EMIT_WAITING: AtomicBool = AtomicBool::new(false);
static CLOSING_EMPTY_WINDOWS: AtomicBool = AtomicBool::new(false);

struct TabEmitHold;

impl TabEmitHold {
    fn new() -> Self {
        TAB_EMIT_HOLD.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for TabEmitHold {
    fn drop(&mut self) {
        TAB_EMIT_HOLD.fetch_sub(1, Ordering::SeqCst);
    }
}

fn flush_held_tab_emit(app: &AppHandle) {
    if TAB_EMIT_WAITING.swap(false, Ordering::SeqCst) {
        emit_tabs(app);
    }
}

pub fn emit_tabs(app: &AppHandle) {
    if TAB_EMIT_HOLD.load(Ordering::SeqCst) > 0 {
        TAB_EMIT_WAITING.store(true, Ordering::SeqCst);
        // The batch may have ended between the check and the flag. One caller emits.
        if TAB_EMIT_HOLD.load(Ordering::SeqCst) > 0
            || !TAB_EMIT_WAITING.swap(false, Ordering::SeqCst)
        {
            return;
        }
    }
    let snapshot = snapshot(app);
    #[cfg(debug_assertions)]
    crate::debug::performance::mark("snapshot");
    for chrome in &snapshot.windows {
        let Some(window) = app.get_window(&chrome.label) else {
            continue;
        };
        let mut title = chrome
            .active_id
            .and_then(|id| snapshot.tabs.iter().find(|tab| tab.id == id))
            .map(|tab| format!("{} - ce-automator", tab.title))
            .unwrap_or_else(|| "ce-automator".to_string());
        if crate::guest::active() {
            title = format!("{title} — Guest");
        }
        let _ = window.set_title(&crate::profiles::dev_window_title(&title));
    }
    let _ = app.emit("tabs-changed", &snapshot);
    session::schedule(app);
}

/// Settings every webview shares. WebView2 refuses to create a webview whose environment
/// options differ from another webview that uses the same profile folder.
/// Page view for one tab. A container uses its own user-data folder. An ephemeral tab is InPrivate.
fn page_builder(app: &AppHandle, id: u32, label: &str, url: WebviewUrl) -> WebviewBuilder<Wry> {
    let (container, ephemeral) = with_state(app, |state| {
        let Some(tab) = state.tabs.iter().find(|tab| tab.info.id == id) else {
            return (None, false);
        };
        let container = tab.info.group_id.and_then(|group| {
            state
                .groups
                .iter()
                .find(|item| item.id == group)
                .map(|item| item.container.clone())
                .filter(|container| !container.is_empty())
        });
        (container, tab.info.ephemeral)
    });
    if !crate::guest::active()
        && let Some(container) = container
    {
        let dir = crate::privacy::container_dir(app, &container);
        devtools::suppress_welcome(&dir);
        let mut builder = WebviewBuilder::new(label, url)
            .additional_browser_args(&browser_args(&dir))
            .data_directory(dir)
            .browser_extensions_enabled(false)
            .zoom_hotkeys_enabled(false);
        if let Some(environment) = container_environment(app, &container) {
            builder = builder.with_environment(environment);
        }
        return builder;
    }
    let mut builder = base_builder(app, label, url);
    if ephemeral || crate::guest::active() {
        builder = builder.incognito(true);
    }
    builder
}

fn container_environment(app: &AppHandle, container: &str) -> Option<webview2::WebViewEnvironment> {
    let labels = with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter(|tab| {
                tab.info.group_id.is_some_and(|group| {
                    state
                        .groups
                        .iter()
                        .any(|item| item.id == group && item.container == container)
                })
            })
            .filter_map(|tab| tab.webview.clone())
            .collect::<Vec<_>>()
    });
    labels.iter().find_map(|label| {
        app.get_webview(label)
            .as_ref()
            .and_then(webview2::environment_of)
    })
}

pub fn base_builder(app: &AppHandle, label: &str, url: WebviewUrl) -> WebviewBuilder<Wry> {
    let dir = paths::profile_dir(app);
    devtools::suppress_welcome(&dir);
    let mut builder = WebviewBuilder::new(label, url)
        .additional_browser_args(&browser_args(&dir))
        .data_directory(dir)
        .browser_extensions_enabled(false)
        .zoom_hotkeys_enabled(false);
    if let Some(environment) = any_ui(app).and_then(|ui| webview2::environment_of(&ui)) {
        builder = builder.with_environment(environment);
    }
    builder
}

/// `None` when no free port could be found. That folder then runs without a debugging port.
fn debugging_ports() -> &'static Mutex<HashMap<std::path::PathBuf, Option<u16>>> {
    static PORTS: std::sync::OnceLock<Mutex<HashMap<std::path::PathBuf, Option<u16>>>> =
        std::sync::OnceLock::new();
    PORTS.get_or_init(Default::default)
}

/// Chromium args for the WebView2 environment that uses the data folder `dir`.
///
/// The docked inspector loads from a localhost debugging port. Any process on this machine can
/// attach for the life of the session. `--remote-debugging-port=0` would let Chromium pick it,
/// but port 0 also turns on its automation mode (`navigator.webdriver` is true), and Google
/// sign-in refuses an automated browser. So a free port is picked here, once per folder: every
/// webview on one folder must pass the same string, or WebView2 rejects the later ones.
fn browser_args(dir: &std::path::Path) -> String {
    let port = *debugging_ports()
        .lock()
        .expect("debugging ports")
        .entry(dir.to_path_buf())
        .or_insert_with(free_local_port);
    debugging_args(port)
}

fn free_local_port() -> Option<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .ok()
        .filter(|port| *port != 0)
}

fn debugging_args(port: Option<u16>) -> String {
    match port {
        Some(port) => format!("{WEBVIEW_BROWSER_ARGS} --remote-debugging-port={port}"),
        None => WEBVIEW_BROWSER_ARGS.to_string(),
    }
}

/// The debugging port given to the WebView2 environment for `dir`, once one has been created.
pub fn debugging_port(dir: &std::path::Path) -> Option<u16> {
    debugging_ports()
        .lock()
        .expect("debugging ports")
        .get(dir)
        .copied()
        .flatten()
}

pub fn resolve(app: &AppHandle, input: &str) -> Url {
    let search = settings::get(app).search_url();
    paths::resolve_input(app, input, &search)
}

pub fn home_url(app: &AppHandle) -> Url {
    let home = settings::get(app).home_page;
    resolve(app, &home)
}

/// The most recently enabled override is chosen. `ce://newtab` is the fallback.
fn fresh_tab_url(app: &AppHandle) -> Url {
    resolve(app, paths::NEW_TAB)
}

pub struct OpenTab {
    pub url: Url,
    pub background: bool,
    pub index: Option<usize>,
    pub pinned: bool,
    pub title: Option<String>,
    /// Keep the tab entry and build its page view later. Session restore uses this so the window
    /// opens before every page view exists. The selected tab is activated at once. The others
    /// load in the background.
    pub lazy: bool,
    /// Window that owns the new tab. Empty uses the focused browser window.
    pub window: String,
    pub group: Option<u32>,
    pub muted: bool,
    pub ephemeral: bool,
    /// Session restore opens a bookmarks tab instead of revealing the resident page.
    pub keep_bookmarks: bool,
    /// Park the tab off the strip. The resident bookmarks page is created this way.
    pub shelf: bool,
    /// The address bar confirmed this `http` site. That host stays on `http` for this session.
    pub allow_http: bool,
    /// The first loads of this tab are not history. Session restore and saved pins use this.
    pub history_quiet: bool,
}

impl OpenTab {
    pub fn new(url: Url) -> Self {
        Self {
            url,
            background: false,
            index: None,
            pinned: false,
            title: None,
            lazy: false,
            window: String::new(),
            group: None,
            muted: false,
            ephemeral: false,
            keep_bookmarks: false,
            shelf: false,
            allow_http: false,
            history_quiet: false,
        }
    }
}

pub fn create_tab(
    app: &AppHandle,
    url: Option<String>,
    background: bool,
    index: Option<usize>,
) -> Result<u32, String> {
    create_tab_on(app, &focused_window(app), url, background, index)
}

/// Reuse this window's Agent tab, or the specific run tab for an approval.
pub fn open_agent_tab(app: &AppHandle, window: &str, run: Option<u32>) -> Result<(), String> {
    let url = run.map_or_else(|| "ce://agent".to_string(), |id| format!("ce://agent?run={id}"));
    let existing = with_state(app, |state| {
        state.tabs.iter().find(|tab| {
            !tab.shelf && tab.info.window == window
                && (tab.info.url == url || (run.is_none() && tab.info.url.starts_with("ce://agent?")))
        }).map(|tab| tab.info.id)
    });
    match existing {
        Some(id) => activate(app, id),
        None => create_tab_on(app, window, Some(url), false, None).map(|_| ()),
    }
}

pub fn create_tab_on(
    app: &AppHandle,
    window: &str,
    url: Option<String>,
    background: bool,
    index: Option<usize>,
) -> Result<u32, String> {
    create_tab_opening(app, window, url, background, index, false)
}

/// Opens `url` in a new tab and leaves an explicit `http` address on `http`.
pub fn create_tab_allowing_http(
    app: &AppHandle,
    window: &str,
    url: Option<String>,
    background: bool,
    index: Option<usize>,
) -> Result<u32, String> {
    create_tab_opening(app, window, url, background, index, true)
}

fn create_tab_opening(
    app: &AppHandle,
    window: &str,
    url: Option<String>,
    background: bool,
    index: Option<usize>,
    allow_http: bool,
) -> Result<u32, String> {
    let url = match url
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(text) => resolve(app, text),
        None => fresh_tab_url(app),
    };
    open(
        app,
        OpenTab {
            background,
            index,
            window: window.to_string(),
            allow_http,
            ..OpenTab::new(url)
        },
    )
}

pub fn open(app: &AppHandle, tab: OpenTab) -> Result<u32, String> {
    open_inner(app, tab, false)
}

fn preload_new_tab(app: &AppHandle, window: &str) {
    if crate::guest::active() {
        return;
    }
    let app = app.clone();
    let window = window.to_string();
    std::thread::spawn(move || {
        // Let the current tab paint before creating another WebView2 controller.
        std::thread::sleep(Duration::from_millis(250));
        let tab = OpenTab {
            window,
            background: true,
            shelf: true,
            ..OpenTab::new(paths::internal_url(&app, "newtab"))
        };
        if let Err(error) = open_inner(&app, tab, true) {
            eprintln!("preloading new tab: {error}");
        }
    });
}

fn open_inner(app: &AppHandle, tab: OpenTab, preload: bool) -> Result<u32, String> {
    let display = paths::display_url(app, tab.url.as_str());
    if !tab.keep_bookmarks
        && let Some(target) = bookmarks_target(&display)
    {
        let window = if tab.window.is_empty() {
            focused_window(app)
        } else {
            tab.window
        };
        return reveal_bookmarks(app, &window, target.folder.as_deref());
    }
    let zoom = page_zoom_for(app, &display);
    let window = if tab.window.is_empty() {
        focused_window(app)
    } else {
        tab.window.clone()
    };
    let fresh = display == paths::NEW_TAB && !tab.shelf && !tab.lazy
        && !tab.background && !tab.pinned && !tab.ephemeral && !tab.muted && !tab.history_quiet;
    let opened = with_state(app, |state| {
        if preload && (state.chrome(&window).is_none_or(|chrome| chrome.discarding)
            || state.tabs.iter().any(|item| item.preloaded_new_tab && item.info.window == window))
        {
            return None;
        }
        let owned = state.strip_indexes(&window).len();
        let pinned_count = state.pinned_count_of(&window);
        let local = if tab.pinned {
            tab.index.unwrap_or(pinned_count).min(pinned_count)
        } else {
            tab.index.unwrap_or(owned).clamp(pinned_count, owned)
        };
        let index = state.global_index_of(&window, local);
        let group = if preload || tab.pinned || tab.group.is_some() {
            tab.group
        } else {
            // A tab opened between two tabs of a group joins it.
            let before = index.checked_sub(1).and_then(|at| state.tabs.get(at));
            let after = state.tabs.get(index);
            match (before, after) {
                (Some(before), Some(after))
                    if before.info.group_id.is_some()
                        && before.info.group_id == after.info.group_id
                        && before.info.window == window =>
                {
                    before.info.group_id
                }
                _ => None,
            }
        };
        let ready = if fresh { state.take_new_tab(&window, group) } else { None };
        let warm = ready.is_some();
        let index = if warm { state.global_index_of(&window, local) } else { index };
        let id = ready.as_ref().map(|item| item.info.id).unwrap_or_else(|| {
            let id = state.next_id;
            state.next_id += 1;
            id
        });
        let pinned_panels = if tab.shelf {
            Vec::new()
        } else {
            state.pinned_panels(&window)
        };
        let title = tab
            .title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| display.clone());
        let entry = if let Some(mut item) = ready {
            item.info.group_id = group;
            item.panels = pinned_panels;
            item.last_shown = Instant::now();
            item
        } else {
            Tab {
                info: TabInfo {
                    id,
                    url: display.clone(),
                    title,
                    favicon: None,
                    pinned: tab.pinned,
                    loading: false,
                    can_go_back: false,
                    can_go_forward: false,
                    zoom,
                    loaded: false,
                    window: window.clone(),
                    audible: false,
                    muted: tab.muted,
                    sleeping: false,
                    group_id: if tab.pinned { None } else { group },
                    refresh_secs: 0,
                    watch_changes: false,
                    changed: false,
                    ephemeral: tab.ephemeral,
                    errors: 0,
                    notified: false,
                    unresponsive: false,
                    accent: None,
                    site: String::new(),
                    last_active: 0,
                    progress: 0,
                    failure: None,
                    sleep_saved: 0,
                    automated: false,
                },
                pending_url: Some(tab.url.clone()),
                webview: None,
                painted: false,
                blank_next: false,
                blank: false,
                title_ready: false,
                history_quiet: tab.history_quiet,
                restore_address: None,
                hold_download: false,
                last_shown: Instant::now(),
                applied_bounds: None,
                device_chrome_applied: false,
                last_heard: Instant::now(),
                meeting_live: false,
                hidden: false,
                applied_mute: None,
                last_refresh: Instant::now(),
                content_mark: None,
                accent_locked: false,
                shelf: tab.shelf,
                preloaded_new_tab: preload,
                panels: pinned_panels,
            }
        };
        state.tabs.insert(index, entry);
        state.normalize_groups();
        let none_active = state.active_of(&window).is_none();
        if !tab.shelf && (!tab.background || (none_active && !tab.lazy)) {
            state.set_window_active(&window, Some(id));
            if display == paths::NEW_TAB {
                state.select_only(id);
            }
        }
        Some((id, warm))
    });
    let Some((id, warm)) = opened else {
        return Ok(0); // A redundant preload, never returned to a tab opener.
    };
    if preload {
        if let Err(error) = open_page_view(app, id, false) {
            with_state(app, |state| state.tabs.retain(|item| item.info.id != id));
            return Err(error);
        }
        return Ok(id);
    }
    if fresh {
        preload_new_tab(app, &window);
    }
    if tab.allow_http && tab.url.scheme() == "http" {
        crate::privacy::allow_http_navigation(&tab.url);
    }
    if crate::system::handler_matches(tab.url.as_str(), &crate::settings::get(app).file_handlers) {
        crate::system::claim_file(id);
    }
    let is_active = lock(app).active_of(&window) == Some(id);
    if is_active && display == paths::NEW_TAB {
        // The address bar has to accept a key before this returns to the UI.
        // The page view is built on a later turn because creating it blocks the main thread.
        emit_tabs(app);
        send_command(app, &window, "new-tab");
        if warm {
            finish_new_tab(app, id, &window)?;
            return Ok(id);
        }
        let later = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(NEW_TAB_VIEW_DELAY);
            // Never select again here. A later click or a multi-selection wins.
            if let Err(error) = finish_new_tab(&later, id, &window) {
                eprintln!("new tab: {error}");
            }
        });
    } else if is_active {
        activate(app, id)?;
    } else {
        if !tab.lazy {
            // Leave an open menu up. The click that asked for a background tab did not dismiss it.
            open_page_view(app, id, false)?;
        }
        emit_tabs(app);
    }
    Ok(id)
}

fn ensure_webview(app: &AppHandle, id: u32) -> Result<(), String> {
    open_page_view(app, id, true)
}

/// Builds the page view for `id`. `dismiss` closes menus; a background tab leaves them open.
fn open_page_view(app: &AppHandle, id: u32, dismiss: bool) -> Result<(), String> {
    if with_state(app, |state| state.tab_mut(id).is_none_or(|tab| tab.webview.is_some() || tab.hold_download)) {
        return Ok(());
    }
    let fallback = paths::internal_url(app, "newtab");
    let pending = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.webview.is_some() || tab.hold_download {
            return None;
        }
        // A restored tab already has its address. Replacing a missing pending URL with the
        // new-tab page would drop the file the other computer had open.
        let pending_url = tab.pending_url.take();
        let url = pending_url.unwrap_or_else(|| {
            tab.restore_address
                .as_deref()
                .and_then(|address| Url::parse(address).ok())
                .unwrap_or(fallback)
        });
        let label = if crate::engine::hosts_remote() && crate::engine::is_remote_url(&url) {
            crate::engine::hosted_label(id)
        } else {
            format!("tab-{id}")
        };
        tab.webview = Some(label.clone());
        tab.applied_bounds = None;
        tab.device_chrome_applied = false;
        tab.info.loaded = true;
        tab.info.loading = true;
        Some((label, url))
    });
    let Some((label, url)) = pending else {
        return Ok(());
    };
    #[cfg(debug_assertions)]
    let _timer = crate::debug::performance::Span("create_view", std::time::Instant::now());
    if dismiss {
        if let Some(window) = with_state(app, |state| state.tab_window(id)) {
            crate::popup::close_all(app, &window, true);
        }
    }
    let built = if crate::engine::is_remote_url(&url) {
        crate::engine::open(app, id, &label, url.clone())
    } else {
        build_page_view(app, id, &label, url.clone()).map(|_| ())
    };
    if let Err(error) = built {
        with_state(app, |state| {
            if let Some(tab) = state.tab_mut(id) {
                tab.webview = None;
                tab.info.loaded = false;
                tab.info.loading = false;
                tab.pending_url = Some(url);
            }
        });
        return Err(error);
    }
    if let Some(window) = with_state(app, |state| state.tab_window(id)) {
        apply_audio(app, &window);
        if !dismiss && !with_state(app, |state| state.tab_mut(id).is_some_and(|tab| tab.preloaded_new_tab)) {
            crate::popup::refocus(app, &window);
        }
    }
    Ok(())
}

pub(crate) fn build_page_view(
    app: &AppHandle,
    id: u32,
    label: &str,
    url: Url,
) -> Result<Webview, String> {
    let window_label =
        with_state(app, |state| state.tab_window(id)).unwrap_or_else(|| WINDOW.to_string());
    let window = app
        .get_window(&window_label)
        .ok_or("The browser window is missing.")?;
    let (_, size) = page_rect(app, &window_label);
    let color = document_color(app, url.as_str());
    let load_app = app.clone();
    let title_app = app.clone();
    let window_app = app.clone();
    let mut builder = page_builder(app, id, label, WebviewUrl::External(url))
        // Tauri's handler consumes file drops on Windows. The page needs them for its own drop zones.
        .disable_drag_drop_handler()
        .background_color(color)
        .focused(false)
        .initialization_script_for_all_frames(webview2::WEBVIEW_CLOAK_SCRIPT)
        .initialization_script_for_all_frames(webview2::CLONE_MESSAGE_SCRIPT)
        .initialization_script(AUTOPLAY_GUARD_SCRIPT)
        .initialization_script(include_str!("teams_pip.js"))
        .initialization_script(page_background_script(app))
        .initialization_script(FORM_POST_SCRIPT)
        .initialization_script(ZOOM_WHEEL_SCRIPT)
        .on_page_load(move |_, payload| {
            // Back, Forward, or Stop already left this document. A late completion must
            // not put its address, or an aborted-connection screen, back on the tab.
            if crate::page_errors::ignore_load_event(id, payload.url().as_str()) {
                return;
            }
            let finished = matches!(payload.event(), PageLoadEvent::Finished);
            let loading = matches!(payload.event(), PageLoadEvent::Started);
            let url = paths::display_url(&load_app, payload.url().as_str());
            // A cancelled navigation reports the blank document. Keep the address the
            // tab was opened with until the real page arrives.
            let blank_report = url.to_ascii_lowercase().starts_with("about:")
                && with_state(&load_app, |state| {
                    state.tab_mut(id).is_some_and(|tab| {
                        tab.info.url.starts_with("http://") || tab.info.url.starts_with("https://")
                    })
                });
            if blank_report {
                return;
            }
            let new_tab_page = url == paths::NEW_TAB;
            let bench_url = url.clone();
            let fresh = with_state(&load_app, |state| {
                state.tab_mut(id).is_some_and(|tab| !tab.painted)
            });
            let first = finished && fresh;
            // Computed before the tab URL changes, so a cross-site load picks the new page's zoom.
            let opening_zoom = page_zoom_for(&load_app, &url);
            update(&load_app, id, |tab| {
                if tab.info.url != url {
                    if let Some(zoom) =
                        zoom_for_navigation(&tab.info.url, &url, tab.info.zoom, opening_zoom)
                    {
                        tab.info.zoom = zoom;
                    }
                    tab.title_ready = false;
                } else if crate::page_rules::is_challenge_url(&url) {
                    // A restored punish tab kept the site zoom. The slider is drawn at 100%.
                    tab.info.zoom = 1.0;
                }
                tab.info.loading = loading;
                tab.info.url = url;
                if finished {
                    tab.painted = true;
                    tab.blank = false;
                    tab.blank_next = false;
                }
            });
            let owner = with_state(&load_app, |state| state.tab_window(id))
                .unwrap_or_else(|| WINDOW.to_string());
            if finished {
                remember_visit(&load_app, id);
                crate::engine::bench_navigation("webview2", &bench_url);
                place_pages(&load_app, &owner, false);
                apply_device_chrome(&load_app, &owner);
                crate::system::attach_open_file(&load_app, id, payload.url().as_str());
            }
            let active = lock(&load_app).active_of(&owner) == Some(id);
            // The new page view takes focus as soon as it starts loading. Take it back
            // for the new tab page then, instead of waiting until the document finishes.
            // A background tab is parked off screen, so focus returns to the menu that
            // opened it, or to the tab the user is looking at.
            if active && new_tab_page && fresh && (loading || finished) {
                focus_active(&load_app, &owner);
            } else if first && active {
                focus_active(&load_app, &owner);
            } else if !active && (loading || first)
                && !with_state(&load_app, |state| state.tab_mut(id).is_some_and(|tab| tab.preloaded_new_tab))
            {
                if crate::popup::kind(&load_app, &owner).is_some() {
                    crate::popup::refocus(&load_app, &owner);
                } else {
                    focus_active(&load_app, &owner);
                }
            }
            // WebView2 returns a page to 100% when its document loads. Setting the factor
            // before that load does not stick. The value on the tab is the default page
            // zoom, the site's remembered zoom, or a Ctrl +/- change.
            if loading || finished {
                let factor = with_state(&load_app, |state| {
                    state.index_of(id).map(|index| state.tabs[index].info.zoom)
                });
                if let Some(factor) = factor
                    && let Some(webview) = page_view(&load_app, id)
                {
                    let _ = webview.set_zoom(factor);
                }
            }
        })
        .on_document_title_changed(move |_, title| {
            let url = with_state(&title_app, |state| {
                let Some(tab) = state.tab_mut(id) else {
                    return None;
                };
                tab.title_ready = true;
                tab.info.title = if title.trim().is_empty() {
                    tab.info.url.clone()
                } else {
                    title
                };
                Some((tab.info.url.clone(), tab.info.title.clone()))
            });
            if let Some((url, title)) = url {
                history::set_title(&title_app, &url, &title);
                emit_tabs(&title_app);
            }
        })
        .on_new_window(move |url, features| new_window(&window_app, Some(id), url, features));
    if !crate::guest::minimal() {
        builder = builder.initialization_script(PEEK_CLICK_SCRIPT);
    }
    // A visible webview's first frame is white. Keep it off the page until the document has painted.
    let webview = window
        .add_child(builder, parked_position(), size)
        .map_err(|error| error.to_string())?;
    webview2::attach_page_hooks(app, &webview, id);
    let zoom = with_state(app, |state| {
        state
            .index_of(id)
            .map(|index| state.tabs[index].info.zoom)
            .unwrap_or(1.0)
    });
    if (zoom - 1.0).abs() > 0.001 {
        let _ = webview.set_zoom(zoom);
    }
    Ok(webview)
}

fn page_zoom_for(app: &AppHandle, url: &str) -> f64 {
    if url.starts_with(paths::INTERNAL_SCHEME) || crate::page_rules::is_challenge_url(url) {
        1.0
    } else {
        crate::page_rules::zoom_for(app, url)
            .unwrap_or_else(|| settings::get(app).page_zoom_factor())
    }
}

/// Zoom to put on a tab when `previous` navigates to `next`. `None` keeps `current`.
/// `opening` is the zoom a fresh load of `next` would use.
fn zoom_for_navigation(previous: &str, next: &str, current: f64, opening: f64) -> Option<f64> {
    if previous == next {
        return None;
    }
    // The punish page is the same site as the store, but it has to stay at 100%.
    // 75% on a 125% display makes devicePixelRatio 0.9375 and the slider redraws itself.
    let was_challenge = crate::page_rules::is_challenge_url(previous);
    let now_challenge = crate::page_rules::is_challenge_url(next);
    if now_challenge && !was_challenge {
        return ((current - 1.0).abs() > 0.001).then_some(1.0);
    }
    if was_challenge && !now_challenge {
        return ((current - opening).abs() > 0.001).then_some(opening);
    }
    let was_internal = previous.starts_with(paths::INTERNAL_SCHEME);
    let now_internal = next.starts_with(paths::INTERNAL_SCHEME);
    let site_changed = settings::sleep_site_key(previous) != settings::sleep_site_key(next);
    match (was_internal, now_internal) {
        (_, true) if !was_internal => Some(1.0),
        (true, false) => Some(opening),
        (false, false) if site_changed && (current - opening).abs() > 0.001 => Some(opening),
        _ => None,
    }
}

/// Pauses video and audio that start before the user clicks or presses a key in this document.
/// The click that opened the tab, and selecting the tab, do not count: both can satisfy
/// Chromium's autoplay policy without a gesture inside this page.
///
/// A call plays the dial tone from the click, then the other person through an `AudioContext`
/// or a frame that did not receive that click. `suspend()` stays in progress after it is called,
/// and `resume()` while the context is still running does nothing, so the context was left
/// suspended and the answered call was silent. Resume waits until that suspend finishes.
/// Ringback and the microphone resume that context. A ringtone is an audio file started by the
/// incoming invite, with no click, so audio elements are left free to play. Ordinary video stays
/// paused until a click.
const AUTOPLAY_GUARD_SCRIPT: &str = r#"(function () {
  try {
    var challenge = String(location.href || "").toLowerCase();
    if (challenge.indexOf("_____tmd_____") !== -1 || challenge.indexOf("x5secdata=") !== -1 || challenge.indexOf("x5step=") !== -1 || challenge.indexOf("secaptcha") !== -1 || challenge.indexOf("nocaptcha") !== -1) return;
  } catch (e) {}
  if (window.__ceAutoplayGuard || !window.HTMLMediaElement || !HTMLMediaElement.prototype) return;
  window.__ceAutoplayGuard = true;
  var allowed = false;
  var audioLive = false;
  var nativePlay = HTMLMediaElement.prototype.play;
  var nativePause = HTMLMediaElement.prototype.pause;
  var roots = [];
  var contexts = [];
  var resumeWaiters = [];
  var nativeResume = null;
  var nativeSuspend = null;
  var timer = 0;
  var scan = 0;

  function finish() {
    if (timer) clearInterval(timer);
    if (scan) clearInterval(scan);
    timer = 0;
    scan = 0;
  }
  function notifyFrames() {
    var frames = [];
    function collect(root, depth) {
      if (!root || depth > 6 || !root.querySelectorAll) return;
      var found;
      try { found = root.querySelectorAll("iframe, frame"); } catch (error) { found = []; }
      for (var i = 0; i < found.length; i++) frames.push(found[i]);
      var nodes;
      try { nodes = root.querySelectorAll("*"); } catch (error) { return; }
      for (var n = 0; n < nodes.length; n++) {
        if (nodes[n].shadowRoot) collect(nodes[n].shadowRoot, depth + 1);
      }
    }
    collect(document, 0);
    for (var i = 0; i < frames.length; i++) {
      try {
        if (frames[i].contentWindow) frames[i].contentWindow.postMessage({ type: "ce-autoplay-release" }, "*");
      } catch (error) {}
    }
  }
  function notifyParent() {
    if (!window.parent || window.parent === window) return;
    try { window.parent.postMessage({ type: "ce-autoplay-release-up" }, "*"); } catch (error) {}
  }
  function resumeContext(ctx) {
    if (!nativeResume) return Promise.resolve();
    var pending = ctx.__ceSuspend;
    ctx.__ceSuspend = null;
    var run = function () { return nativeResume.call(ctx); };
    if (pending && pending.then) return pending.then(run, run);
    return run();
  }
  function resumeParked() {
    audioLive = true;
    var pending = contexts.slice();
    for (var i = 0; i < pending.length; i++) {
      try {
        var resumed = resumeContext(pending[i]);
        if (resumed && resumed.catch) resumed.catch(function () {});
      } catch (error) {}
    }
    var waiting = resumeWaiters;
    resumeWaiters = [];
    for (var n = 0; n < waiting.length; n++) {
      try { waiting[n](); } catch (error) {}
    }
  }
  function release() {
    if (allowed) {
      finish();
      return;
    }
    allowed = true;
    finish();
    resumeParked();
    notifyFrames();
    notifyParent();
  }
  function arm(event) {
    if (event && event.isTrusted) release();
  }
  ["pointerdown", "mousedown", "touchstart", "keydown", "click"].forEach(function (type) {
    window.addEventListener(type, arm, true);
  });

  var NativeAudio = window.AudioContext || window.webkitAudioContext;
  if (NativeAudio && NativeAudio.prototype && NativeAudio.prototype.resume && NativeAudio.prototype.suspend) {
    nativeResume = NativeAudio.prototype.resume;
    nativeSuspend = NativeAudio.prototype.suspend;
    function park(ctx) {
      if (contexts.indexOf(ctx) === -1) contexts.push(ctx);
      var op;
      try { op = nativeSuspend.call(ctx); } catch (error) { op = Promise.resolve(); }
      if (!op || !op.then) op = Promise.resolve();
      ctx.__ceSuspend = op;
      op.then(function () {
        if (allowed) return nativeResume.call(ctx);
      }).catch(function () {});
    }
    var WrappedAudio = function AudioContext(options) {
      var ctx = options === undefined ? new NativeAudio() : new NativeAudio(options);
      if (!allowed && !audioLive) park(ctx);
      return ctx;
    };
    WrappedAudio.prototype = NativeAudio.prototype;
    if (window.AudioContext) window.AudioContext = WrappedAudio;
    if (window.webkitAudioContext) window.webkitAudioContext = WrappedAudio;
    NativeAudio.prototype.resume = function () {
      var ctx = this;
      if (!allowed && !audioLive) {
        return new Promise(function (resolve, reject) {
          resumeWaiters.push(function () {
            resumeContext(ctx).then(resolve, reject);
          });
        });
      }
      return resumeContext(ctx);
    };
  }

  function streamOnly(media) {
    try {
      var value = media && media.srcObject;
      if (!value) return false;
      if (typeof MediaStream !== "undefined" && value instanceof MediaStream) return true;
      return typeof value.getTracks === "function";
    } catch (error) {
      return false;
    }
  }

  function stop(media) {
    if (allowed || !media || media.nodeType !== 1) return;
    var tag = media.tagName;
    if (tag !== "VIDEO") return;
    if (streamOnly(media)) return;
    try {
      if (media.autoplay || (media.hasAttribute && media.hasAttribute("autoplay"))) media.autoplay = false;
      if (!media.paused && !media.ended) nativePause.call(media);
    } catch (error) {}
  }

  function watch(root) {
    if (!root || root.__ceAutoplayWatch) return;
    try { root.__ceAutoplayWatch = true; } catch (error) { return; }
    function onPlay(event) {
      var media = event.target;
      if (streamOnly(media) || (media && media.tagName === "AUDIO")) resumeParked();
      else stop(media);
    }
    root.addEventListener("play", onPlay, true);
    root.addEventListener("playing", onPlay, true);
  }

  function remember(root) {
    if (!root || roots.indexOf(root) !== -1) return;
    roots.push(root);
    watch(root);
  }

  function discover(root, depth) {
    if (allowed || !root || depth > 6 || !root.querySelectorAll) return;
    remember(root);
    var nodes;
    try { nodes = root.querySelectorAll("*"); } catch (error) { return; }
    for (var n = 0; n < nodes.length; n++) {
      if (nodes[n].shadowRoot) discover(nodes[n].shadowRoot, depth + 1);
    }
  }

  function tick() {
    if (allowed) {
      release();
      return;
    }
    for (var i = 0; i < roots.length; i++) {
      var media;
      try { media = roots[i].querySelectorAll("video, audio"); } catch (error) { continue; }
      for (var n = 0; n < media.length; n++) stop(media[n]);
    }
  }

  HTMLMediaElement.prototype.play = function () {
    if (streamOnly(this) || this.tagName === "AUDIO") {
      resumeParked();
      return nativePlay.apply(this, arguments);
    }
    if (!allowed) {
      var media = this;
      media.__ceWantPlay = true;
      var settled = new Promise(function (resolve, reject) {
        queueMicrotask(function () {
          if (streamOnly(media) || allowed) {
            if (streamOnly(media)) resumeParked();
            try { nativePlay.call(media).then(resolve, reject); } catch (error) { reject(error); }
            return;
          }
          try { media.autoplay = false; } catch (error) {}
          stop(media);
          reject(new DOMException("Playback needs a click in the page.", "NotAllowedError"));
        });
      });
      settled.catch(function () {});
      return settled;
    }
    return nativePlay.apply(this, arguments);
  };

  var autoplay = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "autoplay");
  if (autoplay && autoplay.get && autoplay.set) {
    Object.defineProperty(HTMLMediaElement.prototype, "autoplay", {
      configurable: true,
      enumerable: autoplay.enumerable,
      get: function () { return autoplay.get.call(this); },
      set: function (value) {
        if (value) this.__ceWantAutoplay = true;
        if (value && (streamOnly(this) || this.tagName === "AUDIO")) resumeParked();
        autoplay.set.call(this, !!value && (allowed || streamOnly(this) || this.tagName === "AUDIO"));
      }
    });
  }

  var srcObject = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "srcObject");
  if (srcObject && srcObject.get && srcObject.set) {
    Object.defineProperty(HTMLMediaElement.prototype, "srcObject", {
      configurable: true,
      enumerable: srcObject.enumerable,
      get: function () { return srcObject.get.call(this); },
      set: function (value) {
        srcObject.set.call(this, value);
        if (!streamOnly(this)) return;
        var wanted = this.__ceWantPlay || this.__ceWantAutoplay;
        resumeParked();
        if (!wanted) return;
        this.__ceWantPlay = false;
        try {
          var started = nativePlay.call(this);
          if (started && started.catch) started.catch(function () {});
        } catch (error) {}
      }
    });
  }

  var devices = navigator.mediaDevices;
  if (devices && devices.getUserMedia) {
    var nativeCapture = devices.getUserMedia.bind(devices);
    devices.getUserMedia = function (constraints) {
      return nativeCapture(constraints).then(function (stream) {
        try {
          if (stream && stream.getAudioTracks && stream.getAudioTracks().length) resumeParked();
        } catch (error) {}
        return stream;
      });
    };
  }

  var nativeAttach = Element.prototype.attachShadow;
  if (nativeAttach) {
    Element.prototype.attachShadow = function () {
      var root = nativeAttach.apply(this, arguments);
      remember(root);
      return root;
    };
  }

  remember(document);
  window.__ceStopAutoplay = function () {
    discover(document, 0);
    tick();
  };
  window.__ceAllowPlayback = release;
  window.__cePlayMedia = function (media) {
    release();
    return nativePlay.call(media);
  };
  tick();
  timer = setInterval(tick, 250);
  scan = setInterval(function () { discover(document, 0); }, 2000);
  document.addEventListener("DOMContentLoaded", function () {
    discover(document, 0);
    tick();
  });
  window.addEventListener("message", function (event) {
    var data = event.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "ce-autoplay-query") {
      if (allowed && event.source && event.source !== window) {
        try { event.source.postMessage({ type: "ce-autoplay-release" }, "*"); } catch (error) {}
      }
      return;
    }
    if (data.type === "ce-autoplay-release" && event.source === window.parent && window.parent !== window) {
      release();
      return;
    }
    var fromChild = event.source && event.source !== window && event.source.parent === window;
    if (data.type === "ce-autoplay-release-up" && fromChild && event.origin === location.origin) release();
  });
  if (window.parent && window.parent !== window) {
    try { window.parent.postMessage({ type: "ce-autoplay-query" }, "*"); } catch (error) {}
  }
})();"#;

/// Ctrl+scroll zooms the page. A site that already handled the wheel, such as a map, is left alone.
const ZOOM_WHEEL_SCRIPT: &str = r#"(function () {
  var bucket = 0;
  window.addEventListener("wheel", function (event) {
    if (!event.ctrlKey || event.defaultPrevented || event.deltaY === 0) {
      if (!event.ctrlKey) bucket = 0;
      return;
    }
    event.preventDefault();
    if (event.deltaMode === 2) {
      bucket = 0;
      post(event.deltaY < 0 ? "in" : "out");
      return;
    }
    bucket += event.deltaY;
    var notch = event.deltaMode === 1 ? 1 : 100;
    if (Math.abs(bucket) < notch) return;
    var change = bucket < 0 ? "in" : "out";
    bucket = 0;
    post(change);
  }, { passive: false });
  function post(change) {
    var host = window.__ceHost || (window.chrome && window.chrome.webview);
    if (host) host.postMessage({ type: "ce-zoom", change: change });
  }
})();"#;

/// Shift+click on a web link asks the browser for a peek. Ctrl+Shift+click asks for a
/// background tab. `page_hooks` reads both messages. The peek click is left alone: WebView2
/// also raises a new-window request for it, and cancelling the click drops that request when
/// the message never arrives. Ctrl+Shift cancels the click so the current page stays put.
const PEEK_CLICK_SCRIPT: &str = r#"(function () {
  if (!/^https?:$/.test(location.protocol)) return;
  function linkHref(event) {
    var path = event.composedPath ? event.composedPath() : [event.target];
    for (var i = 0; i < path.length; i++) {
      var node = path[i];
      if (!node || node.nodeType !== 1) continue;
      var link = node.tagName === "A" ? node : (node.closest ? node.closest("a[href]") : null);
      if (!link) continue;
      var href = typeof link.href === "string" ? link.href : "";
      if (/^https?:/i.test(href)) return href;
    }
    return "";
  }
  document.addEventListener("click", function (event) {
    if (event.button !== 0 || event.altKey || event.metaKey) return;
    var href = linkHref(event);
    var host = window.__ceHost || (window.chrome && window.chrome.webview);
    if (!href || !host) return;
    if (event.ctrlKey && event.shiftKey) {
      event.preventDefault();
      host.postMessage({ type: "ce-background-tab", url: href });
      return;
    }
    if (!event.shiftKey || event.ctrlKey) return;
    host.postMessage({ type: "ce-peek", url: href });
  }, true);
})();"#;

/// A POST form aimed at `_blank` (store hand-offs such as ExpertVoice's "Visit brand") is
/// cancelled and posted to the browser, which replays it in a new tab with `open_form_post`.
/// WebView2 can only carry the form body into a top-level window it is handed, and a tab is a
/// child view, so the new-window request alone would reopen the action URL as an empty GET.
const FORM_POST_SCRIPT: &str = r#"(function () {
  if (!/^https?:$/.test(location.protocol)) return;
  var LIMIT = 16 * 1024 * 1024;
  var proto = HTMLFormElement.prototype;
  var nativeSubmit = proto.submit;
  function read(name, form) {
    var descriptor = Object.getOwnPropertyDescriptor(proto, name);
    return descriptor && descriptor.get ? descriptor.get.call(form) : "";
  }
  function pick(submitter, attr, name, form) {
    if (submitter && submitter.hasAttribute && submitter.hasAttribute(attr)) return submitter[name];
    return read(name, form);
  }
  function opensTab(form, submitter) {
    var target = submitter && submitter.hasAttribute && submitter.hasAttribute("formtarget")
      ? submitter.getAttribute("formtarget")
      : form.getAttribute("target");
    if (target === null) {
      var base = document.querySelector("base[target]");
      target = base ? base.getAttribute("target") : "";
    }
    return String(target || "").trim().toLowerCase() === "_blank";
  }
  function entries(data) {
    var list = [];
    data.forEach(function (value, key) {
      list.push([key, typeof value === "string" ? value : value.name]);
    });
    return list;
  }
  function encode(action, type, data) {
    if (type === "multipart/form-data") {
      var request = new Request(action, { method: "POST", body: data });
      var header = request.headers.get("content-type") || type;
      return request.arrayBuffer().then(function (buffer) {
        return { type: header, bytes: new Uint8Array(buffer) };
      });
    }
    var text = type === "text/plain"
      ? entries(data).map(function (pair) { return pair[0] + "=" + pair[1] + "\r\n"; }).join("")
      : new URLSearchParams(entries(data)).toString();
    return Promise.resolve({ type: type, bytes: new TextEncoder().encode(text) });
  }
  function base64(bytes) {
    var out = "";
    for (var i = 0; i < bytes.length; i += 0x8000) {
      out += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return btoa(out);
  }
  function replay(form, submitter) {
    var host = window.__ceHost || (window.chrome && window.chrome.webview);
    if (!host || !(form instanceof HTMLFormElement)) return false;
    if (String(pick(submitter, "formmethod", "formMethod", form) || read("method", form)).toLowerCase() !== "post") return false;
    if (!opensTab(form, submitter)) return false;
    var action = pick(submitter, "formaction", "formAction", form) || read("action", form);
    if (!/^https?:/i.test(action)) return false;
    var type = String(pick(submitter, "formenctype", "formEnctype", form) || read("enctype", form)).toLowerCase();
    var data;
    try { data = new FormData(form, submitter || undefined); } catch (error) { data = new FormData(form); }
    encode(action, type, data).then(function (body) {
      if (body.bytes.length > LIMIT) throw new Error("form too large");
      host.postMessage({ type: "ce-form-post", url: action, contentType: body.type, body: base64(body.bytes) });
    }).catch(function () {
      nativeSubmit.call(form);
    });
    return true;
  }
  window.addEventListener("submit", function (event) {
    if (event.defaultPrevented) return;
    if (replay(event.target, event.submitter)) event.preventDefault();
  });
  proto.submit = function () {
    if (!replay(this, null)) return nativeSubmit.call(this);
  };
})();"#;

/// Largest form body `open_form_post` replays. Matches `LIMIT` in `FORM_POST_SCRIPT`.
const FORM_POST_LIMIT: usize = 16 * 1024 * 1024;

/// Opens a tab beside `opener` and sends the form from `FORM_POST_SCRIPT` there as a POST.
/// The tab starts blank so the action URL is never requested without its body.
pub fn open_form_post(
    app: &AppHandle,
    opener: u32,
    action: &str,
    page: &str,
    content_type: &str,
    body: Vec<u8>,
) {
    let Some(url) = http_link(action).and_then(|url| Url::parse(&url).ok()) else {
        return;
    };
    if body.len() > FORM_POST_LIMIT {
        return;
    }
    let Some(headers) = form_post_headers(page, &url, content_type) else {
        return;
    };
    let Ok(blank) = Url::parse("about:blank") else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(id) = open_beside(&app, opener, blank, false) else {
            return;
        };
        crate::automation::effects::remember_tab(opener, id);
        if let Some(webview) = page_view(&app, id) {
            webview2::navigate_post(&webview, url.as_str(), &headers, body);
        }
    });
}

/// Request headers a browser sends with a form POST from `page` to `action`, with the
/// default `strict-origin-when-cross-origin` referrer. `None` for a content type that is not
/// one of the three form encodings.
fn form_post_headers(page: &str, action: &Url, content_type: &str) -> Option<String> {
    let content_type = content_type.trim();
    let lower = content_type.to_ascii_lowercase();
    let known = lower == "application/x-www-form-urlencoded"
        || lower == "text/plain"
        || lower.starts_with("multipart/form-data; boundary=");
    if !known || content_type.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut headers = format!("Content-Type: {content_type}");
    let Ok(mut page) = Url::parse(page) else {
        return Some(headers);
    };
    if !matches!(page.scheme(), "http" | "https") {
        return Some(headers);
    }
    page.set_fragment(None);
    let origin = page.origin().ascii_serialization();
    headers.push_str(&format!("\r\nOrigin: {origin}"));
    let referrer = if page.origin() == action.origin() {
        Some(page.to_string())
    } else if page.scheme() == "https" && action.scheme() == "http" {
        None
    } else {
        Some(format!("{origin}/"))
    };
    if let Some(referrer) = referrer {
        headers.push_str(&format!("\r\nReferer: {referrer}"));
    }
    Some(headers)
}

/// How long the page message and the new-window request for one Ctrl+Shift+click count as
/// the same open.
const BACKGROUND_LINK_FOR: Duration = Duration::from_millis(500);

/// The click that already opened a background tab, so the other delivery does not open a second.
static BACKGROUND_LINK: Mutex<Option<(u32, String, Instant)>> = Mutex::new(None);

/// Ctrl+Shift+click on a link. Shift alone is a peek. Ctrl alone keeps the new tab in front.
pub fn link_click_background(shift: bool, ctrl: bool, alt: bool) -> bool {
    ctrl && shift && !alt
}

/// First caller for this click opens the background tab. The page message and the new-window
/// request both arrive, and the second one must not open another tab.
pub fn claim_background_link(opener: u32, raw: &str) -> bool {
    let Some(url) = http_link(raw) else {
        return false;
    };
    let mut slot = BACKGROUND_LINK.lock().expect("background link");
    if let Some((id, previous, at)) = slot.as_ref()
        && *id == opener
        && previous == &url
        && at.elapsed() < BACKGROUND_LINK_FOR
    {
        return false;
    }
    *slot = Some((opener, url, Instant::now()));
    true
}

fn background_link_taken(opener: u32, raw: &str) -> bool {
    let Some(url) = http_link(raw) else {
        return false;
    };
    let slot = BACKGROUND_LINK.lock().expect("background link");
    matches!(
        slot.as_ref(),
        Some((id, previous, at))
            if *id == opener && previous == &url && at.elapsed() < BACKGROUND_LINK_FOR
    )
}

fn http_link(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// Ctrl+Shift+click on a link in tab `opener`. The new tab stays behind the current page.
pub fn open_background_link(app: &AppHandle, opener: u32, raw: &str) {
    if !claim_background_link(opener, raw) {
        return;
    }
    let Some(url) = http_link(raw).and_then(|url| Url::parse(&url).ok()) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = open_beside(&app, opener, url, true);
    });
}

/// Paints app pages before their CSS loads. The app stylesheet comes later and overrides this.
pub fn page_background_script(app: &AppHandle) -> String {
    let origin = paths::app_origin(app).origin().ascii_serialization();
    let color = settings::page_color(app);
    format!(
        r##"(function () {{
  if (location.origin !== "{origin}") return;
  if (location.hash.indexOf("#/popup/") === 0) return;
  var css = "html,body{{background-color:#{r:02x}{g:02x}{b:02x}}}";
  var observer = null;
  function mount() {{
    var root = document.head || document.body || document.documentElement;
    if (!root) return false;
    if (document.getElementById("ce-page-background")) return true;
    var style = document.createElement("style");
    style.id = "ce-page-background";
    style.textContent = css;
    root.appendChild(style);
    if (observer) observer.disconnect();
    return true;
  }}
  if (mount()) return;
  observer = new MutationObserver(mount);
  observer.observe(document, {{ childList: true }});
  document.addEventListener("DOMContentLoaded", mount);
}})();"##,
        origin = origin,
        r = color.0,
        g = color.1,
        b = color.2,
    )
}

/// `target="_blank"` links become tabs. Script popups that ask for a size (OAuth sign-in,
/// payment windows) open as real windows so `window.opener` keeps working.
pub fn new_window(
    app: &AppHandle,
    opener: Option<u32>,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<Wry> {
    blank_tab(app, None, opener, url, features)
}

/// A sized `window.open` has to be a top-level window that shares the opener's WebView2
/// environment. Letting WebView2 build the default popup freezes this process and leaves
/// a window with no title bar, because every page view here is a child of the browser window.
///
/// The window is created without a navigation and handed to `SetNewWindow`. WebView2 commits
/// the popup as that webview's first document.
fn script_window(
    app: &AppHandle,
    opener: Option<u32>,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<Wry> {
    let meeting = url.as_str() == "about:blank#ce-meeting-pip"
        && opener.and_then(|id| tab_page_url(app, id)).is_some_and(|page| teams_page(&page));
    let Some(size) = features.size() else {
        return NewWindowResponse::Deny;
    };
    let Ok(blank) = Url::parse(PENDING_NEW_WINDOW) else {
        return NewWindowResponse::Deny;
    };
    let width = size.width.max(240.0);
    let height = size.height.max(160.0);
    let label = with_state(app, |state| {
        state.next_popup += 1;
        format!("script-{}", state.next_popup)
    });
    let environment = features.opener().environment.clone();
    let position = features.position();
    let host = app.clone();
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(blank))
        .initialization_script(webview2::CLONE_MESSAGE_SCRIPT)
        .title(crate::profiles::dev_window_title("ce-automator"))
        .inner_size(width, height)
        .min_inner_size(240.0, 160.0)
        .decorations(true)
        .shadow(true)
        .focused(!meeting)
        .always_on_top(meeting)
        .browser_extensions_enabled(false)
        .devtools(true)
        .with_environment(environment)
        .on_new_window(move |url, features| new_window(&host, None, url, features));
    // The opener's environment is the profile that actually loads. Without an explicit
    // directory, Tauri falls back to the app's local-data folder and locks it.
    #[cfg(all(windows, debug_assertions))]
    {
        builder = builder.data_directory(paths::profile_dir(app));
    }
    if meeting {
        builder = builder.on_navigation(|url| {
            matches!(url.as_str(), "about:blank" | "about:blank#ce-meeting-pip")
        });
    }
    if let Some(position) = position {
        builder = builder.position(position.x, position.y);
    }
    match builder.build() {
        Ok(window) => {
            if let Some(opener) = opener {
                crate::automation::effects::remember_window(opener, window.label().to_string());
            }
            webview2::close_window_when_requested(app, window.label());
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            eprintln!("script window: {error}");
            NewWindowResponse::Deny
        }
    }
}

fn blank_tab(
    app: &AppHandle,
    host: Option<String>,
    opener: Option<u32>,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<Wry> {
    if url.scheme() == "chrome-extension" {
        return NewWindowResponse::Deny;
    }
    if features.size().is_some() {
        return script_window(app, opener, url, features);
    }
    // Shift+click is a new-window request. Opening a tab for it focuses that tab and
    // closes the peek the page script just asked for.
    let (shift, ctrl, alt) = webview2::pointer_modifiers();
    let remembered = opener.is_some_and(|id| crate::peek::remembers_click(id, url.as_str()));
    if let Some(id) = opener
        && !crate::guest::minimal()
        && (crate::peek::from_new_window(shift, ctrl, alt, url.scheme()) || remembered)
    {
        let app = app.clone();
        let raw = url.to_string();
        if settings::get(&app).peek_on_shift_click {
            crate::peek::hold_focus(&app, id);
        }
        tauri::async_runtime::spawn(async move {
            crate::peek::request(&app, id, &raw);
        });
        return NewWindowResponse::Deny;
    }
    // Ctrl+Shift+click opens behind the current page. The page message may already have
    // opened that tab, and this request must not open a second one in front.
    let background = link_click_background(shift, ctrl, alt);
    if let Some(id) = opener {
        if background {
            if !claim_background_link(id, url.as_str()) {
                return NewWindowResponse::Deny;
            }
        } else if background_link_taken(id, url.as_str()) {
            return NewWindowResponse::Deny;
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (window, index, group) = match opener {
            Some(id) => {
                let state = lock(&app);
                match state.local_index(id) {
                    Some((window, local)) => {
                        let group = state
                            .index_of(id)
                            .and_then(|index| state.tabs[index].info.group_id);
                        (window, Some(local + 1), group)
                    }
                    None => (
                        host.unwrap_or_else(|| WINDOW.to_string()),
                        None,
                        None,
                    ),
                }
            }
            None => (
                host.unwrap_or_else(|| focused_window(&app)),
                None,
                None,
            ),
        };
        if let Ok(id) = open(
            &app,
            OpenTab {
                index,
                window,
                group,
                background,
                ..OpenTab::new(url)
            },
        ) && let Some(opener) = opener
        {
            crate::automation::effects::remember_tab(opener, id);
        }
    });
    NewWindowResponse::Deny
}

/// Opens `url` right after tab `opener`, in the same window and group.
pub fn open_beside(
    app: &AppHandle,
    opener: u32,
    url: Url,
    background: bool,
) -> Result<u32, String> {
    let place = with_state(app, |state| {
        let (window, local) = state.local_index(opener)?;
        let group = state
            .index_of(opener)
            .and_then(|index| state.tabs[index].info.group_id);
        Some((window, local, group))
    });
    let Some((window, local, group)) = place else {
        return open(
            app,
            OpenTab {
                background,
                ..OpenTab::new(url)
            },
        );
    };
    open(
        app,
        OpenTab {
            background,
            index: Some(local + 1),
            window,
            group,
            ..OpenTab::new(url)
        },
    )
}

/// Opens another browser window in this process. Page views share the profile folder.
/// A window of its own for an installed site, then one tab at that address.
pub fn open_site_window(app: &AppHandle, title: &str, url: &str) -> Result<String, String> {
    let label = allocate_window(app);
    if let Err(error) = create_browser_window(app, &label) {
        with_state(app, |state| {
            state.windows.retain(|window| window.label != label);
        });
        return Err(error);
    }
    if let Some(window) = app.get_window(&label) {
        let _ = window.set_title(&crate::profiles::dev_window_title(title));
    }
    let _ = create_tab_on(app, &label, Some(url.to_string()), false, None);
    let _ = ensure_bookmarks_host(app, &label);
    Ok(label)
}

/// Opens `url` in a new browser window, offset from the window in front.
pub fn open_url_window(app: &AppHandle, url: &str) -> Result<(), String> {
    let source = focused_window(app);
    let label = open_site_window(app, "ce-automator", url)?;
    if let (Some(source_window), Some(created)) = (app.get_window(&source), app.get_window(&label))
        && let Ok(position) = source_window.outer_position()
    {
        let _ = created.set_position(PhysicalPosition::new(position.x + 48, position.y + 48));
    }
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    #[cfg(debug_assertions)]
    crate::debug::performance::mark("show_main");
    if let Some(window) = app.get_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    send_command(app, WINDOW, "focus-address");
}

pub fn recent_tabs(app: &AppHandle) -> Vec<(u32, String)> {
    snapshot(app)
        .tabs
        .into_iter()
        .filter(|tab| tab.url.starts_with("http://") || tab.url.starts_with("https://"))
        .take(8)
        .map(|tab| {
            let title = if tab.title.is_empty() {
                tab.url
            } else {
                tab.title
            };
            (tab.id, title)
        })
        .collect()
}

pub fn create_browser_window(app: &AppHandle, label: &str) -> Result<(), String> {
    let ui = with_state(app, |state| {
        state.chrome(label).map(|chrome| chrome.ui.clone())
    })
    .ok_or("The browser window is missing.")?;
    // Mica and Acrylic only show through a window created transparent.
    let backdrop = crate::backdrop::wanted(app).is_some();
    let hidden = cfg!(debug_assertions)
        && std::env::var("CE_AUTOMATOR_DEV_HIDDEN").as_deref() == Ok("1");
    let saved = (!hidden && label == WINDOW)
        .then(|| crate::placement::saved(app))
        .flatten();
    let restoring = saved.is_some();
    let mut builder = WindowBuilder::new(app, label)
        .title(crate::profiles::window_title(app))
        .inner_size(1280.0, 840.0)
        .min_inner_size(640.0, 420.0)
        .decorations(false)
        .shadow(true)
        .transparent(backdrop);
    if hidden {
        builder = builder.visible(false).focused(false);
    } else if restoring {
        builder = builder.visible(false);
    }
    let window = builder.build().map_err(|error| error.to_string())?;
    crate::profiles::apply_window_icon(app, &window);
    if let Some(saved) = saved {
        crate::placement::apply(app, &window, saved);
    }
    let size = window.inner_size().map_err(|error| error.to_string())?;
    if backdrop {
        crate::backdrop::note_transparent(label);
    }
    let (r, g, b) = settings::page_surface(app);
    let background = if backdrop {
        Color(0, 0, 0, 0)
    } else {
        Color(r, g, b, 255)
    };
    let _ = window.set_background_color(Some(background));
    let ui_app = app.clone();
    let host = label.to_string();
    let ui_view = window
        .add_child(
            base_builder(app, &ui, WebviewUrl::App("index.html".into()))
                .disable_drag_drop_handler()
                .background_color(background)
                .initialization_script(page_background_script(app))
                .on_new_window(move |url, features| {
                    blank_tab(&ui_app, Some(host.clone()), None, url, features)
                }),
            LogicalPosition::new(0.0, 0.0),
            size,
        )
        .map_err(|error| error.to_string())?;
    webview2::hold_app_page(&ui_view, paths::app_origin(app).as_str());
    webview2::attach_ui_hooks(app, &ui_view, label);
    if backdrop {
        crate::backdrop::apply_all(app);
    }
    crate::popup::ensure_pool(app, label);
    if hidden {
        return Ok(());
    }
    if restoring {
        let _ = window.show();
    }
    let _ = window.set_focus();
    Ok(())
}

fn allocate_window(app: &AppHandle) -> String {
    with_state(app, |state| {
        state.next_window += 1;
        let number = state.next_window;
        // `main-*` is listed in capabilities/default.json. A different prefix cannot drag or invoke.
        let label = format!("main-{number}");
        let ui = format!("ui-{number}");
        state.windows.push(WindowChrome::new(&label, &ui));
        label
    })
}

/// One tab's place in a strip, in screen CSS pixels along the strip axis.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabStripSlot {
    pub index: usize,
    pub start: f64,
    pub end: f64,
}

/// Where a window's tab strip is on screen, so a dragged tab can land on it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabStripLayout {
    /// `x` across the top strip, `y` down the sidebar.
    pub axis: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub slots: Vec<TabStripSlot>,
}

fn strip_layouts() -> &'static Mutex<HashMap<String, TabStripLayout>> {
    static LAYOUTS: OnceLock<Mutex<HashMap<String, TabStripLayout>>> = OnceLock::new();
    LAYOUTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn report_tab_strip(window: &str, mut layout: TabStripLayout) {
    layout.slots.sort_by(|left, right| {
        left.start
            .partial_cmp(&right.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Ok(mut layouts) = strip_layouts().lock() {
        layouts.insert(window.to_string(), layout);
    }
}

pub fn forget_tab_strip(window: &str) {
    if let Ok(mut layouts) = strip_layouts().lock() {
        layouts.remove(window);
    }
}

/// Strip index under a screen point, or `None` when the point misses the strip.
fn strip_index(layout: &TabStripLayout, x: f64, y: f64) -> Option<usize> {
    let horizontal = layout.axis != "y";
    let (along, cross, origin, span, cross_origin, cross_span) = if horizontal {
        (x, y, layout.x, layout.width, layout.y, layout.height)
    } else {
        (y, x, layout.y, layout.height, layout.x, layout.width)
    };
    if along < origin
        || along > origin + span
        || cross < cross_origin
        || cross > cross_origin + cross_span
    {
        return None;
    }
    for slot in &layout.slots {
        if along < (slot.start + slot.end) / 2.0 {
            return Some(slot.index);
        }
    }
    Some(layout.slots.last().map(|slot| slot.index + 1).unwrap_or(0))
}

fn strip_at(x: f64, y: f64) -> Option<(String, usize)> {
    let layouts = strip_layouts().lock().ok()?;
    let mut best: Option<(String, usize, f64)> = None;
    for (window, layout) in layouts.iter() {
        let Some(index) = strip_index(layout, x, y) else {
            continue;
        };
        let area = (layout.width * layout.height).abs();
        match &best {
            Some((_, _, best_area)) if area >= *best_area => {}
            _ => best = Some((window.clone(), index, area)),
        }
    }
    best.map(|(window, index, _)| (window, index))
}

/// A dragged tab was released at a screen point, in CSS pixels.
/// The strip under the point takes it. Anywhere else opens a new window.
pub fn drop_tab(app: &AppHandle, id: u32, x: f64, y: f64) -> Result<(), String> {
    let source =
        with_state(app, |state| state.tab_window(id)).ok_or("That tab is no longer open.")?;
    if let Some((window, index)) = strip_at(x, y) {
        if window == source {
            return Ok(());
        }
        if app.get_window(&window).is_some() {
            return move_tab_to_window(app, id, &window, index);
        }
        forget_tab_strip(&window);
    }
    detach_tab_at(app, id, Some((x, y)))
}

/// Moves a tab into a window that is already open, at a strip index. An empty source window closes.
pub fn move_tab_to_window(
    app: &AppHandle,
    id: u32,
    target: &str,
    index: usize,
) -> Result<(), String> {
    let source =
        with_state(app, |state| state.tab_window(id)).ok_or("That tab is no longer open.")?;
    if source == target {
        move_tab(app, id, index);
        return Ok(());
    }
    if app.get_window(target).is_none() {
        return Err("That window is no longer open.".to_string());
    }
    deliver_tab(app, id, target, index, false)
}

/// Moves a tab into a new browser window. An empty source window closes.
pub fn detach_tab(app: &AppHandle, id: u32) -> Result<(), String> {
    detach_tab_at(app, id, None)
}

/// `at` is the drop point in screen CSS pixels. The new window opens under that point.
fn detach_tab_at(app: &AppHandle, id: u32, at: Option<(f64, f64)>) -> Result<(), String> {
    let source =
        with_state(app, |state| state.tab_window(id)).ok_or("That tab is no longer open.")?;
    let label = allocate_window(app);
    if let Err(error) = create_browser_window(app, &label) {
        with_state(app, |state| {
            state.windows.retain(|window| window.label != label);
        });
        return Err(error);
    }
    if let Some((x, y)) = at {
        if let Some(created) = app.get_window(&label) {
            let _ = created.set_position(LogicalPosition::new(x - 72.0, y - 18.0));
        }
    } else if let (Some(source_window), Some(created)) =
        (app.get_window(&source), app.get_window(&label))
        && let Ok(position) = source_window.outer_position()
    {
        let _ = created.set_position(PhysicalPosition::new(position.x + 48, position.y + 48));
    }
    deliver_tab(app, id, &label, 0, true)
}

fn deliver_tab(
    app: &AppHandle,
    id: u32,
    label: &str,
    index: usize,
    new_window: bool,
) -> Result<(), String> {
    let (source, alone) = with_state(app, |state| {
        let source = state.tab_window(id)?;
        let alone = state.indexes_in(&source).len() <= 1;
        Some((source, alone))
    })
    .ok_or("That tab is no longer open.")?;
    if source == label {
        move_tab(app, id, index);
        return Ok(());
    }
    crate::peek::close(app, &source);
    if !new_window {
        crate::peek::close(app, label);
    }
    let (next, drop_dock) = with_state(app, |state| {
        let next = state
            .strip_indexes(&source)
            .into_iter()
            .find(|at| state.tabs[*at].info.id != id)
            .map(|at| state.tabs[at].info.id);
        state.end_split_with(id);
        if let Some(tab) = state.tab_mut(id) {
            tab.info.window = label.to_string();
            tab.applied_bounds = None;
            tab.info.changed = false;
            tab.info.notified = false;
            tab.info.last_active = now_ms();
        }
        if state.chrome(&source).and_then(|chrome| chrome.bookmarks) == Some(id) {
            if let Some(chrome) = state.chrome_mut(&source) {
                chrome.bookmarks = None;
            }
            if let Some(chrome) = state.chrome_mut(label) {
                chrome.bookmarks = Some(id);
            }
        }
        let drop_dock = state.chrome_mut(&source).is_some_and(|chrome| {
            chrome.viewports.remove(&id);
            chrome.viewport_quiet.remove(&id);
            chrome.devtools.release(id)
        });
        state.selected.retain(|item| *item != id);
        if state.anchor == Some(id) {
            state.anchor = None;
        }
        if state.active_of(&source) == Some(id) {
            state.set_window_active(&source, next);
        }
        state.set_window_active(label, Some(id));
        state.relocate(id, index);
        (next, drop_dock)
    });
    // Closing the source window destroys webviews Tauri still owns, so the last tab is
    // rebuilt on the new window instead of reparented.
    if alone || !reparent_page(app, id, &label) {
        let saved = with_state(app, |state| {
            let tab = state.tab_mut(id)?;
            let pending = tab.pending_url.clone();
            let display = tab.info.url.clone();
            let webview = tab.webview.take();
            tab.info.loaded = false;
            tab.info.loading = false;
            tab.painted = false;
            tab.blank = false;
            tab.blank_next = false;
            Some((webview, pending, display))
        });
        if let Some((webview, pending, display)) = saved {
            retire_webview(app, webview);
            let url = pending.unwrap_or_else(|| resolve(app, &display));
            with_state(app, |state| {
                if let Some(tab) = state.tab_mut(id) {
                    tab.pending_url = Some(url);
                }
            });
        }
    }
    let source_empty = with_state(app, |state| state.indexes_in(&source).is_empty());
    if source_empty {
        forget_tab_strip(&source);
        crate::popup::forget(app, &source);
        with_state(app, |state| {
            state.windows.retain(|window| window.label != source);
        });
        if let Some(window) = app.get_window(&source) {
            let _ = window.close();
        }
    } else if let Some(next) = next {
        if drop_dock {
            close_devtools(app, &source);
        }
        ensure_webview(app, next)?;
        place_pages(app, &source, false);
        layout(app, &source);
        if !drop_dock {
            apply_device_chrome(app, &source);
        }
    } else {
        if drop_dock {
            close_devtools(app, &source);
        }
        create_tab_on(app, &source, None, false, None)?;
    }
    ensure_webview(app, id)?;
    place_pages(app, &label, true);
    layout(app, &label);
    apply_device_chrome(app, &label);
    if with_state(app, |state| state.chrome(&source).is_some()) {
        let _ = ensure_bookmarks_host(app, &source);
    }
    let _ = ensure_bookmarks_host(app, label);
    if !new_window && let Some(window) = app.get_window(label) {
        let _ = window.set_focus();
    }
    emit_tabs(app);
    Ok(())
}

fn reparent_page(app: &AppHandle, id: u32, window_label: &str) -> bool {
    let Some(webview) = page_view(app, id) else {
        return true;
    };
    let Some(window) = app.get_window(window_label) else {
        return false;
    };
    // Move wry's child container. SetParentWindow on the controller pulls the page out of
    // that container and stretches it over the whole window, which hides the title buttons.
    webview.reparent(&window).is_ok()
}

/// Drops a window's tabs while it is closing. The last window keeps them for the session save.
pub fn discard_window(app: &AppHandle, label: &str) {
    if !browser_labels(app).iter().any(|item| item == label) {
        return;
    }
    with_state(app, |state| {
        if let Some(chrome) = state.chrome_mut(label) {
            chrome.discarding = true;
        }
    });
    crate::peek::dismiss(app, label);
    crate::backdrop::forget(label);
    let ids = with_state(app, |state| {
        state
            .indexes_in(label)
            .into_iter()
            .map(|index| state.tabs[index].info.id)
            .collect::<Vec<_>>()
    });
    let _ = close_many(app, &ids, "batch", None);
    forget_tab_strip(label);
    crate::popup::forget(app, label);
    crate::undo::close_window(app, label);
    with_state(app, |state| {
        state.windows.retain(|window| window.label != label);
    });
    emit_tabs(app);
}

fn update(app: &AppHandle, id: u32, change: impl FnOnce(&mut Tab)) {
    let found = with_state(app, |state| match state.tab_mut(id) {
        Some(tab) => {
            change(tab);
            true
        }
        None => false,
    });
    if found {
        emit_tabs(app);
    }
}

pub fn update_history(app: &AppHandle, id: u32, back: bool, forward: bool) {
    update(app, id, |tab| {
        tab.info.can_go_back = back;
        tab.info.can_go_forward = forward;
    });
}

/// Keeps a device frame inside the page area and centers it.
pub fn fit_device(page_w: u32, page_h: u32, want_w: u32, want_h: u32) -> (u32, u32, u32, u32) {
    let page_w = page_w.max(1);
    let page_h = page_h.max(1);
    let width = want_w.min(page_w).max(1);
    let height = want_h.min(page_h).max(1);
    let x = page_w.saturating_sub(width) / 2;
    let y = page_h.saturating_sub(height) / 2;
    (x, y, width, height)
}

/// Height of the device bar drawn above the page, in CSS pixels. The page view starts below it.
const VIEWPORT_BAR: f64 = 36.0;
/// Empty CSS pixels kept around a sized page so the resize handles sit outside the webview.
const VIEWPORT_GUTTER: f64 = 12.0;
const VIEWPORT_MIN: u32 = 200;
const VIEWPORT_MAX: u32 = 3840;

fn clamp_viewport(width: u32, height: u32) -> Option<(u32, u32)> {
    if width < VIEWPORT_MIN || height < VIEWPORT_MIN {
        return None;
    }
    Some((width.min(VIEWPORT_MAX), height.min(VIEWPORT_MAX)))
}

/// Screen corner radius in CSS pixels. Phones use the iPhone 16 display radius.
/// Tablets use the iPad radius. A desktop size stays square.
fn display_corner_radius(platform: &str, css_w: u32, css_h: u32) -> f64 {
    if platform == "desktop" || css_w == 0 || css_h == 0 {
        return 0.0;
    }
    if css_w.min(css_h) < 700 { 55.0 } else { 18.0 }
}

/// Clips the page view to the device's screen radius, or restores square corners.
fn clip_page_corners(
    app: &AppHandle,
    window: &str,
    webview: &tauri::Webview,
    viewport: Option<(u32, u32)>,
    platform: &str,
    device_frame: bool,
    shown_w: u32,
    shown_h: u32,
) {
    let Some(main) = app.get_window(window).and_then(|window| window.hwnd().ok()) else {
        return;
    };
    let main = main.0 as isize;
    let radius = viewport
        .filter(|_| device_frame)
        .map(|(css_w, css_h)| {
            let css = display_corner_radius(platform, css_w, css_h);
            if css <= 0.0 || css_w == 0 {
                return 0.0;
            }
            css * f64::from(shown_w) / f64::from(css_w)
        })
        .unwrap_or(0.0)
        .round();
    let limit = f64::from(shown_w.min(shown_h)) / 2.0 - 1.0;
    if radius >= 1.0 && limit >= 1.0 {
        webview2::round_popup(
            webview,
            main,
            f64::from(shown_w),
            f64::from(shown_h),
            radius.min(limit),
            false,
        );
    } else {
        webview2::square_popup(webview, main);
    }
}

/// Centers a CSS viewport in the page column, under the device bar.
/// Leaves a gutter on every side so the resize handles are not covered by the webview.
fn viewport_frame(
    viewport: Option<(u32, u32)>,
    page_w: u32,
    page_h: u32,
    scale: f64,
    bar_css: f64,
) -> Option<(i32, i32, u32, u32)> {
    let (css_w, css_h) = viewport?;
    let bar = (bar_css.max(0.0) * scale).round() as u32;
    let gutter = (VIEWPORT_GUTTER * scale).round() as u32;
    let avail_w = page_w.saturating_sub(gutter.saturating_mul(2)).max(1);
    let avail_h = page_h
        .saturating_sub(bar)
        .saturating_sub(gutter.saturating_mul(2))
        .max(1);
    let want_w = (f64::from(css_w) * scale).round().max(1.0) as u32;
    let want_h = (f64::from(css_h) * scale).round().max(1.0) as u32;
    let (x, y, width, height) = fit_device(avail_w, avail_h, want_w, want_h);
    Some((
        x as i32 + gutter as i32,
        y as i32 + bar as i32 + gutter as i32,
        width,
        height,
    ))
}

/// The device bar reports its height when the controls wrap onto another row.
pub fn set_viewport_bar(app: &AppHandle, window: &str, height: f64) {
    if !height.is_finite() {
        return;
    }
    let height = height.clamp(VIEWPORT_BAR, 240.0);
    let changed = with_state(app, |state| {
        let chrome = state.chrome_mut(window)?;
        if (chrome.viewport_bar - height).abs() < 0.5 {
            return None;
        }
        chrome.viewport_bar = height;
        Some(())
    });
    if changed.is_some() {
        layout(app, window);
    }
}

pub fn set_viewport(
    app: &AppHandle,
    window: &str,
    width: u32,
    height: u32,
    cutout: bool,
    home_bar: bool,
    installed: bool,
    keyboard: bool,
    insets: [u32; 4],
    max_insets: [u32; 4],
    cutout_style: &str,
    platform: &str,
    browser: crate::webview2::PageBrowser,
) {
    let Some(size) = clamp_viewport(width, height) else {
        clear_viewport(app, window);
        return;
    };
    let style = known_cutout_style(cutout_style);
    let platform = known_platform(platform);
    let found = with_state(app, |state| {
        let chrome = state.chrome_mut(window)?;
        let id = chrome.active?;
        if !chrome.devtools.wants(id) {
            return None;
        }
        chrome.viewport_quiet.remove(&id);
        let next = TabViewport {
            size,
            cutout,
            home: home_bar,
            installed,
            keyboard,
            insets,
            max_insets,
            style,
            platform,
            browser,
        };
        if chrome.viewports.get(&id) == Some(&next) {
            return None;
        }
        let resized = chrome.viewports.get(&id).map(|viewport| viewport.size) != Some(size);
        chrome.viewports.insert(id, next);
        Some(resized)
    });
    let Some(resized) = found else {
        return;
    };
    if resized {
        place_pages(app, window, true);
        release_viewport_emulation(app, window);
    }
    emit_tabs(app);
    apply_device_chrome(app, window);
}

pub fn clear_viewport(app: &AppHandle, window: &str) {
    let found = with_state(app, |state| {
        let chrome = state.chrome_mut(window)?;
        let id = chrome.active?;
        if !chrome.devtools.wants(id) {
            return None;
        }
        let had = chrome.viewports.contains_key(&id);
        quiet_viewport(chrome, id);
        had.then_some(())
    });
    if found.is_none() {
        return;
    }
    place_pages(app, window, true);
    emit_tabs(app);
    apply_device_chrome(app, window);
    release_viewport_emulation(app, window);
}

fn known_cutout_style(style: &str) -> String {
    match style {
        "notch" | "island" | "punch" | "none" => style.to_string(),
        _ => "none".to_string(),
    }
}

fn known_platform(platform: &str) -> String {
    match platform {
        "ios" | "android" | "desktop" => platform.to_string(),
        _ => "desktop".to_string(),
    }
}

/// Chrome drawn over a sized page. Insets are CSS pixels, top then right, bottom, left.
struct ChromeSpec {
    cutout: bool,
    home: bool,
    installed: bool,
    keyboard: bool,
    portrait: bool,
    style: String,
    platform: String,
    browser: crate::webview2::PageBrowser,
    top: u32,
    right: u32,
    bottom: u32,
    left: u32,
}

impl ChromeSpec {
    fn plain() -> Self {
        Self {
            cutout: false,
            home: false,
            installed: false,
            keyboard: false,
            portrait: true,
            style: "none".to_string(),
            platform: "desktop".to_string(),
            browser: crate::webview2::PageBrowser::none(),
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
        }
    }
}

/// Last environment applied to a page. Absent means this tab was never overridden.
#[derive(Clone, PartialEq, Eq)]
struct PageEnvironment {
    installed: bool,
    insets: [u32; 4],
    max_insets: [u32; 4],
    browser: crate::webview2::PageBrowser,
}

impl PageEnvironment {
    fn idle() -> Self {
        Self {
            installed: false,
            insets: [0; 4],
            max_insets: [0; 4],
            browser: crate::webview2::PageBrowser::none(),
        }
    }

    fn is_idle(&self) -> bool {
        !self.installed
            && self.insets == [0; 4]
            && self.max_insets == [0; 4]
            && self.browser.is_none()
    }
}

fn page_environments() -> &'static Mutex<HashMap<u32, PageEnvironment>> {
    static LAST: OnceLock<Mutex<HashMap<u32, PageEnvironment>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(HashMap::new()))
}

fn forget_page_environment(id: u32) {
    if let Ok(mut last) = page_environments().lock() {
        last.remove(&id);
    }
}

/// Applies safe-area and display-mode once per change. A normal page that was never emulated
/// is left alone. A failed call is forgotten so the next navigation tries again.
fn sync_page_environment(app: &AppHandle, id: u32, env: PageEnvironment) {
    let previous = {
        let Ok(mut last) = page_environments().lock() else {
            return;
        };
        let previous = last.get(&id).cloned();
        if previous.as_ref() == Some(&env) {
            return;
        }
        if env.is_idle() && previous.is_none() {
            return;
        }
        last.insert(id, env.clone());
        previous
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(webview) = page_view(&app, id) else {
            forget_page_environment(id);
            return;
        };
        if let Err(error) = webview2::apply_page_environment(
            &webview,
            env.installed,
            env.insets,
            env.max_insets,
            &env.browser,
        ) {
            eprintln!("viewport: {error}");
            let Ok(mut last) = page_environments().lock() else {
                return;
            };
            if last.get(&id) == Some(&env) {
                match previous {
                    Some(previous) => {
                        last.insert(id, previous);
                    }
                    None => {
                        last.remove(&id);
                    }
                }
            }
        }
    });
}

const STATUS_ICONS: &str = concat!(
    r#"<span id="ce-device-system" style="display:inline-flex;align-items:center;gap:5px;">"#,
    r#"<span id="ce-device-signal" style="display:inline-flex;align-items:flex-end;gap:1px;height:11px;">"#,
    r#"<span style="width:3px;height:4px;background:currentColor;border-radius:1px;"></span>"#,
    r#"<span style="width:3px;height:6px;background:currentColor;border-radius:1px;"></span>"#,
    r#"<span style="width:3px;height:8px;background:currentColor;border-radius:1px;"></span>"#,
    r#"<span style="width:3px;height:11px;background:currentColor;border-radius:1px;"></span>"#,
    r#"</span>"#,
    r#"<svg id="ce-device-wifi" width="15" height="11" viewBox="0 0 15 11" aria-hidden="true">"#,
    r#"<path fill="currentColor" d="M7.5 8.2a1.15 1.15 0 1 1 0 2.3 1.15 1.15 0 0 1 0-2.3z"></path>"#,
    r#"<path fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" d="M4.2 6.6a4.6 4.6 0 0 1 6.6 0"></path>"#,
    r#"<path fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" d="M2 4.3a7.6 7.6 0 0 1 11 0"></path>"#,
    r#"</svg>"#,
    r#"<span id="ce-device-battery" style="display:inline-flex;align-items:center;">"#,
    r#"<span style="width:22px;height:11px;box-sizing:border-box;border:1.5px solid currentColor;border-radius:3px;padding:1px;">"#,
    r#"<span style="display:block;width:70%;height:100%;background:currentColor;border-radius:1px;"></span>"#,
    r#"</span>"#,
    r#"<span style="width:1.5px;height:4px;margin-left:1px;background:currentColor;border-radius:0 1px 1px 0;"></span>"#,
    r#"</span></span>"#,
);

fn cutout_html(style: &str, portrait: bool, installed: bool) -> String {
    let drop = if installed { 20 } else { 0 };
    match (style, portrait) {
        ("island", true) => format!(
            concat!(
                r#"<div id="ce-device-cutout" style="position:absolute;top:{top}px;left:50%;width:min(126px,34vw);height:37px;"#,
                r#"transform:translateX(-50%);background:#000;border-radius:20px;"></div>"#,
            ),
            top = 11 + drop,
        ),
        ("island", false) => concat!(
            r#"<div id="ce-device-cutout" style="position:absolute;left:11px;top:50%;width:37px;height:min(126px,34vh);"#,
            r#"transform:translateY(-50%);background:#000;border-radius:20px;"></div>"#,
        )
        .to_string(),
        ("notch", true) => format!(
            concat!(
                r#"<div id="ce-device-cutout" style="position:absolute;top:{top}px;left:50%;width:min(156px,40vw);height:33px;"#,
                r#"transform:translateX(-50%);background:#000;border-radius:0 0 18px 18px;"></div>"#,
            ),
            top = drop,
        ),
        ("notch", false) => concat!(
            r#"<div id="ce-device-cutout" style="position:absolute;left:0;top:50%;width:33px;height:min(156px,40vh);"#,
            r#"transform:translateY(-50%);background:#000;border-radius:0 18px 18px 0;"></div>"#,
        )
        .to_string(),
        ("punch", true) => format!(
            concat!(
                r#"<div id="ce-device-cutout" style="position:absolute;top:{top}px;left:50%;width:20px;height:20px;"#,
                r#"transform:translateX(-50%);background:#000;border-radius:999px;"></div>"#,
            ),
            top = 10 + drop,
        ),
        ("punch", false) => concat!(
            r#"<div id="ce-device-cutout" style="position:absolute;left:10px;top:50%;width:20px;height:20px;"#,
            r#"transform:translateY(-50%);background:#000;border-radius:999px;"></div>"#,
        )
        .to_string(),
        _ => String::new(),
    }
}

fn home_html(style: &str) -> String {
    let width = if style == "punch" {
        "min(108px,28vw)"
    } else {
        "min(134px,36vw)"
    };
    format!(
        concat!(
            r#"<div id="ce-device-home" style="position:absolute;left:50%;bottom:8px;width:{width};height:5px;"#,
            r#"transform:translateX(-50%);border-radius:999px;background:rgba(235,235,235,0.92);"#,
            r#"box-shadow:0 0 0 0.5px rgba(0,0,0,0.45);"></div>"#,
        ),
        width = width,
    )
}

fn status_html(spec: &ChromeSpec) -> String {
    if !spec.installed || spec.top + spec.right + spec.bottom + spec.left == 0 {
        return String::new();
    }
    let height = if spec.portrait { spec.top.max(20) } else { 22 };
    let shade = height + 22;
    let pad_left = if spec.portrait { 26 } else { spec.left.max(16) };
    let pad_right = if spec.portrait {
        22
    } else {
        spec.right.max(16)
    };
    format!(
        concat!(
            r#"<div id="ce-device-status" style="position:absolute;top:0px;padding-top:20px;left:0;right:0;height:{height}px;">"#,
            r#"<div id="ce-device-status-shade" aria-hidden="true" style="position:absolute;left:0;right:0;top:0;height:{shade}px;"#,
            r#"backdrop-filter:blur(14px) saturate(1.5);-webkit-backdrop-filter:blur(14px) saturate(1.5);"#,
            r#"-webkit-mask-image:linear-gradient(to bottom,#000 0%,#000 48%,transparent 100%);"#,
            r#"mask-image:linear-gradient(to bottom,#000 0%,#000 48%,transparent 100%);"#,
            r#"background:linear-gradient(to bottom,rgba(0,0,0,.22),rgba(0,0,0,0));"#,
            r#"box-shadow:0 12px 18px -14px rgba(0,0,0,.55);"></div>"#,
            r#"<div id="ce-device-status-row" style="position:relative;z-index:1;height:100%;display:flex;align-items:center;"#,
            r#"justify-content:space-between;box-sizing:border-box;padding:0 {pad_right}px 0 {pad_left}px;"#,
            r#"color:#fff;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;font-size:15px;"#,
            r#"font-weight:600;line-height:1;letter-spacing:-0.02em;"#,
            r#"text-shadow:0 1px 1px rgba(0,0,0,.85),0 0 2px rgba(0,0,0,.9);">"#,
            r#"<span id="ce-device-time">9:41</span>{icons}</div></div>"#,
        ),
        height = height,
        shade = shade,
        pad_right = pad_right,
        pad_left = pad_left,
        icons = STATUS_ICONS,
    )
}

/// Overlay for the sized page. Empty when the page should look like a normal browser window.
fn chrome_markup(spec: &ChromeSpec) -> String {
    let status = status_html(spec);
    let cutout = if spec.cutout {
        cutout_html(&spec.style, spec.portrait, spec.installed)
    } else {
        String::new()
    };
    let home = if spec.home {
        home_html(&spec.style)
    } else {
        String::new()
    };
    if status.is_empty() && cutout.is_empty() && home.is_empty() {
        String::new()
    } else {
        format!("{status}{cutout}{home}")
    }
}

/// iOS keyboard that types into the focused field. Runs inside the device-chrome script.
fn ios_keyboard_js() -> &'static str {
    r##"
  window.__ceKeyboard = !!keyboard;
  if (window.__ceKeyboard && !state.keypad) state.keypad = (function () {
    var ALPHA = [
      ["q","w","e","r","t","y","u","i","o","p"],
      ["a","s","d","f","g","h","j","k","l"],
      ["shift","z","x","c","v","b","n","m","back"],
      ["123","space","return"]
    ];
    var NUMBER = [
      ["1","2","3","4","5","6","7","8","9","0"],
      ["-","/",":",";","(",")","$","&","@","\""],
      ["#+=",".",",","?","!","'","back"],
      ["ABC","space","return"]
    ];
    var SYMBOL = [
      ["[","]","{","}","#","%","^","*","+","="],
      ["_","\\","|","~","<",">","€","£","¥","•"],
      ["123",".",",","?","!","'","back"],
      ["ABC","space","return"]
    ];
    var PAD = [["1","2","3"],["4","5","6"],["7","8","9"],["return",".","0","back"]];
    var TEL = [["1","2","3"],["4","5","6"],["7","8","9"],["*","0","#"],["back","space","return"]];
    var layout = "alpha";
    var shift = false;
    var caps = false;
    var field = null;
    var hold = 0;
    var repeat = 0;
    var savedPad = null;
    var savedBodyPad = null;
    var savedBodyTransform = null;
    if (window.__ceVvOpen == null) {
      window.__ceVvOpen = false;
      window.__ceVvInset = 0;
    }
    if (!window.__ceVvPatched && window.VisualViewport) {
      window.__ceVvPatched = true;
      var vvProto = window.VisualViewport.prototype;
      function patchVv(name, compute) {
        var desc = Object.getOwnPropertyDescriptor(vvProto, name);
        if (!desc || !desc.get) return;
        var nativeGet = desc.get;
        Object.defineProperty(vvProto, name, {
          configurable: true,
          get: function () {
            var real = nativeGet.call(this);
            if (!window.__ceVvOpen) return real;
            return compute(real);
          }
        });
      }
      patchVv("height", function () { return Math.max(0, window.innerHeight - window.__ceVvInset); });
    }
    var root = document.getElementById("ce-ios-keyboard");
    if (!root) {
      root = document.createElement("div");
      root.id = "ce-ios-keyboard";
      root.setAttribute("aria-hidden", "true");
      (document.documentElement || document.body).appendChild(root);
    }
    root.style.display = "none";
    function palette() {
      var dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
      return dark
        ? { bg: "#2c2c2e", key: "#636366", special: "#48484a", text: "#fff", line: "rgba(255,255,255,.12)", pill: "rgba(255,255,255,.08)", ret: "#0a84ff" }
        : { bg: "#d1d4db", key: "#fcfcfd", special: "#adb3bd", text: "#111", line: "rgba(0,0,0,.12)", pill: "rgba(255,255,255,.55)", ret: "#007aff" };
    }
    function metrics() {
      var landscape = window.innerWidth > window.innerHeight;
      var avail = Math.max(150, Math.round(window.innerHeight * (landscape ? 0.42 : 0.46)));
      var suggest = landscape ? 0 : 38;
      var chin = landscape ? 8 : 28;
      var key = Math.max(28, Math.min(landscape ? 34 : 46, Math.floor((avail - suggest - chin - 36) / 4)));
      return { landscape: landscape, key: key, chin: chin, suggest: suggest };
    }
    function editable(el) {
      if (!el || el.nodeType !== 1) return false;
      if (el.closest && el.closest("#ce-ios-keyboard")) return false;
      if (el.isContentEditable) return true;
      if (el.readOnly || el.disabled) return false;
      if (el.tagName === "TEXTAREA") return true;
      if (el.tagName !== "INPUT") return false;
      var type = (el.type || "text").toLowerCase();
      return ["text","search","email","url","tel","password","number",""].indexOf(type) !== -1;
    }
    function kindFor(el) {
      var type = el && el.type ? String(el.type).toLowerCase() : "";
      if (type === "tel") return "tel";
      if (type === "number") return "pad";
      return "alpha";
    }
    function rowsFor() {
      if (layout === "number") return NUMBER;
      if (layout === "symbol") return SYMBOL;
      if (layout === "pad") return PAD;
      if (layout === "tel") return TEL;
      return ALPHA;
    }
    function returnLabel() {
      var hint = field && field.getAttribute ? (field.getAttribute("enterkeyhint") || "") : "";
      var type = field && field.type ? String(field.type).toLowerCase() : "";
      if (hint === "search" || type === "search") return "search";
      if (hint === "go" || type === "url" || type === "email") return "go";
      if (hint === "send") return "send";
      if (hint === "done" || layout === "pad" || layout === "tel") return "done";
      if (hint === "next") return "next";
      return "return";
    }
    function shown(id) {
      if (id.length === 1 && (shift || caps) && id >= "a" && id <= "z") return id.toUpperCase();
      if (id === "shift") return caps ? "⇪" : "⇧";
      if (id === "back") return "⌫";
      if (id === "space") return "";
      if (id === "return") return returnLabel();
      return id;
    }
    function special(id) {
      return id === "shift" || id === "back" || id === "123" || id === "ABC" || id === "#+=" || id === "space" || id === "return";
    }
    function flexOf(id) {
      if (id === "space") return "4";
      if (id === "return" || id === "123" || id === "ABC" || id === "#+=") return "1.6";
      if (id === "shift" || id === "back") return "1.35";
      return "1";
    }
    function paint() {
      var colors = palette();
      var size = metrics();
      root.textContent = "";
      root.style.cssText = "position:fixed;left:0;right:0;bottom:0;z-index:2147483647;box-sizing:border-box;display:block;padding:" + (size.suggest ? "0" : "6px") + " 3px " + size.chin + "px;background:" + colors.bg + ";color:" + colors.text + ";font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;user-select:none;-webkit-user-select:none;touch-action:none;";
      if (size.suggest) {
        var bar = document.createElement("div");
        bar.id = "ce-ios-keyboard-suggest";
        bar.style.cssText = "display:flex;gap:8px;align-items:center;height:" + size.suggest + "px;padding:0 8px;border-bottom:1px solid " + colors.line + ";";
        for (var s = 0; s < 3; s++) {
          var pill = document.createElement("div");
          pill.id = "ce-ios-keyboard-suggest-" + s;
          pill.style.cssText = "flex:1;height:26px;border-radius:6px;background:" + colors.pill + ";";
          bar.appendChild(pill);
        }
        root.appendChild(bar);
      }
      var rows = rowsFor();
      for (var r = 0; r < rows.length; r++) {
        var row = document.createElement("div");
        row.id = "ce-ios-keyboard-row-" + r;
        var inset = layout === "alpha" && r === 1;
        row.style.cssText = "display:flex;gap:6px;margin-top:" + (r === 0 && size.suggest ? "8px" : "8px") + ";padding:0 " + (inset ? "16px" : "0") + ";";
        var keys = rows[r];
        for (var k = 0; k < keys.length; k++) {
          var id = keys[k];
          var key = document.createElement("div");
          key.id = "ce-ios-key-" + encodeURIComponent(id);
          key.setAttribute("data-key", id);
          key.setAttribute("role", "button");
          var wide = special(id);
          var bg = id === "return" ? colors.ret : wide ? colors.special : colors.key;
          var fg = id === "return" ? "#fff" : colors.text;
          var weight = id === "return" || id.length > 1 ? "500" : "400";
          var font = id.length > 1 ? "16px" : "22px";
          key.style.cssText = "flex:" + flexOf(id) + ";height:" + size.key + "px;border-radius:5px;background:" + bg + ";color:" + fg + ";display:flex;align-items:center;justify-content:center;font-size:" + font + ";font-weight:" + weight + ";box-shadow:0 1px 0 rgba(0,0,0,.35);";
          key.textContent = shown(id);
          row.appendChild(key);
        }
        root.appendChild(row);
      }
    }
    function fireViewport() {
      var vv = window.visualViewport;
      if (!vv) return;
      try { vv.dispatchEvent(new Event("resize")); } catch (e) {}
      try { vv.dispatchEvent(new Event("scroll")); } catch (e) {}
    }
    function keyboardTop() {
      return window.innerHeight - root.offsetHeight;
    }
    function scrollField(el) {
      var gap = 12;
      var parent = el.parentElement;
      var hops = 0;
      while (parent && hops < 16) {
        hops += 1;
        var scroller = null;
        if (parent === document.body || parent === document.documentElement) {
          scroller = document.scrollingElement || document.documentElement;
        } else {
          var oy = getComputedStyle(parent).overflowY;
          if ((oy === "auto" || oy === "scroll" || oy === "overlay") && parent.scrollHeight > parent.clientHeight + 2) scroller = parent;
        }
        if (scroller) {
          var rect = el.getBoundingClientRect();
          var bounds = scroller.getBoundingClientRect();
          var visibleBottom = Math.min(bounds.bottom, keyboardTop() - gap);
          var delta = rect.bottom - visibleBottom;
          if (delta > 1) scroller.scrollTop += delta;
          var visibleTop = Math.max(bounds.top, 0);
          if (rect.top < visibleTop + gap) scroller.scrollTop -= (visibleTop + gap) - rect.top;
          if (scroller === document.scrollingElement || scroller === document.documentElement || scroller === document.body) break;
        }
        parent = parent.parentElement;
      }
    }
    function openInset() {
      var inset = root.offsetHeight;
      if (!document.body || inset < 20) return;
      if (savedBodyPad == null) savedBodyPad = document.body.style.paddingBottom || "";
      document.body.style.paddingBottom = savedBodyPad ? "calc(" + savedBodyPad + " + " + inset + "px)" : inset + "px";
      if (savedPad == null) savedPad = document.documentElement.style.scrollPaddingBottom || "";
      document.documentElement.style.scrollPaddingBottom = inset + "px";
      window.__ceVvOpen = true;
      window.__ceVvInset = inset;
    }
    function alignField() {
      var el = field;
      var inset = root.offsetHeight;
      if (!el || !document.body || inset < 20) return;
      if (savedBodyTransform != null) document.body.style.transform = savedBodyTransform;
      scrollField(el);
      var overlap = Math.ceil(el.getBoundingClientRect().bottom - (keyboardTop() - 12));
      if (overlap > 1) {
        if (savedBodyTransform == null) savedBodyTransform = document.body.style.transform || "";
        var base = savedBodyTransform;
        document.body.style.transform = base ? base + " translateY(-" + overlap + "px)" : "translateY(-" + overlap + "px)";
      } else if (savedBodyTransform != null) {
        document.body.style.transform = savedBodyTransform;
        savedBodyTransform = null;
      }
      fireViewport();
    }
    function closeInset() {
      if (document.body) {
        if (savedBodyPad != null) {
          document.body.style.paddingBottom = savedBodyPad;
          savedBodyPad = null;
        }
        if (savedBodyTransform != null) {
          document.body.style.transform = savedBodyTransform;
          savedBodyTransform = null;
        }
      }
      if (savedPad != null) {
        document.documentElement.style.scrollPaddingBottom = savedPad;
        savedPad = null;
      }
      window.__ceVvOpen = false;
      window.__ceVvInset = 0;
      fireViewport();
    }
    function setNativeValue(el, value) {
      var proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      var desc = Object.getOwnPropertyDescriptor(proto, "value");
      if (desc && desc.set) desc.set.call(el, value);
      else el.value = value;
    }
    function focusField() {
      if (field && document.activeElement !== field) {
        try { field.focus(); } catch (e) {}
      }
      return field && editable(field) ? field : editable(document.activeElement) ? document.activeElement : null;
    }
    function insert(text) {
      var el = focusField();
      if (!el) return;
      var ok = false;
      try { ok = document.execCommand("insertText", false, text); } catch (e) {}
      if (!ok && typeof el.selectionStart === "number") {
        var start = el.selectionStart;
        var end = el.selectionEnd;
        setNativeValue(el, el.value.slice(0, start) + text + el.value.slice(end));
        el.selectionStart = el.selectionEnd = start + text.length;
        el.dispatchEvent(new InputEvent("input", { bubbles: true, cancelable: true, inputType: "insertText", data: text }));
      }
      alignField();
    }
    function removeChar() {
      var el = focusField();
      if (!el) return;
      if (typeof el.selectionStart === "number") {
        var start = el.selectionStart;
        var end = el.selectionEnd;
        if (start === end && start > 0) start -= 1;
        if (start === end) return;
        setNativeValue(el, el.value.slice(0, start) + el.value.slice(end));
        el.selectionStart = el.selectionEnd = start;
        el.dispatchEvent(new InputEvent("input", { bubbles: true, cancelable: true, inputType: "deleteContentBackward" }));
        return;
      }
      try { document.execCommand("delete"); } catch (e) {}
    }
    function pressReturn() {
      var el = focusField();
      if (!el) return;
      if (el.tagName === "TEXTAREA" || el.isContentEditable) {
        insert("\n");
        return;
      }
      var event = new KeyboardEvent("keydown", { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true });
      el.dispatchEvent(event);
      if (event.defaultPrevented) return;
      if (el.form && typeof el.form.requestSubmit === "function") {
        try { el.form.requestSubmit(); return; } catch (e) {}
      }
      el.blur();
    }
    function press(id) {
      if (id === "shift") {
        if (shift && !caps) { caps = true; shift = false; }
        else if (caps) { caps = false; shift = false; }
        else shift = true;
        paint();
        return;
      }
      if (id === "back") { removeChar(); return; }
      if (id === "space") { insert(" "); return; }
      if (id === "return") { pressReturn(); return; }
      if (id === "123") { layout = "number"; paint(); return; }
      if (id === "ABC") { layout = "alpha"; paint(); return; }
      if (id === "#+=") { layout = "symbol"; paint(); return; }
      var text = id.length === 1 && (shift || caps) && id >= "a" && id <= "z" ? id.toUpperCase() : id;
      insert(text);
      if (shift && !caps) { shift = false; paint(); }
    }
    function stopHold() {
      if (hold) clearTimeout(hold);
      if (repeat) clearInterval(repeat);
      hold = 0;
      repeat = 0;
    }
    root.addEventListener("pointerdown", function (event) {
      var key = event.target && event.target.closest ? event.target.closest("[data-key]") : null;
      if (!key) return;
      event.preventDefault();
      event.stopPropagation();
      var id = key.getAttribute("data-key");
      press(id);
      if (id === "back") {
        stopHold();
        hold = setTimeout(function () {
          repeat = setInterval(removeChar, 45);
        }, 350);
      }
    });
    root.addEventListener("contextmenu", function (event) { event.preventDefault(); });
    window.addEventListener("pointerup", stopHold, true);
    window.addEventListener("pointercancel", stopHold, true);
    document.addEventListener("pointerdown", function (event) {
      var node = event.target;
      if (node && node.closest && node.closest("#ce-ios-keyboard")) event.preventDefault();
    }, true);
    document.addEventListener("focusin", function (event) {
      if (!window.__ceKeyboard) return;
      var el = event.composedPath ? event.composedPath()[0] : event.target;
      if (editable(el)) show(el);
    }, true);
    document.addEventListener("focusout", function () {
      if (!window.__ceKeyboard) return;
      setTimeout(function () {
        if (!editable(document.activeElement)) hide();
      }, 0);
    }, true);
    window.addEventListener("resize", function () {
      if (root.style.display === "none") return;
      paint();
      openInset();
      fireViewport();
      alignField();
    });
    function show(el) {
      field = el;
      var next = kindFor(el);
      if (layout === "alpha" || layout === "pad" || layout === "tel" || next !== "alpha") layout = next;
      paint();
      openInset();
      fireViewport();
      alignField();
    }
    function hide() {
      root.style.display = "none";
      field = null;
      closeInset();
      stopHold();
    }
    return {
      sync: function () {
        if (!window.__ceKeyboard) { hide(); return; }
        if (editable(document.activeElement)) show(document.activeElement);
        else hide();
      }
    };
  })();
  if (state.keypad) state.keypad.sync();
"##
}

fn browser_json(browser: &crate::webview2::PageBrowser) -> String {
    if browser.is_none() {
        return "null".to_string();
    }
    serde_json::json!({
        "userAgent": browser.user_agent,
        "navigatorPlatform": browser.navigator_platform,
        "maxTouchPoints": browser.max_touch_points,
        "clientPlatform": browser.client_platform,
        "clientPlatformVersion": browser.client_platform_version,
        "model": browser.model,
    })
    .to_string()
}

fn device_chrome_script(spec: &ChromeSpec) -> String {
    let html = serde_json::to_string(&chrome_markup(spec)).unwrap_or_else(|_| "\"\"".to_string());
    let ios = spec.installed && spec.platform == "ios";
    let installed = spec.installed;
    let browser = browser_json(&spec.browser);
    format!(
        r#"(function(html, ios, installed, keyboard, browser) {{
  try {{
    var challenge = String(location.href || "").toLowerCase();
    if (challenge.indexOf("_____tmd_____") !== -1 || challenge.indexOf("x5secdata=") !== -1 || challenge.indexOf("x5step=") !== -1 || challenge.indexOf("secaptcha") !== -1 || challenge.indexOf("nocaptcha") !== -1) return;
  }} catch (e) {{}}
  var root = document.getElementById("ce-device-chrome");
  if (!html) {{
    if (root) root.remove();
  }} else {{
    if (!root) {{
      root = document.createElement("div");
      root.id = "ce-device-chrome";
      root.setAttribute("aria-hidden", "true");
      var parent = document.documentElement || document.body;
      if (parent) parent.appendChild(root);
    }}
    if (root) {{
      root.setAttribute("style", "position:fixed;inset:0;z-index:2147483646;pointer-events:none;user-select:none;");
      root.innerHTML = html;
    }}
  }}
  try {{
    if (ios) {{
      Object.defineProperty(Navigator.prototype, "standalone", {{ configurable: true, get: function() {{ return true; }} }});
    }} else if (Object.prototype.hasOwnProperty.call(Navigator.prototype, "standalone")) {{
      delete Navigator.prototype.standalone;
    }}
  }} catch (e) {{}}
  var state = window.__ceDisplayMode || (window.__ceDisplayMode = {{ rules: [], sheets: [], queries: [] }});
  window.__ceAutomator = browser && browser.userAgent ? browser : null;
  (function () {{
    var proto = Navigator.prototype;
    var names = ["userAgent", "platform", "maxTouchPoints", "userAgentData"];
    function remember(name) {{
      var key = "native" + name;
      if (state[key] === undefined) {{
        try {{ state[key] = Object.getOwnPropertyDescriptor(proto, name) || null; }}
        catch (e) {{ state[key] = null; }}
      }}
    }}
    function restore(name) {{
      var desc = state["native" + name];
      if (!desc) return;
      try {{ Object.defineProperty(proto, name, desc); }} catch (e) {{}}
    }}
    function override(name, get) {{
      remember(name);
      try {{ Object.defineProperty(proto, name, {{ configurable: true, get: get }}); }} catch (e) {{}}
    }}
    if (!window.__ceAutomator) {{
      for (var n = 0; n < names.length; n++) restore(names[n]);
      return;
    }}
    override("userAgent", function () {{ return window.__ceAutomator.userAgent; }});
    override("platform", function () {{ return window.__ceAutomator.navigatorPlatform; }});
    override("maxTouchPoints", function () {{ return window.__ceAutomator.maxTouchPoints | 0; }});
    if (window.__ceAutomator.clientPlatform === "iOS") {{
      remember("userAgentData");
      try {{ delete proto.userAgentData; }} catch (e) {{}}
    }} else if (window.__ceAutomator.clientPlatform) {{
      override("userAgentData", function () {{
        var hints = window.__ceAutomator;
        var brands = [{{ brand: "Chromium", version: "131" }}, {{ brand: "Google Chrome", version: "131" }}];
        return {{
          brands: brands,
          mobile: true,
          platform: hints.clientPlatform,
          toJSON: function () {{ return {{ brands: brands, mobile: true, platform: hints.clientPlatform }}; }},
          getHighEntropyValues: function () {{
            return Promise.resolve({{
              brands: brands,
              mobile: true,
              platform: hints.clientPlatform,
              platformVersion: hints.clientPlatformVersion || "",
              architecture: "",
              model: hints.model || "",
              uaFullVersion: "131.0.0.0",
              fullVersionList: [
                {{ brand: "Chromium", version: "131.0.0.0" }},
                {{ brand: "Google Chrome", version: "131.0.0.0" }}
              ]
            }});
          }}
        }};
      }});
    }}
  }})();
  window.__ceInstalled = installed;
  function rewriteRule(css) {{
    if (!css || css.indexOf("display-mode") === -1) return null;
    var next = String(css)
      .replace(/\(display-mode:\s*standalone\)/gi, "(min-width:0px)")
      .replace(/\(display-mode:\s*browser\)/gi, "(max-width:0px)")
      .replace(/\(display-mode:\s*minimal-ui\)/gi, "(max-width:0px)")
      .replace(/\(display-mode:\s*fullscreen\)/gi, "(max-width:0px)")
      .replace(/\(display-mode:\s*window-controls-overlay\)/gi, "(max-width:0px)")
      .replace(/\(display-mode:\s*borderless\)/gi, "(max-width:0px)")
      .replace(/\(display-mode:\s*tabbed\)/gi, "(max-width:0px)");
    return next === css ? null : next;
  }}
  function restore() {{
    var sheets = state.sheets.splice(0);
    for (var i = sheets.length - 1; i >= 0; i--) {{
      try {{ sheets[i].sheet.replaceSync(sheets[i].text); }} catch (e) {{}}
    }}
    var rules = state.rules.splice(0);
    for (var j = rules.length - 1; j >= 0; j--) {{
      var item = rules[j];
      try {{
        item.parent.deleteRule(item.index);
        item.parent.insertRule(item.css, item.index);
      }} catch (e) {{}}
    }}
  }}
  function process(parent) {{
    var rules;
    try {{ rules = parent.cssRules; }} catch (e) {{ return; }}
    if (!rules) return;
    for (var i = rules.length - 1; i >= 0; i--) {{
      var rule = rules[i];
      if (rule.type === 3 && rule.styleSheet) {{
        process(rule.styleSheet);
        continue;
      }}
      if (rule.type === 4 && rule.cssText.indexOf("display-mode") !== -1) {{
        var next = rewriteRule(rule.cssText);
        if (!next) continue;
        var saved = rule.cssText;
        try {{
          parent.deleteRule(i);
          parent.insertRule(next, i);
          state.rules.push({{ parent: parent, index: i, css: saved }});
        }} catch (e) {{
          try {{ parent.insertRule(saved, i); }} catch (e2) {{}}
        }}
      }} else if (rule.cssRules && rule.cssRules.length) {{
        process(rule);
      }}
    }}
  }}
  function scanRoot(rootNode) {{
    if (!rootNode) return;
    var sheets = rootNode.styleSheets;
    if (sheets) {{
      for (var i = 0; i < sheets.length; i++) process(sheets[i]);
    }}
    var adopted = rootNode.adoptedStyleSheets;
    if (adopted) {{
      for (var j = 0; j < adopted.length; j++) process(adopted[j]);
    }}
    if (!rootNode.querySelectorAll) return;
    var nodes = rootNode.querySelectorAll("*");
    for (var k = 0; k < nodes.length; k++) {{
      if (nodes[k].shadowRoot) scanRoot(nodes[k].shadowRoot);
    }}
  }}
  if (!state.mediaReady) {{
    try {{
    var nativeMatchMedia = window.matchMedia;
    var realMatch = nativeMatchMedia.bind(window);
    var nativeMatchesGet = null;
    var nativeMatchesDesc = null;
    try {{
      nativeMatchesDesc = Object.getOwnPropertyDescriptor(MediaQueryList.prototype, "matches");
      nativeMatchesGet = nativeMatchesDesc && nativeMatchesDesc.get;
    }} catch (e) {{}}
    function ceReadMatches(list) {{
      if (nativeMatchesGet) return nativeMatchesGet.call(list);
      return list.matches;
    }}
    function ceSplitComma(input) {{
      var parts = [];
      var depth = 0;
      var start = 0;
      for (var i = 0; i < input.length; i++) {{
        var ch = input.charAt(i);
        if (ch === "(") depth++;
        else if (ch === ")") depth = Math.max(0, depth - 1);
        else if (ch === "," && depth === 0) {{
          parts.push(input.slice(start, i));
          start = i + 1;
        }}
      }}
      parts.push(input.slice(start));
      return parts;
    }}
    function ceKeywordAt(input, index, keyword) {{
      if (input.substr(index, keyword.length).toLowerCase() !== keyword) return false;
      var before = index === 0 ? " " : input.charAt(index - 1);
      var after = input.charAt(index + keyword.length) || " ";
      return /\s/.test(before) && /\s/.test(after);
    }}
    function ceSplitKeyword(input, keyword) {{
      var parts = [];
      var depth = 0;
      var start = 0;
      for (var i = 0; i < input.length; i++) {{
        var ch = input.charAt(i);
        if (ch === "(") depth++;
        else if (ch === ")") depth = Math.max(0, depth - 1);
        else if (depth === 0 && ceKeywordAt(input, i, keyword)) {{
          parts.push(input.slice(start, i));
          i += keyword.length;
          while (input.charAt(i) === " ") i++;
          start = i;
          i--;
        }}
      }}
      parts.push(input.slice(start));
      return parts;
    }}
    function ceTouch() {{
      return !!(window.__ceAutomator && window.__ceAutomator.maxTouchPoints > 0);
    }}
    function ceCondition(cond) {{
      var plain = String(cond || "").trim().replace(/^\(+/, "").replace(/\)+$/, "").trim();
      var mode = plain.match(/^display-mode\s*:\s*([a-z-]+)$/i);
      if (mode) return !!window.__ceInstalled && mode[1].toLowerCase() === "standalone";
      if (ceTouch()) {{
        var pointer = plain.match(/^(?:any-)?pointer\s*:\s*([a-z]+)$/i);
        if (pointer) return pointer[1].toLowerCase() === "coarse";
        var hover = plain.match(/^(?:any-)?hover\s*:\s*([a-z]+)$/i);
        if (hover) return hover[1].toLowerCase() === "none";
      }}
      if (/^(only\s+)?(all|screen)$/i.test(plain)) return true;
      if (/^(only\s+)?print$/i.test(plain)) return false;
      if (!plain) return true;
      try {{ return ceReadMatches(realMatch(cond)); }} catch (e) {{ return false; }}
    }}
    function ceAlternative(part) {{
      var text = String(part || "").trim();
      if (!text) return false;
      var negated = /^not\s+/i.test(text);
      if (negated) text = text.replace(/^not\s+/i, "").trim();
      var bits = ceSplitKeyword(text, "and");
      for (var i = 0; i < bits.length; i++) {{
        if (!ceCondition(bits[i])) return negated;
      }}
      return !negated;
    }}
    // Installed apps match standalone, including `(display-mode: standalone), (display-mode: fullscreen)`.
    function ceInstalledMedia(query, nativeMatches) {{
      var text = String(query).toLowerCase();
      var mode = !!window.__ceInstalled && text.indexOf("display-mode") !== -1;
      var touch = ceTouch() && (text.indexOf("pointer") !== -1 || text.indexOf("hover") !== -1);
      if (!mode && !touch) return nativeMatches;
      var groups = ceSplitComma(String(query));
      for (var i = 0; i < groups.length; i++) {{
        var alternatives = ceSplitKeyword(groups[i], "or");
        for (var j = 0; j < alternatives.length; j++) {{
          if (ceAlternative(alternatives[j])) return true;
        }}
      }}
      return false;
    }}
    // A normal page keeps the native getter. Replacing it makes AliExpress's captcha
    // call the copy with the wrong receiver, which throws Illegal invocation.
    function installMedia() {{
      if (state.mediaOn) return;
      if (nativeMatchesGet) {{
        Object.defineProperty(MediaQueryList.prototype, "matches", {{
          configurable: true,
          get: function() {{
            var native = false;
            try {{ native = nativeMatchesGet.call(this); }} catch (e) {{ return false; }}
            var media = "";
            try {{ media = this && this.media; }} catch (e) {{}}
            return ceInstalledMedia(media, native);
          }}
        }});
      }}
      window.matchMedia = function(query) {{
        var mql = realMatch(query);
        var wrapped = {{
          media: mql.media,
          onchange: null,
          __listeners: [],
          addListener: function(listener) {{ mql.addListener(listener); }},
          removeListener: function(listener) {{ mql.removeListener(listener); }},
          addEventListener: function(type, listener, options) {{
            if (type === "change" && wrapped.__listeners.indexOf(listener) === -1) wrapped.__listeners.push(listener);
            mql.addEventListener(type, listener, options);
          }},
          removeEventListener: function(type, listener, options) {{
            mql.removeEventListener(type, listener, options);
          }},
          dispatchEvent: function(event) {{ return mql.dispatchEvent(event); }}
        }};
        Object.defineProperty(wrapped, "matches", {{
          get: function() {{
            return ceInstalledMedia(query, ceReadMatches(mql));
          }}
        }});
        state.queries.push(wrapped);
        return wrapped;
      }};
      state.mediaOn = true;
    }}
    function removeMedia() {{
      if (!state.mediaOn) return;
      try {{
        if (nativeMatchesDesc) Object.defineProperty(MediaQueryList.prototype, "matches", nativeMatchesDesc);
      }} catch (e) {{}}
      window.matchMedia = nativeMatchMedia;
      state.mediaOn = false;
    }}
    state.syncMedia = function() {{
      if (window.__ceInstalled || ceTouch()) installMedia();
      else removeMedia();
    }};
    state.mediaReady = true;
    }} catch (error) {{
      state.patchError = String(error && (error.stack || error));
    }}
  }}
  if (state.syncMedia) state.syncMedia();
  if (!state.patched) {{
    try {{
    function patchInsert(proto) {{
      if (!proto || !proto.insertRule || proto.__ceInsert) return;
      var original = proto.insertRule;
      proto.insertRule = function(rule, index) {{
        var next = window.__ceInstalled ? rewriteRule(rule) : null;
        var at = original.call(this, next || rule, index);
        if (next) state.rules.push({{ parent: this, index: at, css: rule }});
        return at;
      }};
      proto.__ceInsert = true;
    }}
    patchInsert(CSSStyleSheet.prototype);
    if (window.CSSGroupingRule) patchInsert(CSSGroupingRule.prototype);
    if (CSSStyleSheet.prototype.replaceSync && !CSSStyleSheet.prototype.__ceReplace) {{
      var replaceSync = CSSStyleSheet.prototype.replaceSync;
      CSSStyleSheet.prototype.replaceSync = function(text) {{
        var next = window.__ceInstalled ? rewriteRule(text) : null;
        if (next) state.sheets.push({{ sheet: this, text: text }});
        return replaceSync.call(this, next || text);
      }};
      CSSStyleSheet.prototype.__ceReplace = true;
    }}
    var queued = false;
    state.schedule = function() {{
      if (!window.__ceInstalled || queued) return;
      queued = true;
      requestAnimationFrame(function() {{
        queued = false;
        if (window.__ceInstalled) scanRoot(document);
      }});
    }};
    if (document.documentElement) {{
      new MutationObserver(state.schedule).observe(document.documentElement, {{ childList: true, subtree: true }});
    }}
    document.addEventListener("load", function(event) {{
      if (event.target && event.target.tagName === "LINK") state.schedule();
    }}, true);
    state.patched = true;
    }} catch (error) {{
      state.patchError = String(error && (error.stack || error));
    }}
  }}
  var profile = window.__ceAutomator ? window.__ceAutomator.userAgent : "";
  var profileChanged = state.profile !== profile;
  state.profile = profile;
  var modeChanged = state.mode !== installed;
  state.mode = installed;
  if (installed) scanRoot(document);
  else restore();
{keyboard_js}
  if (!modeChanged && !profileChanged) return;
  var queries = state.queries;
  for (var q = 0; q < queries.length; q++) {{
    var wrappedQuery = queries[q];
    var change = {{ matches: wrappedQuery.matches, media: wrappedQuery.media }};
    if (typeof wrappedQuery.onchange === "function") {{
      try {{ wrappedQuery.onchange(change); }} catch (e) {{}}
    }}
    var listeners = wrappedQuery.__listeners || [];
    for (var n = 0; n < listeners.length; n++) {{
      try {{ listeners[n](change); }} catch (e) {{}}
    }}
  }}
  try {{ window.dispatchEvent(new Event("resize")); }} catch (e) {{}}
  requestAnimationFrame(function () {{
    try {{ window.dispatchEvent(new Event("resize")); }} catch (e) {{}}
  }});
}})({html}, {ios}, {installed}, {keyboard}, {browser})"#,
        html = html,
        ios = if ios { "true" } else { "false" },
        installed = if installed { "true" } else { "false" },
        keyboard = if spec.keyboard { "true" } else { "false" },
        browser = browser,
        keyboard_js = ios_keyboard_js(),
    )
}

fn apply_device_chrome(app: &AppHandle, window: &str) {
    let plan = with_state(app, |state| {
        let chrome = state.chrome(window)?;
        let id = chrome.active?;
        let Some(viewport) = shown_viewport(chrome) else {
            // An ordinary page has no simulated controls to remove. Avoid
            // generating and evaluating the device script on every switch.
            let tab = state.tabs.iter().find(|tab| tab.info.id == id)?;
            if !tab.device_chrome_applied {
                return None;
            }
            return Some((id, ChromeSpec::plain(), PageEnvironment::idle(), false));
        };
        let (width, height) = viewport.size;
        Some((
            id,
            ChromeSpec {
                cutout: viewport.cutout,
                home: viewport.home,
                installed: viewport.installed,
                keyboard: viewport.keyboard,
                portrait: height >= width,
                style: viewport.style.clone(),
                platform: viewport.platform.clone(),
                browser: viewport.browser.clone(),
                top: viewport.insets[0],
                right: viewport.insets[1],
                bottom: viewport.insets[2],
                left: viewport.insets[3],
            },
            PageEnvironment {
                installed: viewport.installed,
                insets: viewport.insets,
                max_insets: viewport.max_insets,
                browser: viewport.browser.clone(),
            },
            true,
        ))
    });
    let Some((id, spec, env, applied)) = plan else {
        return;
    };
    let challenge = with_state(app, |state| {
        state
            .tab_mut(id)
            .is_some_and(|tab| crate::page_rules::is_challenge_url(&tab.info.url))
    });
    if challenge {
        return;
    }
    if let Some(webview) = page_view(app, id)
        && webview.eval(device_chrome_script(&spec)).is_ok()
    {
        with_state(app, |state| {
            if let Some(tab) = state.tab_mut(id) {
                tab.device_chrome_applied = applied;
            }
        });
    }
    sync_page_environment(app, id, env);
}

/// DevTools started a screencast of this tab. The second view is stopped, and the page webview
/// takes that size instead. A burst of frames after the bar was closed does not open it again.
pub fn adopt_screencast(app: &AppHandle, id: u32, width: u32, height: u32) {
    let Some(size) = clamp_viewport(width, height) else {
        return;
    };
    let Some(window) = with_state(app, |state| state.tab_window(id)) else {
        return;
    };
    let apply = with_state(app, |state| {
        let chrome = state.chrome_mut(&window)?;
        if !chrome.devtools.wants(id) {
            return None;
        }
        if let Some(at) = chrome.viewport_quiet.get(&id).copied()
            && at.elapsed() < Duration::from_millis(700)
        {
            chrome.viewport_quiet.insert(id, Instant::now());
            return None;
        }
        chrome.viewport_quiet.remove(&id);
        match chrome.viewports.get_mut(&id) {
            Some(viewport) if viewport.size == size => return None,
            Some(viewport) => viewport.size = size,
            None => {
                chrome.viewports.insert(id, TabViewport::sized(size));
            }
        }
        Some(chrome.active == Some(id))
    });
    // A preview started on a background tab waits until that tab is showing.
    if apply != Some(true) {
        return;
    }
    place_pages(app, &window, true);
    emit_tabs(app);
    apply_device_chrome(app, &window);
}

fn release_viewport_emulation(app: &AppHandle, window: &str) {
    let Some(id) = with_state(app, |state| state.active_of(window)) else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(webview) = page_view(&app, id) else {
            return;
        };
        webview2::release_page_emulation(&webview);
    });
}

fn watch_screencast(app: &AppHandle, id: u32) {
    let Some(webview) = page_view(app, id) else {
        return;
    };
    webview2::watch_screencast(app.clone(), id, &webview);
}

pub fn note_error(app: &AppHandle, id: u32) {
    let found = with_state(app, |state| match state.tab_mut(id) {
        Some(tab) => {
            tab.info.errors = tab.info.errors.saturating_add(1);
            true
        }
        None => false,
    });
    // A page that logs on a timer used to emit the whole tab list on every line.
    // The marker still updates, at most once a second.
    if found && note_error_due(id) {
        emit_tabs(app);
    }
}

fn note_error_due(id: u32) -> bool {
    let mut seen = error_notes().lock().expect("error note");
    let now = Instant::now();
    let due = seen
        .get(&id)
        .is_none_or(|at| now.duration_since(*at) >= Duration::from_secs(1));
    if due {
        seen.insert(id, now);
    }
    due
}

fn error_notes() -> &'static Mutex<HashMap<u32, Instant>> {
    static NOTES: OnceLock<Mutex<HashMap<u32, Instant>>> = OnceLock::new();
    NOTES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Marks a background tab that just raised a site notification. Selecting the tab clears it.
pub fn note_notification(app: &AppHandle, id: u32) {
    let changed = with_state(app, |state| {
        let index = state.index_of(id)?;
        let window = state.tabs[index].info.window.clone();
        if state.active_of(&window) == Some(id) || state.tabs[index].info.notified {
            return Some(false);
        }
        state.tabs[index].info.notified = true;
        Some(true)
    });
    if changed == Some(true) {
        emit_tabs(app);
    }
}

pub fn set_theme_color(app: &AppHandle, id: u32, raw: &str) {
    let color = crate::accent::parse_color(raw);
    update(app, id, move |tab| {
        if let Some(color) = color {
            tab.info.accent = Some(color);
            tab.accent_locked = true;
        } else {
            tab.accent_locked = false;
        }
    });
}

pub fn set_favicon_accent(app: &AppHandle, id: u32, color: String) {
    update(app, id, |tab| {
        if !tab.accent_locked {
            tab.info.accent = Some(color);
        }
    });
}

pub fn clear_accent(app: &AppHandle, id: u32) {
    let changed = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        let changed = tab.info.accent.is_some() || tab.accent_locked;
        tab.info.accent = None;
        tab.accent_locked = false;
        Some(changed)
    });
    if changed == Some(true) {
        emit_tabs(app);
    }
}

pub fn clear_errors(app: &AppHandle, id: u32) {
    let changed = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.errors == 0 {
            return Some(false);
        }
        tab.info.errors = 0;
        Some(true)
    });
    if changed == Some(true) {
        emit_tabs(app);
    }
}

/// Marks a tab whose page stopped answering. The tab strip shows that until it recovers.
pub fn set_unresponsive(app: &AppHandle, id: u32, hung: bool) {
    let changed = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.unresponsive == hung {
            return Some(false);
        }
        tab.info.unresponsive = hung;
        Some(true)
    });
    if changed == Some(true) {
        emit_tabs(app);
    }
}

/// Copies the hung-page set onto each tab. A report older than the hang window drops off.
pub fn refresh_unresponsive(app: &AppHandle) {
    let hung = crate::page_errors::unresponsive_ids();
    let changed = with_state(app, |state| {
        let mut changed = false;
        for tab in &mut state.tabs {
            let next = hung.contains(&tab.info.id);
            if tab.info.unresponsive != next {
                tab.info.unresponsive = next;
                changed = true;
            }
        }
        changed
    });
    if changed {
        emit_tabs(app);
    }
}

/// Loaded tabs that still have a page view, so their renderer memory can be measured.
pub fn awake_ids(app: &AppHandle) -> HashSet<u32> {
    with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter(|tab| tab.info.loaded && !tab.info.sleeping && tab.webview.is_some())
            .map(|tab| tab.info.id)
            .collect()
    })
}

/// A main-frame navigation began. A failure is cleared, so the page view shows again.
/// A page that has already painted stays on screen and the load bar shows progress.
/// Replacing a failure still parks that view, so the error stays up until the next document paints.
/// Runs inside the WebView2 event on the main thread, so moving views is left to a task.
pub fn navigation_started(app: &AppHandle, id: u32, uri: &str, user_initiated: bool, reload: bool) {
    crate::page_errors::clear_unresponsive(id);
    let target = displayed_navigation(app, uri);
    let plan = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        tab.meeting_live = false;
        // The pin's own load is started by the browser, so it is not user-initiated.
        // A reload stays quiet even when WebView2 reports it as the user's.
        if user_initiated && !reload {
            tab.history_quiet = false;
        }
        // A click is the user asking for this load, so a download of the restored file is
        // allowed. The automatic restore navigation is not user-initiated. Reload clears this
        // before it starts.
        if user_initiated {
            tab.restore_address = None;
        }
        tab.info.unresponsive = false;
        tab.info.progress = 10;
        let recovered = tab.info.failure.take().map(|_| tab.info.window.clone());
        let mut blank = false;
        if let Some(target) = target {
            let switching = !same_document(&tab.info.url, &target);
            if tab.info.url != target {
                crate::page_errors::note_previous_page(id, &tab.info.url);
                if switching {
                    tab.title_ready = false;
                }
                tab.info.url = target;
            }
            if tab.blank_next || switching {
                tab.blank_next = false;
                tab.info.loading = true;
                blank = recovered.is_some() && tab.painted && !tab.blank;
            } else {
                tab.blank_next = false;
            }
        }
        Some((recovered, blank))
    });
    emit_tabs(app);
    let Some((recovered, blank)) = plan else {
        return;
    };
    if blank {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            hold_page(&app, id);
        });
    } else if let Some(window) = recovered {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            place_pages(&app, &window, true);
            emit_tabs(&app);
        });
    }
}

/// Address the main frame is going to, or nothing for an intermediate `about:` hop.
fn displayed_navigation(app: &AppHandle, uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.is_empty() || uri.to_ascii_lowercase().starts_with("about:") {
        return None;
    }
    Some(paths::display_url(app, uri))
}

/// Same page, ignoring a hash. A reload and an in-page jump keep the document on screen.
fn same_document(left: &str, right: &str) -> bool {
    fn identity(value: &str) -> Option<String> {
        let mut url = Url::parse(value).ok()?;
        url.set_fragment(None);
        Some(url.to_string())
    }
    match (identity(left), identity(right)) {
        (Some(left), Some(right)) => left == right,
        _ => left == right,
    }
}

/// Parks a page that is still waiting on a different document.
fn hold_page(app: &AppHandle, id: u32) {
    let window = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if !tab.info.loading || !tab.painted || tab.blank || tab.info.failure.is_some() {
            return None;
        }
        tab.blank = true;
        Some(tab.info.window.clone())
    });
    if let Some(window) = window {
        place_pages(app, &window, false);
    }
}

/// The document was parsed, but the load event has not arrived. Show the page.
/// `url` is the document address. A newer document is left alone. A hash change,
/// which Gmail applies as soon as the document exists, is still this page.
pub fn release_settled_page(app: &AppHandle, id: u32, url: &str) {
    let window = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if !tab.info.loading
            || tab.info.failure.is_some()
            || tab.info.progress < 70
            || !same_document(&tab.info.url, url)
        {
            return None;
        }
        tab.info.loading = false;
        tab.info.progress = 100;
        tab.painted = true;
        tab.blank = false;
        tab.blank_next = false;
        Some(tab.info.window.clone())
    });
    if let Some(window) = window {
        place_pages(app, &window, false);
        emit_tabs(app);
    }
}

/// Moves the load bar forward. It never goes back while one navigation runs.
pub fn set_progress(app: &AppHandle, id: u32, progress: u8) {
    let changed = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.progress >= progress || tab.info.progress >= 100 {
            return None;
        }
        tab.info.progress = progress;
        Some(())
    });
    if changed.is_some() {
        emit_tabs(app);
    }
}

/// Back or Stop cancelled a document that had not committed. The page still showing is
/// `previous`; put the address back on it and drop the load.
pub fn restore_cancelled_navigation(app: &AppHandle, id: u32, previous: &str) {
    let previous = previous.trim();
    if previous.is_empty() {
        return;
    }
    let display = paths::display_url(app, previous);
    let window = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.url != display {
            tab.info.url = display;
        }
        tab.title_ready = true;
        tab.info.loading = false;
        tab.info.progress = 100;
        tab.info.failure = None;
        tab.blank = false;
        tab.blank_next = false;
        Some(tab.info.window.clone())
    });
    if let Some(window) = window {
        place_pages(app, &window, false);
        emit_tabs(app);
    }
}

/// A download took the navigation. Drop a connection-aborted screen, stop the load bar, and
/// keep the address on `source` when that is still a page.
pub fn release_after_download(app: &AppHandle, id: u32, source: &str) {
    let source = source.trim();
    let keep_source = !source.is_empty() && !source.to_ascii_lowercase().starts_with("about:");
    let displayed = keep_source.then(|| paths::display_url(app, source));
    let window = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab
            .info
            .failure
            .as_ref()
            .is_some_and(|failure| failure.code == "CONNECTION_ABORTED")
        {
            tab.info.failure = None;
        }
        tab.info.loading = false;
        tab.info.progress = 100;
        tab.blank = false;
        if let Some(url) = &displayed
            && tab.info.url != *url
        {
            tab.title_ready = false;
            tab.info.url = url.clone();
        }
        Some(tab.info.window.clone())
    });
    if let Some(window) = window {
        place_pages(app, &window, false);
        emit_tabs(app);
    }
}

/// The page view can't show this tab's page. The browser UI draws `kind` in its place.
pub fn set_failure(app: &AppHandle, id: u32, kind: &str, code: &str, detail: String) {
    let window = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        tab.info.unresponsive = false;
        tab.info.failure = Some(TabFailure {
            kind: kind.to_string(),
            url: tab.info.url.clone(),
            code: code.to_string(),
            detail,
        });
        tab.info.progress = 100;
        tab.info.loading = false;
        tab.blank = false;
        tab.blank_next = false;
        Some(tab.info.window.clone())
    });
    if let Some(window) = window {
        crate::thumbnails::forget(id);
        if kind == "crashed" && crate::popup::kind(app, &window).as_deref() == Some("unresponsive")
        {
            crate::popup::close_all(app, &window, true);
        }
        place_pages(app, &window, true);
        emit_tabs(app);
    }
}

pub fn failure_of(app: &AppHandle, id: u32) -> Option<TabFailure> {
    with_state(app, |state| {
        state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .and_then(|tab| tab.info.failure.clone())
    })
}

/// Asks whether to wait for or end a page that stopped answering. Only the page on screen asks.
pub fn show_unresponsive(app: &AppHandle, id: u32) -> Result<(), String> {
    let window = with_state(app, |state| {
        let window = state.tab_window(id)?;
        state.is_foreground(id).then_some(window)
    });
    let Some(window) = window else {
        return Ok(());
    };
    if crate::popup::kind(app, &window).as_deref() == Some("unresponsive") {
        return Ok(());
    }
    let handle = app
        .get_window(&window)
        .ok_or("The browser window is missing.")?;
    let ui = with_state(app, |state| {
        state.chrome(&window).map(|chrome| chrome.ui.clone())
    })
    .and_then(|label| app.get_webview(&label))
    .ok_or("The browser window is missing.")?;
    let size = handle.inner_size().map_err(|error| error.to_string())?;
    let scale = handle.scale_factor().unwrap_or(1.0);
    crate::popup::open(
        app,
        &ui,
        crate::popup::PopupRequest {
            kind: "unresponsive".into(),
            params: format!("id={id}"),
            anchor: crate::popup::PopupRect {
                x: 0.0,
                y: 0.0,
                width: f64::from(size.width) / scale,
                height: 116.0,
            },
            placement: "bottom-center".into(),
            focus: true,
            child: false,
            replace: false,
            min_width: 0.0,
        },
    )
    .map(|_| ())
}

/// Asks for a permission just under the toolbar, over the page that requested it.
pub fn show_permission_prompt(app: &AppHandle, id: u32, params: &str) -> Result<(), String> {
    let window = with_state(app, |state| state.tab_window(id)).ok_or("That tab is not open.")?;
    if crate::popup::kind(app, &window).as_deref() == Some("permission") {
        return Err("open".into());
    }
    let handle = app
        .get_window(&window)
        .ok_or("The browser window is missing.")?;
    let ui = with_state(app, |state| {
        state.chrome(&window).map(|chrome| chrome.ui.clone())
    })
    .and_then(|label| app.get_webview(&label))
    .ok_or("The browser window is missing.")?;
    let (position, _) = page_area(app, &window);
    let scale = handle.scale_factor().unwrap_or(1.0);
    crate::popup::open(
        app,
        &ui,
        crate::popup::PopupRequest {
            kind: "permission".into(),
            params: params.to_string(),
            anchor: crate::popup::PopupRect {
                x: f64::from(position.x) / scale + 16.0,
                y: f64::from(position.y) / scale,
                width: 1.0,
                height: 1.0,
            },
            placement: "bottom-start".into(),
            focus: true,
            child: false,
            replace: false,
            min_width: 0.0,
        },
    )
    .map(|_| ())
}

pub fn update_url(app: &AppHandle, id: u32, raw: &str) {
    let url = paths::display_url(app, raw);
    let opening_zoom = page_zoom_for(app, &url);
    let change = with_state(app, |state| {
        let Some(tab) = state.tab_mut(id) else {
            return None;
        };
        if tab.info.url == url {
            return Some((false, None));
        }
        let loading = tab.info.loading;
        // A different site opens at its own zoom. Moving around one site keeps Ctrl +/- changes.
        let zoom = zoom_for_navigation(&tab.info.url, &url, tab.info.zoom, opening_zoom);
        tab.title_ready = false;
        tab.info.url = url.clone();
        if let Some(zoom) = zoom {
            tab.info.zoom = zoom;
        }
        Some((!loading, zoom))
    });
    let Some((record, zoom)) = change else {
        return;
    };
    if let Some(zoom) = zoom
        && let Some(webview) = page_view(app, id)
    {
        let _ = webview.set_zoom(zoom);
    }
    if record {
        remember_visit(app, id);
    }
    emit_tabs(app);
}

fn remember_visit(app: &AppHandle, id: u32) {
    let Some((url, title)) = with_state(app, |state| {
        let index = state.index_of(id)?;
        let tab = &state.tabs[index];
        // A restored or refreshed pin is not a visit, and neither is an InPrivate tab.
        if tab.history_quiet || tab.info.ephemeral || crate::guest::active() {
            return None;
        }
        let title = if tab.title_ready {
            tab.info.title.clone()
        } else {
            String::new()
        };
        Some((tab.info.url.clone(), title))
    }) else {
        return;
    };
    history::visit(app, &url, &title);
    crate::history_index::queue(app, id, &url);
    crate::automation::scheduler::on_visit(app, id, &url);
}

/// The address bar or a bookmark moved this tab. The next load counts, even on a pinned tab.
pub fn note_user_navigation(app: &AppHandle, id: u32) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.history_quiet = false;
        }
    });
}

pub fn update_favicon(app: &AppHandle, id: u32, favicon: Option<String>) {
    update(app, id, |tab| tab.info.favicon = favicon);
}

/// Favicon bytes for this tab. A near-black glyph is redrawn on a light plate and that
/// image replaces the site URL, so the mark stays visible on the dark toolbar. The same
/// plate is what bookmarks load from the favicon cache.
pub fn update_favicon_image(app: &AppHandle, id: u32, page_url: &str, bytes: &[u8]) {
    if let Some(url) = crate::favicons::contrasted_data_url(bytes) {
        update_favicon(app, id, Some(url));
    }
    if !is_ephemeral(app, id) && !crate::guest::active() {
        crate::favicons::remember(app, page_url, bytes);
    }
}

pub fn is_ephemeral(app: &AppHandle, id: u32) -> bool {
    with_state(app, |state| {
        state
            .index_of(id)
            .map(|index| state.tabs[index].info.ephemeral)
    })
    .unwrap_or(false)
}

/// The user opened or navigated this tab, so a download of its restored address may proceed.
fn allow_restore_download(app: &AppHandle, id: u32) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.restore_address = None;
            tab.hold_download = false;
        }
    });
}

/// A restored tab is still loading the file it was saved with. That download is not recorded.
pub(crate) fn blocks_restore_download(app: &AppHandle, id: u32, download_url: &str) -> bool {
    let address = with_state(app, |state| {
        state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .and_then(|tab| tab.restore_address.clone())
    });
    address
        .is_some_and(|address| crate::downloads::cancels_restore_download(&address, download_url))
}

pub fn activate(app: &AppHandle, id: u32) -> Result<(), String> {
    set_active(app, id, true, true)
}

fn still_active(state: &TabsState, window: &str, id: u32) -> bool {
    state.active_of(window) == Some(id)
        && state.tabs.iter().any(|tab| tab.info.id == id && tab.info.window == window)
}

fn finish_new_tab(app: &AppHandle, id: u32, window: &str) -> Result<(), String> {
    if with_state(app, |state| still_active(state, window, id)) {
        ensure_webview(app, id)?;
        if with_state(app, |state| still_active(state, window, id)) {
            place_pages(app, window, true);
            emit_tabs(app);
            apply_device_chrome(app, window);
            focus_active(app, window);
        }
    }
    Ok(())
}

/// Selects a restored tab. One held for a download stays without a page view.
fn select_restored(app: &AppHandle, id: u32) -> Result<(), String> {
    let held = with_state(app, |state| {
        state
            .tabs
            .iter()
            .any(|tab| tab.info.id == id && tab.hold_download)
    });
    set_active(app, id, true, !held)
}

/// `collapse` replaces the selection with this tab. Shift- and ctrl-clicks keep the group.
/// `load` builds a missing page view. Session restore leaves a held download unloaded.
fn set_active(app: &AppHandle, id: u32, collapse: bool, load: bool) -> Result<(), String> {
    #[cfg(debug_assertions)]
    let _timer = crate::debug::performance::Span("activation", std::time::Instant::now());
    #[cfg(debug_assertions)]
    let _category = crate::debug::performance::Span(
        with_state(app, |state| match state.tab_mut(id) {
            Some(tab) if tab.info.sleeping || tab.hidden => "switch_sleeping",
            Some(tab) if tab.webview.is_some() && tab.painted => "switch_warm",
            Some(tab) if tab.restore_address.is_some() => "switch_restored",
            _ => "switch_new",
        }),
        Instant::now(),
    );
    if let Some(window) = with_state(app, |state| state.tab_window(id)) {
        crate::peek::close(app, &window);
        let previous = with_state(app, |state| state.active_of(&window));
        if let Some(previous) = previous.filter(|previous| *previous != id) {
            crate::thumbnails::capture_later(app, previous);
        }
    }
    let window = with_state(app, |state| {
        let window = state.tab_window(id)?;
        state.set_window_active(&window, Some(id));
        if let Some(tab) = state.tab_mut(id) {
            tab.info.changed = false;
            tab.info.notified = false;
            tab.info.last_active = now_ms();
        }
        if collapse {
            state.select_only(id);
        } else if !state.selected.contains(&id) {
            state.selected.push(id);
        }
        Some(window)
    });
    let Some(window) = window else {
        return Err("That tab is no longer open.".into());
    };
    let partner = with_state(app, |state| {
        let split = state.chrome(&window)?.split?;
        if split.left == id {
            Some(split.right)
        } else if split.right == id {
            Some(split.left)
        } else {
            None
        }
    });
    if load {
        // Opening a held tab is the user asking for that file. The automatic restore is not.
        let releasing = with_state(app, |state| {
            state
                .tabs
                .iter()
                .any(|tab| tab.info.id == id && tab.hold_download)
        });
        if releasing {
            allow_restore_download(app, id);
        }
        ensure_webview(app, id)?;
        if let Some(partner) = partner {
            let held = with_state(app, |state| {
                state
                    .tabs
                    .iter()
                    .any(|tab| tab.info.id == partner && tab.hold_download)
            });
            if !held {
                ensure_webview(app, partner)?;
            }
        }
    }
    if !with_state(app, |state| still_active(state, &window, id)) {
        return Ok(());
    }
    place_pages(app, &window, true);
    emit_tabs(app);
    if with_state(app, |state| still_active(state, &window, id)) {
        apply_device_chrome(app, &window);
        focus_active(app, &window);
    }
    Ok(())
}

/// Ctrl-click: add or remove one tab. The active tab stays put unless it was removed.
pub fn toggle_selected(app: &AppHandle, id: u32) -> Result<(), String> {
    enum Edit {
        Missing,
        Same,
        Emit,
        Show(u32),
    }
    let edit = with_state(app, |state| {
        let Some(index) = state.index_of(id) else {
            return Edit::Missing;
        };
        let Some(window) = state.tab_window(id) else {
            return Edit::Missing;
        };
        let selected = state.selection_in_order(Some(&window));
        let active = state.active_of(&window);
        if selected.contains(&id) {
            if selected.len() <= 1 {
                return Edit::Same;
            }
            state.selected.retain(|selected_id| *selected_id != id);
            state.anchor = Some(id);
            if active != Some(id) {
                return Edit::Emit;
            }
            let remaining = state.selected.clone();
            let replacement = state
                .strip_indexes(&window)
                .into_iter()
                .filter(|tab_index| remaining.contains(&state.tabs[*tab_index].info.id))
                .min_by_key(|tab_index| tab_index.abs_diff(index))
                .map(|tab_index| state.tabs[tab_index].info.id);
            return match replacement {
                Some(next) => Edit::Show(next),
                None => Edit::Same,
            };
        }
        state.selected.push(id);
        if let Some(active) = active {
            if !state.selected.contains(&active) {
                state.selected.push(active);
            }
        }
        state.anchor = Some(id);
        Edit::Emit
    });
    match edit {
        Edit::Missing => Err("That tab is no longer open.".into()),
        Edit::Same => Ok(()),
        Edit::Emit => {
            emit_tabs(app);
            Ok(())
        }
        Edit::Show(next) => set_active(app, next, false, true),
    }
}

/// Shift-click: select every tab from the anchor through `id`.
pub fn select_range(app: &AppHandle, id: u32) -> Result<(), String> {
    let found = with_state(app, |state| {
        let Some(window) = state.tab_window(id) else {
            return false;
        };
        let indexes = state.strip_indexes(&window);
        let Some(target) = indexes
            .iter()
            .position(|index| state.tabs[*index].info.id == id)
        else {
            return false;
        };
        let anchor = state
            .anchor
            .filter(|anchor| state.tab_window(*anchor).as_deref() == Some(window.as_str()))
            .and_then(|anchor| {
                indexes
                    .iter()
                    .position(|index| state.tabs[*index].info.id == anchor)
            })
            .or_else(|| {
                state.active_of(&window).and_then(|active| {
                    indexes
                        .iter()
                        .position(|index| state.tabs[*index].info.id == active)
                })
            })
            .unwrap_or(target);
        let start = anchor.min(target);
        let end = anchor.max(target);
        state.selected = indexes[start..=end]
            .iter()
            .map(|index| state.tabs[*index].info.id)
            .collect();
        if let Some(active) = state.active_of(&window) {
            if !state.selected.contains(&active) {
                state.selected.push(active);
            }
        }
        true
    });
    if !found {
        return Err("That tab is no longer open.".into());
    }
    emit_tabs(app);
    Ok(())
}

fn parked_position() -> LogicalPosition<f64> {
    LogicalPosition::new(-10000.0, -10000.0)
}

fn bounds_changes(previous: Option<crate::engine::PageBounds>, next: crate::engine::PageBounds) -> (bool, bool) {
    let Some(old) = previous else { return (true, true) };
    (old.width != next.width || old.height != next.height,
     old.parked != next.parked || old.x != next.x || old.y != next.y)
}

pub(crate) fn apply_page_bounds(
    app: &AppHandle,
    view: &Webview,
    bounds: crate::engine::PageBounds,
    _metric: &'static str,
) {
    let Some(id) = crate::engine::id_from_label(view.label()) else { return };
    let previous = with_state(app, |state| state.tab_mut(id)?.applied_bounds);
    let (size, position) = bounds_changes(previous, bounds);
    if !size && !position {
        return;
    }
    #[cfg(debug_assertions)]
    crate::debug::performance::mark(_metric);
    let sized = !size || view.set_size(PhysicalSize::new(bounds.width, bounds.height)).is_ok();
    let moved = !position || if bounds.parked {
        view.set_position(parked_position()).is_ok()
    } else {
        view.set_position(PhysicalPosition::new(bounds.x, bounds.y)).is_ok()
    };
    #[cfg(debug_assertions)]
    if sized && moved && !bounds.parked {
        crate::debug::performance::mark("page_positioned");
    }
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id)
            && tab.webview.as_deref() == Some(view.label())
        {
            tab.applied_bounds = (sized && moved).then_some(bounds);
        }
    });
}

/// Puts each painted page on screen, beside its split partner when it has one.
/// A tab that has not painted yet leaves the browser UI showing through. A page that
/// has already painted stays up while the next document loads.
fn place_pages(app: &AppHandle, window: &str, resize: bool) {
    #[cfg(debug_assertions)]
    let _timer = crate::debug::performance::Span("placement", std::time::Instant::now());
    devtools_follow(app, window);
    let (position, page_size) = page_rect(app, window);
    let scale = app
        .get_window(window)
        .and_then(|window| window.scale_factor().ok())
        .unwrap_or(1.0);
    let plan = with_state(app, |state| {
        let active = state.active_of(window);
        let chrome = state.chrome(window)?;
        let fullscreen = chrome.fullscreen;
        let preview = shown_viewport(chrome);
        let viewport = preview.map(|viewport| viewport.size);
        let platform = preview
            .map(|viewport| viewport.platform.clone())
            .unwrap_or_default();
        let previous = chrome.shown.clone();
        let split = chrome.split.filter(|split| {
            viewport.is_none()
                && !fullscreen
                && active.is_some_and(|id| id == split.left || id == split.right)
        });
        let ratio = split.map(|split| split.ratio).unwrap_or(0.5);
        let dock_ratio =
            (chrome.devtools.visible_for(active) && !fullscreen).then_some(chrome.devtools.ratio);
        let viewport_bar = chrome.viewport_bar;
        // A tab that failed, or whose first document has not painted, keeps its view off
        // screen so the browser UI behind can show why or that it is still loading.
        let painted_view = |id: u32| {
            state
                .tabs
                .iter()
                .find(|tab| {
                    tab.info.id == id && tab.painted && !tab.blank && tab.info.failure.is_none()
                })
                .and_then(|tab| tab.webview.clone())
        };
        let shown = if let Some(split) = split {
            match (painted_view(split.left), painted_view(split.right)) {
                (Some(left), Some(right)) => vec![(left, Slot::Left), (right, Slot::Right)],
                (Some(left), None) => vec![(left, Slot::Left)],
                (None, Some(right)) => vec![(right, Slot::Right)],
                (None, None) => Vec::new(),
            }
        } else {
            active
                .and_then(painted_view)
                .map(|label| vec![(label, Slot::Full)])
                .unwrap_or_default()
        };
        let changed = previous != shown;
        let parked: Vec<String> = state.tabs.iter()
            .filter(|tab| tab.info.window == window)
            .filter(|tab| !tab.applied_bounds.is_some_and(|b| {
                b.parked && b.width == page_size.width && b.height == page_size.height
            }) || teams_page(&tab.info.url))
            .filter_map(|tab| tab.webview.as_ref())
            .filter(|label| !shown.iter().any(|(item, _)| item == *label))
            .cloned()
            .collect();
        let now = Instant::now();
        let mut wake = Vec::new();
        for tab in &mut state.tabs {
            let Some(label) = tab.webview.as_ref() else {
                continue;
            };
            if shown.iter().any(|(item, _)| item == label) {
                tab.last_shown = now;
                if tab.hidden || tab.info.sleeping {
                    tab.hidden = false;
                    tab.info.sleeping = false;
                    tab.info.sleep_saved = 0;
                    wake.push(label.clone());
                }
            }
        }
        if let Some(chrome) = state.chrome_mut(window) {
            chrome.shown = shown.clone();
        }
        Some((
            shown,
            parked,
            changed,
            ratio,
            wake,
            viewport,
            dock_ratio,
            platform,
            viewport_bar,
        ))
    });
    let Some((
        shown,
        parked,
        changed,
        ratio,
        wake,
        viewport,
        mut dock_ratio,
        platform,
        viewport_bar,
    )) = plan
    else {
        return;
    };
    let mut dock_clamped = false;
    if let Some(share) = dock_ratio {
        let clamped =
            clamp_devtools_ratio(share, page_size.width as f64, window_width(app, window));
        if (clamped - share).abs() > 0.001 {
            dock_clamped = true;
            with_state(app, |state| {
                if let Some(chrome) = state.chrome_mut(window) {
                    chrome.devtools.ratio = clamped;
                }
            });
        }
        dock_ratio = Some(clamped);
    }
    for label in &wake {
        if let Some(webview) = app.get_webview(label) {
            webview2::wake(&webview);
        }
    }
    if !resize && !changed && !dock_clamped {
        if !wake.is_empty() {
            emit_tabs(app);
        }
        return;
    }
    let gap = (SPLIT_GAP * scale).round() as i32;
    let (content_width, tools_slot) = match dock_ratio {
        Some(dock_ratio) => {
            let pages = (((page_size.width as f64) * dock_ratio).round() as i32 - gap / 2).max(1);
            let tools_x = pages + gap;
            let tools_width = (page_size.width as i32 - tools_x).max(1);
            (pages as u32, Some((tools_x, tools_width as u32)))
        }
        None => (page_size.width, None),
    };
    let left_width = (((content_width as f64) * ratio).round() as i32 - gap / 2).max(1);
    let right_x = left_width + gap;
    let right_width = (content_width as i32 - right_x).max(1);
    // The device bar is drawn above the page whenever tools are docked or a size is set.
    // The tools column stays full height; only the page view moves down.
    let show_bar = dock_ratio.is_some() || viewport.is_some();
    let bar_css = if show_bar {
        viewport_bar.max(VIEWPORT_BAR)
    } else {
        0.0
    };
    let bar_px = (bar_css * scale).round() as i32;
    let page_height = (page_size.height as i32 - bar_px).max(1) as u32;
    let fitted = viewport_frame(viewport, content_width, page_size.height, scale, bar_css);
    for (label, slot) in &shown {
        let (x, y, width, height) =
            if let Some((dx, dy, width, height)) = fitted.filter(|_| matches!(slot, Slot::Full)) {
                (dx as i32, dy as i32, width, height)
            } else {
                let (x, width) = match slot {
                    Slot::Full => (0, content_width as i32),
                    Slot::Left => (0, left_width),
                    Slot::Right => (right_x, right_width),
                };
                (x, bar_px, width as u32, page_height)
            };
        let hosted = crate::engine::is_hosted_label(label);
        let remote = hosted
            || crate::engine::id_from_label(label)
                .is_some_and(|id| crate::engine::tab_is_remote(app, id));
        if remote && let Some(id) = crate::engine::id_from_label(label) {
            crate::engine::place(
                app,
                id,
                crate::engine::PageBounds {
                    x: position.x + x,
                    y: position.y + y,
                    width,
                    height,
                    parked: false,
                },
            );
        }
        if hosted {
            continue;
        }
        let Some(webview) = app.get_webview(label) else {
            continue;
        };
        if !remote {
            apply_page_bounds(app, &webview, crate::engine::PageBounds {
                x: position.x + x, y: position.y + y, width, height, parked: false,
            }, "visible_write");
        }
        clip_page_corners(
            app,
            window,
            &webview,
            viewport,
            &platform,
            matches!(slot, Slot::Full) && fitted.is_some(),
            width,
            height,
        );
    }
    for label in parked {
        let hosted = crate::engine::is_hosted_label(&label);
        let remote = hosted
            || crate::engine::id_from_label(&label)
                .is_some_and(|id| crate::engine::tab_is_remote(app, id));
        if remote && let Some(id) = crate::engine::id_from_label(&label) {
            crate::engine::place(
                app,
                id,
                crate::engine::PageBounds {
                    x: -10000,
                    y: -10000,
                    width: page_size.width,
                    height: page_size.height,
                    parked: true,
                },
            );
            continue;
        }
        if let Some(webview) = app.get_webview(&label) {
            apply_page_bounds(app, &webview, crate::engine::PageBounds {
                x: -10000, y: -10000, width: page_size.width, height: page_size.height, parked: true,
            }, "park_write");
        }
    }
    if let Some(webview) = app.get_webview(&devtools::label(window)) {
        if let Some((x, width)) = tools_slot {
            let _ = webview.set_size(PhysicalSize::new(width, page_size.height));
            let _ = webview.set_position(PhysicalPosition::new(position.x + x, position.y));
        } else {
            let _ = webview.set_position(parked_position());
        }
    }
    crate::automation::panel::prepare_active_panels(app, window);
    place_side_panel(app, window, position, page_size, scale);
    apply_audio(app, window);
    if !wake.is_empty() || dock_clamped {
        emit_tabs(app);
    }
}

fn retire_webview(app: &AppHandle, label: Option<String>) {
    if let Some(id) = label.as_deref().and_then(crate::engine::id_from_label) {
        crate::engine::close(app, id);
    }
    if let Some(id) = label
        .as_deref()
        .and_then(|label| label.strip_prefix("tab-"))
        .and_then(|id| id.parse().ok())
    {
        crate::adblock::forget(id);
        crate::webview2::forget_early_script(id);
        forget_page_environment(id);
        crate::downloads::forget_page_download(id);
        crate::microphone::forget_tab(app, id);
        crate::hang_guard::end_frozen_page(id);
        crate::page_errors::forget_tab(id);
    }
    let Some(webview) = label.and_then(|label| app.get_webview(&label)) else {
        return;
    };
    let _ = webview.set_position(parked_position());
    let _ = webview.close();
}

/// Puts the keyboard back on `window`'s page after a popup that had it closed.
pub fn refocus_window(app: &AppHandle, window: &str) {
    if app.try_state::<Tabs>().is_some() {
        focus_active(app, window);
    }
}

fn focus_active(app: &AppHandle, window: &str) {
    #[cfg(debug_assertions)]
    let _timer = crate::debug::performance::Span("focus", Instant::now());
    let target = with_state(app, |state| {
        let id = state.active_of(window)?;
        let tab = state.tabs.iter().find(|tab| tab.info.id == id)?;
        let on_screen = tab.webview.as_ref().is_some_and(|label| {
            state
                .chrome(window)
                .is_some_and(|chrome| chrome.shown.iter().any(|(shown, _)| shown == label))
        });
        Some((tab.webview.clone(), tab.info.url.clone(), on_screen))
    });
    let Some((label, url, on_screen)) = target else {
        return;
    };
    if url == paths::NEW_TAB {
        send_command(app, window, "focus-address");
        let app = app.clone();
        let window = window.to_string();
        let later = app.clone();
        let _ = app.run_on_main_thread(move || {
            let still = with_state(&later, |state| {
                let id = state.active_of(&window)?;
                state
                    .tabs
                    .iter()
                    .find(|tab| tab.info.id == id)
                    .map(|tab| tab.info.url.clone())
            });
            if still.as_deref() == Some(paths::NEW_TAB) {
                send_command(&later, &window, "focus-address");
            }
        });
        return;
    }
    if !on_screen {
        return;
    }
    let hosted = label.as_deref().is_some_and(crate::engine::is_hosted_label);
    let remote = hosted
        || label
            .as_deref()
            .and_then(crate::engine::id_from_label)
            .is_some_and(|id| crate::engine::tab_is_remote(app, id));
    if remote && let Some(id) = label.as_deref().and_then(crate::engine::id_from_label) {
        crate::engine::focus(app, id);
        return;
    }
    if let Some(webview) = label.and_then(|label| app.get_webview(&label)) {
        let _ = webview.set_focus();
    }
}

/// Focuses one window's browser UI and tells it what to do (`focus-address`, `find`, `bookmark`...).
pub fn send_command(app: &AppHandle, window: &str, command: &str) {
    let ui = with_state(app, |state| {
        state.chrome(window).map(|chrome| chrome.ui.clone())
    });
    if let Some(ui) = ui.and_then(|label| app.get_webview(&label)) {
        let _ = ui.set_focus();
        // `emit` reaches every webview. Address this window's UI so other windows stay put.
        let label = ui.label().to_string();
        let _ = ui.emit_to(&label, "browser-command", command);
    }
}

pub fn close_tab(app: &AppHandle, id: u32) -> Result<(), String> {
    let closed = close_tab_inner(app, id)?;
    let remembered = closed.is_some();
    if let Some(tab) = closed {
        with_state(app, |state| state.push_closed("tab", None, vec![tab]));
    }
    let closed_window = close_windows_without_tabs(app);
    if remembered && !closed_window {
        emit_tabs(app);
    }
    Ok(())
}

/// Closes every window that has no tabs left, when that setting is on.
/// Returns whether a window was closed. The last window quits, and its session
/// is stored with no tabs so those pages stay closed.
fn close_windows_without_tabs(app: &AppHandle) -> bool {
    if !crate::settings::get(app).close_window_with_last_tab {
        return false;
    }
    // discard_window closes any tabs it still has, which calls back here.
    if CLOSING_EMPTY_WINDOWS.swap(true, Ordering::SeqCst) {
        return false;
    }
    struct ClearClosing;
    impl Drop for ClearClosing {
        fn drop(&mut self) {
            CLOSING_EMPTY_WINDOWS.store(false, Ordering::SeqCst);
        }
    }
    let _clear = ClearClosing;
    let labels = with_state(app, |state| {
        state
            .windows
            .iter()
            .filter(|chrome| {
                !chrome.discarding
                    && state
                        .tabs
                        .iter()
                        .all(|tab| tab.info.window != chrome.label || tab.shelf)
            })
            .map(|chrome| chrome.label.clone())
            .collect::<Vec<_>>()
    });
    if labels.is_empty() {
        return false;
    }
    let mut left = browser_labels(app);
    for label in &labels {
        if left.len() <= 1 {
            break;
        }
        if !left.iter().any(|item| item == label) {
            continue;
        }
        discard_window(app, label);
        if let Some(window) = app.get_window(label) {
            let _ = window.close();
        }
        left.retain(|item| item != label);
    }
    if left.len() == 1 && labels.iter().any(|label| left[0] == *label) {
        let _ = crate::session::save_cleared(app);
        if let Some(window) = app.get_window(&left[0]) {
            let _ = window.close();
        }
    }
    true
}

/// Closes tabs and remembers them as one entry, so they come back together.
/// Returns the entry id when anything worth restoring closed.
/// The strip hears about the whole batch once, after every tab is gone.
pub fn close_many(
    app: &AppHandle,
    ids: &[u32],
    kind: &str,
    group: Option<ClosedGroup>,
) -> Result<Option<u32>, String> {
    let (entry, failure) = {
        let _hold = TabEmitHold::new();
        let mut closed = Vec::new();
        let mut failure = None;
        for id in ids {
            match close_tab_inner(app, *id) {
                Ok(Some(tab)) => closed.push(tab),
                Ok(None) => {}
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        let kind = if closed.len() == 1 && group.is_none() {
            "tab"
        } else {
            kind
        };
        let entry = with_state(app, |state| state.push_closed(kind, group, closed));
        // Remembered tabs change the recently-closed list after the per-tab snapshots.
        if entry.is_some() {
            emit_tabs(app);
        }
        // An empty window closes before the snapshot, so the strip never paints with no tabs.
        close_windows_without_tabs(app);
        (entry, failure)
    };
    flush_held_tab_emit(app);
    match failure {
        Some(error) => Err(error),
        None => Ok(entry),
    }
}

/// Closes one tab without adding it to the recently closed list. Returns what to remember.
fn close_tab_inner(app: &AppHandle, id: u32) -> Result<Option<ClosedTab>, String> {
    crate::notify::dismiss_tab(app, id);
    crate::automation::tab_closed(app, id);
    let plan = with_state(app, |state| {
        let window = state.tab_window(id)?;
        let resident = state.resident_bookmarks(&window) == Some(id);
        let discarding = state
            .chrome(&window)
            .is_some_and(|chrome| chrome.discarding);
        Some(resident && !discarding)
    });
    match plan {
        None => return Ok(None),
        Some(true) => {
            shelf_bookmarks(app, id)?;
            return Ok(None);
        }
        Some(false) => {}
    }
    let result = with_state(app, |state| {
        let (window, local) = state.local_index(id)?;
        let index = state.index_of(id)?;
        // Closing one half of a split shows the other half on its own.
        let partner = state.chrome(&window).and_then(|chrome| {
            let split = chrome.split?;
            if split.left == id {
                Some(split.right)
            } else if split.right == id {
                Some(split.left)
            } else {
                None
            }
        });
        state.end_split_with(id);
        let tab = state.tabs.remove(index);
        state.normalize_groups();
        let remembered = (tab.info.url != paths::NEW_TAB && !tab.info.ephemeral && !tab.shelf)
            .then(|| ClosedTab {
                url: tab.info.url.clone(),
                title: tab.info.title.clone(),
                favicon: tab.info.favicon.clone(),
                pinned: tab.info.pinned,
                index: local,
                window: window.clone(),
            });
        let was_active = state.active_of(&window) == Some(id);
        if was_active {
            let indexes = state.strip_indexes(&window);
            let next = partner
                .filter(|partner| state.index_of(*partner).is_some())
                .or_else(|| {
                    indexes
                        .get(local)
                        .or_else(|| {
                            local
                                .checked_sub(1)
                                .and_then(|previous| indexes.get(previous))
                        })
                        .map(|tab_index| state.tabs[*tab_index].info.id)
                });
            state.set_window_active(&window, next);
        }
        let next = state.active_of(&window);
        let empty = state.indexes_in(&window).is_empty();
        let strip_empty = state.strip_indexes(&window).is_empty();
        // The bookmarks page stays shelved in the window. It is not a tab on the strip.
        let visible_empty = state
            .tabs
            .iter()
            .all(|tab| tab.info.window != window || tab.shelf);
        let last_window = state.windows.len() <= 1;
        let discarding = state
            .chrome(&window)
            .is_some_and(|chrome| chrome.discarding);
        state.forget_tab(id, &window);
        let drop_dock = state.chrome_mut(&window).is_some_and(|chrome| {
            chrome.viewports.remove(&id);
            chrome.viewport_quiet.remove(&id);
            chrome.devtools.release(id)
        });
        Some((
            tab.webview,
            was_active,
            next,
            empty,
            strip_empty,
            visible_empty,
            last_window,
            discarding,
            window,
            remembered,
            drop_dock,
        ))
    });
    let Some((
        label,
        was_active,
        next,
        empty,
        strip_empty,
        visible_empty,
        last_window,
        discarding,
        window,
        remembered,
        drop_dock,
    )) = result
    else {
        return Ok(None);
    };
    crate::thumbnails::forget(id);
    if drop_dock {
        close_devtools(app, &window);
    }
    if empty || strip_empty {
        retire_webview(app, label);
        // The caller closes a window that just lost its last tab, after the
        // closed entry is recorded. A replacement tab would keep it open.
        let close_window =
            visible_empty && !discarding && crate::settings::get(app).close_window_with_last_tab;
        if !close_window {
            if last_window || !empty {
                create_tab_on(app, &window, None, false, None)?;
            } else {
                emit_tabs(app);
            }
        }
        return Ok(remembered);
    }
    let ensured = if was_active {
        match next {
            Some(next) => ensure_webview(app, next),
            None => Ok(()),
        }
    } else {
        Ok(())
    };
    // Move the replacement on screen before the closed view is destroyed.
    place_pages(app, &window, was_active);
    retire_webview(app, label);
    ensured?;
    emit_tabs(app);
    if was_active {
        apply_device_chrome(app, &window);
        focus_active(app, &window);
    }
    Ok(remembered)
}

/// Closes every selected tab. A single selection closes the active tab.
pub fn close_selected(app: &AppHandle) -> Result<(), String> {
    let window = focused_window(app);
    let (ids, active) = with_state(app, |state| {
        (
            state.selection_in_order(Some(&window)),
            state.active_of(&window),
        )
    });
    let targets = if ids.len() > 1 {
        ids
    } else {
        active.into_iter().collect()
    };
    let mut order: Vec<u32> = targets
        .iter()
        .copied()
        .filter(|id| Some(*id) != active)
        .collect();
    if let Some(id) = active.filter(|id| targets.contains(id)) {
        order.push(id);
    }
    if order.len() <= 1 {
        return match order.first() {
            Some(id) => close_tab(app, *id),
            None => Ok(()),
        };
    }
    let entry = close_many(app, &order, "batch", None)?;
    crate::undo::offer_closed(app, &window, entry);
    Ok(())
}

pub fn close_other_tabs(app: &AppHandle, id: u32) -> Result<(), String> {
    let ids: Vec<u32> = with_state(app, |state| {
        let Some(window) = state.tab_window(id) else {
            return Vec::new();
        };
        state
            .strip_indexes(&window)
            .into_iter()
            .map(|index| &state.tabs[index])
            .filter(|tab| tab.info.id != id && !tab.info.pinned)
            .map(|tab| tab.info.id)
            .collect()
    });
    activate(app, id)?;
    let window = with_state(app, |state| state.tab_window(id)).unwrap_or_else(|| WINDOW.into());
    let entry = close_many(app, &ids, "batch", None)?;
    crate::undo::offer_closed(app, &window, entry);
    Ok(())
}

pub fn close_tabs_to_right(app: &AppHandle, id: u32) -> Result<(), String> {
    let ids: Vec<u32> = with_state(app, |state| {
        let Some(window) = state.tab_window(id) else {
            return Vec::new();
        };
        let strip = state.strip_indexes(&window);
        let Some(local) = strip
            .iter()
            .position(|index| state.tabs[*index].info.id == id)
        else {
            return Vec::new();
        };
        strip
            .into_iter()
            .skip(local + 1)
            .map(|index| &state.tabs[index])
            .filter(|tab| !tab.info.pinned)
            .map(|tab| tab.info.id)
            .collect()
    });
    let window = with_state(app, |state| state.tab_window(id)).unwrap_or_else(|| WINDOW.into());
    let entry = close_many(app, &ids, "batch", None)?;
    crate::undo::offer_closed(app, &window, entry);
    Ok(())
}

pub fn reopen_closed(app: &AppHandle) -> Result<Option<u32>, String> {
    restore_closed(app, None)
}

/// Toast text for a closed entry, such as `Closed group "Work"` or `Closed 4 tabs`.
pub fn closed_summary(app: &AppHandle, id: u32) -> Option<String> {
    with_state(app, |state| {
        let entry = state.closed.iter().find(|entry| entry.id == id)?;
        let count = entry.tabs.len();
        let tabs = if count == 1 {
            "1 tab".to_string()
        } else {
            format!("{count} tabs")
        };
        Some(match &entry.group {
            Some(group) if !group.name.trim().is_empty() => {
                format!(
                    "Closed group \u{201c}{}\u{201d} ({tabs})",
                    group.name.trim()
                )
            }
            Some(_) => format!("Closed a group of {tabs}"),
            None => format!("Closed {tabs}"),
        })
    })
}

/// Recently closed tabs and groups, newest first.
pub fn recently_closed(app: &AppHandle) -> Vec<ClosedEntry> {
    with_state(app, |state| state.closed.iter().rev().cloned().collect())
}

/// Opens a recently closed entry again. `None` takes the newest. A group comes back as a group.
/// Returns the first tab it opened.
pub fn restore_closed(app: &AppHandle, id: Option<u32>) -> Result<Option<u32>, String> {
    let Some(entry) = with_state(app, |state| state.take_closed(id)) else {
        return Ok(None);
    };
    let windows = browser_labels(app);
    let focused = focused_window(app);
    let mut opened = Vec::new();
    let many = entry.tabs.len() > 1;
    for (position, closed) in entry.tabs.iter().enumerate() {
        let url = resolve(app, &closed.url);
        let window = if windows.iter().any(|label| label == &closed.window) {
            closed.window.clone()
        } else {
            focused.clone()
        };
        let id = open(
            app,
            OpenTab {
                index: Some(closed.index),
                pinned: closed.pinned && entry.group.is_none(),
                title: Some(closed.title.clone()),
                background: many && position > 0,
                lazy: many && position > 0,
                window,
                ..OpenTab::new(url)
            },
        )?;
        if closed.favicon.is_some() {
            let favicon = closed.favicon.clone();
            update(app, id, |tab| tab.info.favicon = favicon);
        }
        opened.push(id);
    }
    if let Some(group) = entry.group.filter(|_| !opened.is_empty()) {
        let container = if crate::privacy::known_container(app, &group.container) {
            group.container
        } else {
            String::new()
        };
        with_state(app, |state| {
            let Some(window) = opened.first().and_then(|id| state.tab_window(*id)) else {
                return;
            };
            let id = state.next_group;
            state.next_group += 1;
            state.groups.push(TabGroup {
                id,
                name: group.name,
                color: group_color(&group.color),
                collapsed: false,
                window,
                container: container.clone(),
            });
            for tab in &opened {
                if let Some(tab) = state.tab_mut(*tab) {
                    tab.info.group_id = Some(id);
                }
            }
            state.normalize_groups();
        });
        if !container.is_empty() {
            for id in &opened {
                rebuild_page(app, *id)?;
            }
        }
    }
    emit_tabs(app);
    Ok(opened.first().copied())
}

/// Recently closed entries to keep in the session file.
pub fn closed_for_session(app: &AppHandle) -> Vec<ClosedEntry> {
    with_state(app, |state| state.closed.clone())
}

/// Puts the saved recently closed list back. Ids are renumbered.
pub fn restore_closed_list(app: &AppHandle, entries: Vec<ClosedEntry>) {
    with_state(app, |state| {
        for entry in entries {
            let tabs: Vec<ClosedTab> = entry
                .tabs
                .into_iter()
                .filter(|tab| !tab.url.trim().is_empty())
                .collect();
            let kind = match entry.kind.as_str() {
                "group" if entry.group.is_some() => "group",
                _ if tabs.len() > 1 => "batch",
                _ => "tab",
            };
            let group = if kind == "group" { entry.group } else { None };
            if state.push_closed(kind, group, tabs).is_some()
                && let Some(last) = state.closed.last_mut()
                && entry.closed_at > 0
            {
                last.closed_at = entry.closed_at;
            }
        }
    });
}

/// Runs `script` in every open tab whose page origin is `origin` (`https://example.com`).
pub fn eval_on_origin(app: &AppHandle, origin: &str, script: &str) {
    if origin.is_empty() || script.is_empty() || app.try_state::<Tabs>().is_none() {
        return;
    }
    let labels = with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter(|tab| crate::paths::http_origin(&tab.info.url).as_deref() == Some(origin))
            .filter_map(|tab| tab.webview.clone())
            .collect::<Vec<_>>()
    });
    for label in labels {
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.eval(script);
        }
    }
}

pub fn page_view(app: &AppHandle, id: u32) -> Option<Webview> {
    let label = page_label(app, id)?;
    app.get_webview(&label)
}

pub fn page_label(app: &AppHandle, id: u32) -> Option<String> {
    with_state(app, |state| {
        state.tab_mut(id).and_then(|tab| tab.webview.clone())
    })
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_load(app: &AppHandle, id: u32, url: &str, loading: bool, finished: bool) {
    if url.is_empty() {
        return;
    }
    let display = paths::display_url(app, url);
    update(app, id, |tab| {
        if !display.is_empty() {
            tab.info.url = display;
        }
        tab.info.loading = loading && !finished;
        if finished {
            tab.painted = true;
            tab.blank = false;
            tab.blank_next = false;
            tab.info.loading = false;
            tab.info.progress = 100;
            tab.info.failure = None;
        }
    });
    if finished {
        remember_visit(app, id);
        if let Some(window) = tab_window_label(app, id) {
            place_pages(app, &window, false);
        }
    }
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_loading(app: &AppHandle, id: u32, loading: bool) {
    update(app, id, |tab| tab.info.loading = loading);
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_title(app: &AppHandle, id: u32, title: &str) {
    let stored = if title.trim().is_empty() {
        tab_page_url(app, id).unwrap_or_default()
    } else {
        title.to_string()
    };
    update(app, id, |tab| {
        tab.title_ready = true;
        tab.info.title = stored.clone();
    });
    if let Some(url) = tab_page_url(app, id) {
        history::set_title(app, &url, &stored);
    }
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_progress(app: &AppHandle, id: u32, progress: u8) {
    update(app, id, |tab| tab.info.progress = progress);
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_history(app: &AppHandle, id: u32, back: bool, forward: bool) {
    update_history(app, id, back, forward);
}

#[cfg_attr(not(feature = "page-engine-cef"), allow(dead_code))]
pub(crate) fn note_engine_failure(app: &AppHandle, id: u32, url: &str, code: &str, detail: &str) {
    let url = if url.is_empty() {
        tab_page_url(app, id).unwrap_or_default()
    } else {
        url.to_string()
    };
    update(app, id, |tab| {
        tab.info.loading = false;
        tab.painted = false;
        tab.info.failure = Some(TabFailure {
            kind: "other".into(),
            url: url.clone(),
            code: code.into(),
            detail: detail.into(),
        });
    });
    if let Some(window) = tab_window_label(app, id) {
        place_pages(app, &window, false);
    }
}

/// The page view exists, has drawn, and is not asleep or showing a failure, so it can be captured.
pub fn capturable(app: &AppHandle, id: u32) -> bool {
    with_state(app, |state| {
        state.tabs.iter().any(|tab| {
            tab.info.id == id
                && tab.webview.is_some()
                && tab.painted
                && !tab.hidden
                && !tab.info.sleeping
                && tab.info.failure.is_none()
        })
    })
}

/// A page the status bar should describe. Shown pages are on screen, including both sides of a split.
#[derive(Clone)]
pub struct StatusPageTarget {
    pub id: u32,
    pub url: String,
    pub shown: bool,
}

/// On-screen pages, plus each window's active tab when it is not on screen yet.
pub fn status_targets(app: &AppHandle) -> Vec<StatusPageTarget> {
    with_state(app, |state| {
        let shown: Vec<String> = state
            .windows
            .iter()
            .flat_map(|chrome| chrome.shown.iter().map(|(label, _)| label.clone()))
            .collect();
        let actives: Vec<u32> = state
            .windows
            .iter()
            .filter_map(|chrome| chrome.active)
            .collect();
        let mut pages = Vec::new();
        let mut seen = HashSet::new();
        for label in shown {
            let Some(tab) = state
                .tabs
                .iter()
                .find(|tab| tab.webview.as_deref() == Some(label.as_str()))
            else {
                continue;
            };
            if seen.insert(tab.info.id) {
                pages.push(StatusPageTarget {
                    id: tab.info.id,
                    url: tab.info.url.clone(),
                    shown: true,
                });
            }
        }
        for id in actives {
            if !seen.insert(id) {
                continue;
            }
            let Some(tab) = state.tabs.iter().find(|tab| tab.info.id == id) else {
                continue;
            };
            pages.push(StatusPageTarget {
                id,
                url: tab.info.url.clone(),
                shown: false,
            });
        }
        pages
    })
}

pub fn open_page_urls(app: &AppHandle) -> Vec<(u32, String)> {
    with_state(app, |state| {
        state
            .tabs
            .iter()
            .map(|tab| (tab.info.id, tab.info.url.clone()))
            .collect()
    })
}

struct BookmarksTarget {
    folder: Option<String>,
}

/// `ce://bookmarks` and `ce://bookmarks?folder=...`. Other addresses are `None`.
fn bookmarks_target(url: &str) -> Option<BookmarksTarget> {
    let rest = url.strip_prefix(paths::BOOKMARKS)?;
    if rest.is_empty() {
        return Some(BookmarksTarget { folder: None });
    }
    let query = rest.strip_prefix('?')?;
    let folder = query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "folder" && !value.is_empty()).then(|| value.to_string())
    });
    Some(BookmarksTarget { folder })
}

/// Loads the window's bookmarks page in the background when it does not have one yet.
/// A bookmarks tab already in the window is adopted, including one restored from the session.
pub fn ensure_bookmarks_host(app: &AppHandle, window: &str) -> Result<(), String> {
    let existing = with_state(app, |state| state.resident_bookmarks(window));
    if existing.is_none() {
        preload_new_tab(app, window);
    }
    if let Some(id) = existing {
        let needs_view = with_state(app, |state| {
            state
                .index_of(id)
                .is_some_and(|index| state.tabs[index].webview.is_none())
        });
        if needs_view {
            ensure_webview(app, id)?;
        }
        return Ok(());
    }
    let adopted = with_state(app, |state| {
        state
            .tabs
            .iter()
            .find(|tab| tab.info.window == window && bookmarks_target(&tab.info.url).is_some())
            .map(|tab| tab.info.id)
    });
    if let Some(id) = adopted {
        with_state(app, |state| {
            if let Some(chrome) = state.chrome_mut(window) {
                chrome.bookmarks = Some(id);
            }
        });
        let needs_view = with_state(app, |state| {
            state
                .index_of(id)
                .is_some_and(|index| state.tabs[index].webview.is_none())
        });
        if needs_view {
            ensure_webview(app, id)?;
        }
        return Ok(());
    }
    let url = paths::internal_url(app, "bookmarks");
    let id = open(
        app,
        OpenTab {
            background: true,
            window: window.to_string(),
            keep_bookmarks: true,
            shelf: true,
            ..OpenTab::new(url)
        },
    )?;
    with_state(app, |state| {
        if let Some(chrome) = state.chrome_mut(window) {
            chrome.bookmarks = Some(id);
        }
    });
    Ok(())
}

/// Shows the resident bookmarks page. `folder` selects that folder in the page.
pub fn reveal_bookmarks(
    app: &AppHandle,
    window: &str,
    folder: Option<&str>,
) -> Result<u32, String> {
    ensure_bookmarks_host(app, window)?;
    let id = with_state(app, |state| state.resident_bookmarks(window))
        .ok_or("Bookmarks is not ready.")?;
    let moved = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        let moved = tab.info.window != window;
        tab.shelf = false;
        tab.info.window = window.to_string();
        tab.applied_bounds = None;
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            tab.info.url = format!("{}?folder={folder}", paths::BOOKMARKS);
        }
        Some(moved)
    })
    .unwrap_or(false);
    if moved {
        with_state(app, |state| {
            state.relocate(id, usize::MAX);
        });
    }
    activate(app, id)?;
    show_bookmarks_folder(app, id, folder);
    Ok(id)
}

fn show_bookmarks_folder(app: &AppHandle, id: u32, folder: Option<&str>) {
    let Some(folder) = folder.filter(|folder| !folder.is_empty()) else {
        return;
    };
    let hash = format!("#/bookmarks?folder={folder}");
    let painted = with_state(app, |state| {
        state
            .index_of(id)
            .is_some_and(|index| state.tabs[index].painted)
    });
    let Some(webview) = page_view(app, id) else {
        return;
    };
    if painted {
        let _ = webview.eval(hash_script(&hash));
        return;
    }
    let url = paths::internal_url(app, &format!("bookmarks?folder={folder}"));
    let _ = webview.navigate(url);
}

/// Swaps a painted React page to `hash` without a reload or a history entry.
fn hash_script(hash: &str) -> String {
    let hash = serde_json::to_string(hash).unwrap_or_else(|_| "\"#/\"".to_string());
    format!(
        "history.replaceState(null,\"\",{hash});window.dispatchEvent(new HashChangeEvent(\"hashchange\"));"
    )
}

/// Parks the resident bookmarks page without destroying its webview.
fn shelf_bookmarks(app: &AppHandle, id: u32) -> Result<(), String> {
    let already = with_state(app, |state| {
        state
            .index_of(id)
            .is_some_and(|index| state.tabs[index].shelf)
    });
    if already {
        return Ok(());
    }
    let plan = with_state(app, |state| {
        let (window, local) = state.local_index(id)?;
        state.end_split_with(id);
        if let Some(tab) = state.tab_mut(id) {
            tab.shelf = true;
            tab.info.group_id = None;
        }
        let was_active = state.active_of(&window) == Some(id);
        if was_active {
            let indexes = state.strip_indexes(&window);
            let next = indexes
                .get(local)
                .or_else(|| {
                    local
                        .checked_sub(1)
                        .and_then(|previous| indexes.get(previous))
                })
                .map(|tab_index| state.tabs[*tab_index].info.id);
            state.set_window_active(&window, next);
        }
        state.forget_tab(id, &window);
        let next = state.active_of(&window);
        let strip_empty = state.strip_indexes(&window).is_empty();
        Some((window, was_active, next, strip_empty))
    });
    let Some((window, was_active, next, strip_empty)) = plan else {
        return Ok(());
    };
    if strip_empty {
        create_tab_on(app, &window, None, false, None)?;
    } else if was_active {
        if let Some(next) = next {
            ensure_webview(app, next)?;
        }
        place_pages(app, &window, true);
        focus_active(app, &window);
    } else {
        place_pages(app, &window, false);
    }
    emit_tabs(app);
    Ok(())
}

/// Opens `url` where the bookmarks tab sits, and parks the bookmarks page again.
fn leave_bookmarks(app: &AppHandle, id: u32, url: Url) -> Result<(), String> {
    let (window, local) =
        with_state(app, |state| state.local_index(id)).ok_or("That tab is no longer open.")?;
    open(
        app,
        OpenTab {
            index: Some(local),
            window,
            ..OpenTab::new(url)
        },
    )?;
    shelf_bookmarks(app, id)?;
    Ok(())
}

pub fn navigate(app: &AppHandle, id: u32, input: &str) -> Result<(), String> {
    navigate_with(app, id, input, false)
}

/// Loads `input` and leaves this `http` site on `http` for the rest of the session.
pub fn navigate_allowing_http(app: &AppHandle, id: u32, input: &str) -> Result<(), String> {
    navigate_with(app, id, input, true)
}

fn navigate_with(app: &AppHandle, id: u32, input: &str, allow_http: bool) -> Result<(), String> {
    navigate_resolved(app, id, resolve(app, input), allow_http)
}

fn navigate_resolved(app: &AppHandle, id: u32, url: Url, allow_http: bool) -> Result<(), String> {
    allow_restore_download(app, id);
    let display = paths::display_url(app, url.as_str());
    if let Some(target) = bookmarks_target(&display) {
        let window =
            with_state(app, |state| state.tab_window(id)).unwrap_or_else(|| focused_window(app));
        reveal_bookmarks(app, &window, target.folder.as_deref())?;
        return Ok(());
    }
    if with_state(app, |state| state.is_resident_bookmarks(id)) {
        return leave_bookmarks(app, id, url);
    }
    crate::automation::recorder::note_navigate(app, id, &display);
    // ce:// pages share one document and differ only in the hash. WebView2 reports no load for
    // a hash change, so marking one as loading would leave the tab parked and spinning.
    let opening_zoom = page_zoom_for(app, &display);
    let current = with_state(app, |state| {
        state.tab_mut(id).map(|tab| tab.info.url.clone())
    });
    let in_page = current.as_ref().is_some_and(|current| {
        url.fragment().is_some() && same_document(resolve(app, current).as_str(), url.as_str())
    });
    let label = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if !same_document(&tab.info.url, &display) {
            crate::page_errors::note_leaving(id, &tab.info.url);
            let page = |address: &str| address.split(['?', '#']).next().unwrap_or("").to_string();
            if !in_page || page(&tab.info.url) != page(&display) {
                tab.title_ready = false;
            }
            // A failed page is parked once the failure is cleared. A page already on screen
            // stays up, so a search or a link does not uncover the full-page loader.
            tab.blank_next = tab.info.failure.is_some() && tab.painted && !in_page;
            // The address is written before the load event, so the load handler sees no
            // change and would keep the previous site's zoom. Pick the new site's zoom now.
            if let Some(zoom) =
                zoom_for_navigation(&tab.info.url, &display, tab.info.zoom, opening_zoom)
            {
                tab.info.zoom = zoom;
            }
        }
        tab.info.url = display.clone();
        tab.info.loading = !in_page || tab.webview.is_none();
        if tab.webview.is_none() {
            tab.pending_url = Some(url.clone());
        }
        Some(tab.webview.clone())
    })
    .ok_or("That tab is no longer open.")?;
    if allow_http && url.scheme() == "http" {
        crate::privacy::allow_http_navigation(&url);
    }
    if crate::engine::hosts_remote() {
        let hosted = label.as_deref().is_some_and(crate::engine::is_hosted_label);
        let remote = crate::engine::is_remote_url(&url);
        if remote && !hosted {
            if let Some(existing) = label.clone() {
                retire_webview(app, Some(existing));
            }
            with_state(app, |state| {
                if let Some(tab) = state.tab_mut(id) {
                    tab.webview = Some(crate::engine::hosted_label(id));
                    tab.painted = false;
                }
            });
            if let Err(error) =
                crate::engine::open(app, id, &crate::engine::hosted_label(id), url.clone())
            {
                with_state(app, |state| {
                    if let Some(tab) = state.tab_mut(id) {
                        tab.webview = None;
                        tab.pending_url = Some(url);
                        tab.info.loaded = false;
                        tab.info.loading = false;
                    }
                });
                return Err(error);
            }
            emit_tabs(app);
            return Ok(());
        }
        if hosted && !remote {
            crate::engine::close(app, id);
            with_state(app, |state| {
                if let Some(tab) = state.tab_mut(id) {
                    tab.webview = None;
                    tab.pending_url = Some(url.clone());
                    tab.painted = false;
                    tab.info.loaded = false;
                }
            });
            ensure_webview(app, id)?;
            emit_tabs(app);
            return Ok(());
        }
    }
    if crate::engine::is_remote_url(&url)
        || label.as_deref().is_some_and(crate::engine::is_hosted_label)
    {
        crate::engine::navigate(app, id, &url)?;
        emit_tabs(app);
        return Ok(());
    }
    navigate_webview(app, id, url)?;
    emit_tabs(app);
    Ok(())
}

pub(crate) fn navigate_webview(app: &AppHandle, id: u32, url: Url) -> Result<(), String> {
    let display = paths::display_url(app, url.as_str());
    let label = page_label(app, id);
    match label.and_then(|label| app.get_webview(&label)) {
        Some(webview) => {
            if let Err(error) = webview.navigate(url) {
                let window = with_state(app, |state| {
                    let tab = state.tab_mut(id)?;
                    tab.blank = false;
                    tab.blank_next = false;
                    Some(tab.info.window.clone())
                });
                if let Some(window) = window {
                    place_pages(app, &window, false);
                }
                return Err(error.to_string());
            }
            if display != paths::NEW_TAB {
                let _ = webview.set_focus();
            }
            Ok(())
        }
        None => ensure_webview(app, id),
    }
}

pub fn go_back(app: &AppHandle, id: u32) {
    if crate::engine::tab_is_remote(app, id) || crate::engine::owns(app, id) {
        crate::engine::back(app, id);
        return;
    }
    history_move(app, id, true);
}

pub fn go_forward(app: &AppHandle, id: u32) {
    if crate::engine::tab_is_remote(app, id) || crate::engine::owns(app, id) {
        crate::engine::forward(app, id);
        return;
    }
    history_move(app, id, false);
}

/// Back and Forward while a link has not committed cancel that load and stay on the page
/// that is still showing. WebView2's own GoBack would leave that page and report the
/// cancelled load as a dropped connection.
pub(crate) fn history_move(app: &AppHandle, id: u32, back: bool) {
    let Some(webview) = page_view(app, id) else {
        return;
    };
    let app = app.clone();
    let page = webview.clone();
    // The choice and the WebView2 call run together on the webview thread. A commit
    // cannot land between them and turn a cancel into a history step.
    webview2::on_core(&webview, move |_| {
        if let crate::page_errors::HistoryInterrupt::Stay(previous) =
            crate::page_errors::interrupt_history(id)
        {
            webview2::stop(&page);
            restore_cancelled_navigation(&app, id, &previous);
            return;
        }
        if back {
            webview2::go_back(&page);
        } else {
            webview2::go_forward(&page);
        }
    });
}

pub fn stop(app: &AppHandle, id: u32) {
    if crate::engine::tab_is_remote(app, id) || crate::engine::owns(app, id) {
        crate::engine::stop(app, id);
        return;
    }
    stop_page(app, id);
}

pub(crate) fn stop_page(app: &AppHandle, id: u32) {
    let Some(webview) = page_view(app, id) else {
        return;
    };
    let app = app.clone();
    let page = webview.clone();
    webview2::on_core(&webview, move |_| {
        if let crate::page_errors::HistoryInterrupt::Stay(previous) =
            crate::page_errors::interrupt_history(id)
        {
            webview2::stop(&page);
            restore_cancelled_navigation(&app, id, &previous);
            return;
        }
        webview2::stop(&page);
    });
}

/// The next loads of a pinned tab are not history. A click or a typed address clears it.
fn quiet_pinned_history(app: &AppHandle, id: u32) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id)
            && tab.info.pinned
        {
            tab.history_quiet = true;
        }
    });
}

pub fn reload(app: &AppHandle, id: u32) -> Result<(), String> {
    allow_restore_download(app, id);
    quiet_pinned_history(app, id);
    if crate::engine::tab_is_remote(app, id) || crate::engine::owns(app, id) {
        return crate::engine::reload(app, id);
    }
    reload_webview(app, id)
}

pub(crate) fn reload_webview(app: &AppHandle, id: u32) -> Result<(), String> {
    match page_view(app, id) {
        Some(webview) => webview.reload().map_err(|error| error.to_string()),
        None => activate(app, id),
    }
}

pub fn clear_site_cache(app: &AppHandle, id: u32) -> Result<(), String> {
    crate::engine::reject_hosted(app, id, "Clearing a site cache")?;
    let url = with_state(app, |state| {
        state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .map(|tab| tab.info.url.clone())
    })
    .ok_or("That tab is no longer open.")?;
    let origin = paths::http_origin(&url).ok_or("This page has no site cache to clear.")?;
    let webview = page_view(app, id).ok_or("This page is not loaded yet.")?;
    webview2::clear_site_cache(&webview, &origin)
}

pub fn move_tab(app: &AppHandle, id: u32, to: usize) {
    let moved = with_state(app, |state| state.relocate(id, to));
    if moved {
        emit_tabs(app);
    }
}

#[derive(Clone)]
enum PinBind {
    /// An open tab already stands for this pin.
    Tab(u32),
    /// Another saved pin already claimed that same address.
    Duplicate,
    /// Nothing open matches, so the pin should be created.
    Missing,
}

/// Pairs each saved pin with an open tab in `window`. See `paths::match_pins`.
fn bind_pins(state: &TabsState, window: &str, pins: &[String]) -> Vec<PinBind> {
    let mut candidates: Vec<&Tab> = state
        .tabs
        .iter()
        .filter(|tab| tab.info.window == window)
        .collect();
    candidates.sort_by_key(|tab| tab.info.id);
    let open: Vec<(&str, bool)> = candidates
        .iter()
        .map(|tab| (tab.info.url.as_str(), tab.info.pinned))
        .collect();
    paths::match_pins(pins, &open)
        .into_iter()
        .map(|found| match found {
            paths::PinMatch::Open(at) => PinBind::Tab(candidates[at].info.id),
            paths::PinMatch::Duplicate => PinBind::Duplicate,
            paths::PinMatch::Missing => PinBind::Missing,
        })
        .collect()
}

fn pinned_local(state: &TabsState, window: &str, id: u32) -> Option<usize> {
    state.strip_indexes(window).iter().position(|global| {
        let tab = &state.tabs[*global];
        tab.info.id == id && tab.info.pinned
    })
}

/// Opens settings pins that were closed, lines the saved pins up in list order, and reloads the ones already open.
pub fn restore_saved_pins(app: &AppHandle, window: &str) -> Result<(), String> {
    let pins = settings::get(app).pinned_tabs;
    let (bound, refresh) = with_state(app, |state| {
        let bound = bind_pins(state, window, &pins);
        let refresh = state.tabs.iter()
            .filter(|tab| tab.info.window == window && tab.info.pinned)
            .map(|tab| tab.info.id)
            .collect::<Vec<_>>();
        (bound, refresh)
    });
    let mut next_local = 0usize;
    let mut targets = HashMap::new();
    for (index, pin) in pins.iter().enumerate() {
        match bound.get(index) {
            Some(PinBind::Tab(id)) => {
                let id = *id;
                let local = with_state(app, |state| pinned_local(state, window, id));
                if let Some(local) = local {
                    if local != next_local {
                        move_tab(app, id, next_local);
                    }
                    next_local += 1;
                }
                targets.insert(id, pin.as_str());
            }
            Some(PinBind::Missing) => {
                let url = resolve(app, pin);
                open(
                    app,
                    OpenTab {
                        background: true,
                        index: Some(next_local),
                        pinned: true,
                        window: window.to_string(),
                        history_quiet: true,
                        ..OpenTab::new(url)
                    },
                )?;
                next_local += 1;
            }
            _ => {}
        }
    }
    let mut result = Ok(());
    for id in refresh {
        result = result.and(refresh_pinned_tab(app, id, targets.get(&id).copied()));
    }
    result
}

/// Reset saved pins to their target. Manual pins reload their current page.
fn refresh_pinned_tab(app: &AppHandle, id: u32, pin: Option<&str>) -> Result<(), String> {
    let target = pin.map(|pin| resolve(app, pin));
    let display = target.as_ref().map(|url| paths::display_url(app, url.as_str()));
    quiet_pinned_history(app, id);
    let plan = with_state(app, |state| {
        let tab = state.tab_mut(id).filter(|tab| tab.info.pinned)?;
        let changed = display.as_ref().is_some_and(|url| *url != tab.info.url);
        if tab.webview.is_none() {
            if let Some(url) = display {
                if changed {
                    tab.info.title.clone_from(&url);
                    tab.title_ready = false;
                }
                tab.info.url = url;
                tab.pending_url = target.clone();
            }
        }
        Some((tab.webview.is_none(), changed))
    });
    let Some((needs_view, changed)) = plan else {
        return Ok(());
    };
    ready_pinned(app, id);
    if needs_view {
        return Ok(());
    }
    if let Some(url) = target.filter(|_| changed) {
        return navigate_resolved(app, id, url, false);
    }
    reload(app, id)
}

impl TabsState {
    fn relocate(&mut self, id: u32, to: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let window = self.tabs[from].info.window.clone();
        let mut tab = self.tabs.remove(from);
        let owned = self.strip_indexes(&window).len();
        let pinned_count = self.pinned_count_of(&window);
        let local = if tab.info.pinned {
            to.min(pinned_count)
        } else {
            to.clamp(pinned_count, owned)
        };
        let index = self.global_index_of(&window, local);
        if !tab.info.pinned {
            let strip = self.strip_indexes(&window);
            let before = local
                .checked_sub(1)
                .and_then(|at| strip.get(at))
                .and_then(|at| self.tabs[*at].info.group_id);
            let after = strip.get(local).and_then(|at| self.tabs[*at].info.group_id);
            tab.info.group_id = match (before, after) {
                (Some(before), Some(after)) if before == after => Some(before),
                _ if tab.info.group_id.is_some()
                    && (tab.info.group_id == before || tab.info.group_id == after) =>
                {
                    tab.info.group_id
                }
                _ => None,
            };
        }
        self.tabs.insert(index, tab);
        self.normalize_groups();
        true
    }
}

pub fn set_pinned(app: &AppHandle, id: u32, pinned: bool) {
    let changed = with_state(app, |state| {
        let from = state.index_of(id)?;
        if pinned {
            state.end_split_with(id);
        }
        let window = state.tabs[from].info.window.clone();
        let mut tab = state.tabs.remove(from);
        tab.info.pinned = pinned;
        if pinned {
            tab.info.group_id = None;
        }
        let local = state.pinned_count_of(&window);
        let to = state.global_index_of(&window, local);
        state.tabs.insert(to, tab);
        state.normalize_groups();
        Some(window)
    });
    if let Some(window) = changed {
        if pinned {
            ready_pinned(app, id);
        }
        place_pages(app, &window, true);
        emit_tabs(app);
    }
}

/// Wakes every pinned tab that was suspended. A pinned tab with no page view yet loads too, one per
/// call and only while no page is loading: each new page view holds up the window while it is built.
pub fn wake_pinned(app: &AppHandle) {
    let (sleeping, missing) = with_state(app, |state| {
        let sleeping: Vec<u32> = state
            .tabs
            .iter()
            .filter(|tab| tab.info.pinned && tab.webview.is_some())
            .filter(|tab| tab.info.sleeping || tab.hidden)
            .map(|tab| tab.info.id)
            .collect();
        let missing = if state.page_loading() {
            None
        } else {
            state.unloaded_pin(&[])
        };
        (sleeping, missing)
    });
    let mut changed = false;
    for id in sleeping.into_iter().chain(missing) {
        changed |= ready_pinned(app, id);
    }
    if changed {
        emit_tabs(app);
    }
}

/// Restored tabs start without a page view so the window opens at once. After the selected page
/// has had its turn, the others load in the background, one at a time, and stay unfocused.
fn load_restored_later(app: &AppHandle, ids: Vec<u32>) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PIN_LOAD_DELAY);
        let pending = with_state(&app, |state| {
            let mut here = Vec::new();
            for id in ids {
                let Some(index) = state.index_of(id) else {
                    continue;
                };
                let tab = &state.tabs[index];
                if tab.webview.is_some() || tab.shelf || tab.hold_download {
                    continue;
                }
                    here.push(id);
            }
            here
        });
        for id in pending {
            wait_for_quiet(&app);
            let still = with_state(&app, |state| {
                state.index_of(id).is_some_and(|index| {
                    let tab = &state.tabs[index];
                    tab.info.window == WINDOW && tab.webview.is_none() && !tab.hold_download && !tab.shelf
                })
            });
            if !still {
                continue;
            }
            // Leave menus open. This tab is not being selected.
            if open_page_view(&app, id, false).is_ok() {
                emit_tabs(&app);
            }
            std::thread::sleep(PIN_LOAD_GAP);
        }
    });
}

/// Waits while a popup is open, since building a page view closes it, and while a page is still
/// loading, up to `PIN_LOAD_WAIT`.
fn wait_for_quiet(app: &AppHandle) {
    let started = Instant::now();
    loop {
        let popup = crate::popup::any_open(app);
        let loading = with_state(app, |state| state.page_loading());
        if !popup && (!loading || started.elapsed() >= PIN_LOAD_WAIT) {
            return;
        }
        std::thread::sleep(PIN_QUIET_POLL);
    }
}

/// A pinned tab keeps its page view and comes back if it was suspended.
fn ready_pinned(app: &AppHandle, id: u32) -> bool {
    let plan = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if !tab.info.pinned {
            return None;
        }
        let needs_view = tab.webview.is_none();
        let sleeping = tab.info.sleeping || tab.hidden;
        if !needs_view && !sleeping {
            return None;
        }
        if sleeping {
            tab.hidden = false;
            tab.info.sleeping = false;
            tab.info.sleep_saved = 0;
        }
        Some((tab.webview.clone(), needs_view, sleeping))
    });
    let Some((label, needs_view, sleeping)) = plan else {
        return false;
    };
    if sleeping {
        if let Some(webview) = label.and_then(|label| app.get_webview(&label)) {
            webview2::wake(&webview);
        }
    }
    if needs_view {
        let _ = ensure_webview(app, id);
    }
    true
}

pub fn duplicate_tab(app: &AppHandle, id: u32) -> Result<u32, String> {
    let (url, index, window, group) = with_state(app, |state| {
        let (window, local) = state.local_index(id)?;
        let tab = &state.tabs[state.index_of(id)?];
        Some((
            tab.info.url.clone(),
            local,
            window,
            tab.info.group_id,
        ))
    })
    .ok_or("That tab is no longer open.")?;
    let url = resolve(app, &url);
    open(
        app,
        OpenTab {
            index: Some(index + 1),
            window,
            group,
            ..OpenTab::new(url)
        },
    )
}

pub fn cycle(app: &AppHandle, step: isize) -> Result<(), String> {
    let window = focused_window(app);
    let next = with_state(app, |state| {
        let indexes = state.strip_indexes(&window);
        let count = indexes.len() as isize;
        if count == 0 {
            return None;
        }
        let current = state
            .active_of(&window)
            .and_then(|id| {
                indexes
                    .iter()
                    .position(|index| state.tabs[*index].info.id == id)
            })
            .unwrap_or(0) as isize;
        let index = indexes[(current + step).rem_euclid(count) as usize];
        Some(state.tabs[index].info.id)
    });
    match next {
        Some(id) => activate(app, id),
        None => Ok(()),
    }
}

/// Presses of Ctrl+Tab this close together walk one frozen most-recent-first list, so holding
/// Ctrl and tapping Tab reaches older tabs instead of bouncing between the last two.
const RECENT_CYCLE_WINDOW: Duration = Duration::from_millis(1500);

struct RecentCycle {
    window: String,
    order: Vec<u32>,
    index: usize,
    at: Instant,
}

static RECENT_CYCLE: Mutex<Option<RecentCycle>> = Mutex::new(None);

/// The window's current strip, most recently selected first.
pub fn recent_order(app: &AppHandle, window: &str) -> Vec<u32> {
    with_state(app, |state| {
        let active = state.active_of(window);
        let mut tabs: Vec<(u32, u64)> = state
            .strip_indexes(window)
            .into_iter()
            .map(|index| {
                (
                    state.tabs[index].info.id,
                    state.tabs[index].info.last_active,
                )
            })
            .collect();
        tabs.sort_by(|left, right| {
            (Some(right.0) == active)
                .cmp(&(Some(left.0) == active))
                .then(right.1.cmp(&left.1))
        });
        tabs.into_iter().map(|(id, _)| id).collect()
    })
}

/// Ctrl+Tab in recent-use order without the switcher.
pub fn cycle_recent(app: &AppHandle, step: isize) -> Result<(), String> {
    let window = focused_window(app);
    let target = {
        let mut cycle = RECENT_CYCLE.lock().expect("recent cycle");
        let continuing = cycle.as_ref().is_some_and(|cycle| {
            cycle.window == window && cycle.at.elapsed() < RECENT_CYCLE_WINDOW
        });
        if !continuing {
            *cycle = Some(RecentCycle {
                window: window.clone(),
                order: recent_order(app, &window),
                index: 0,
                at: Instant::now(),
            });
        }
        let cycle = cycle.as_mut().expect("recent cycle");
        let count = cycle.order.len() as isize;
        if count == 0 {
            return Ok(());
        }
        cycle.index = (cycle.index as isize + step).rem_euclid(count) as usize;
        cycle.at = Instant::now();
        cycle.order[cycle.index]
    };
    if with_state(app, |state| state.index_of(target).is_none()) {
        *RECENT_CYCLE.lock().expect("recent cycle") = None;
        return cycle_recent(app, step);
    }
    activate(app, target)
}

/// `None` selects the last tab (Ctrl+9).
pub fn select_index(app: &AppHandle, index: Option<usize>) -> Result<(), String> {
    let window = focused_window(app);
    let id = with_state(app, |state| {
        let indexes = state.strip_indexes(&window);
        let global = match index {
            Some(index) => indexes.get(index).copied(),
            None => indexes.last().copied(),
        }?;
        Some(state.tabs[global].info.id)
    });
    match id {
        Some(id) => activate(app, id),
        None => Ok(()),
    }
}

/// `change` is `in`, `out` or `reset`.
/// Ctrl++, Ctrl+- and Ctrl+scroll all come through here, and so does the zoom menu.
pub fn zoom(app: &AppHandle, id: u32, change: &str) -> Result<f64, String> {
    let default_zoom = settings::get(app).page_zoom_factor();
    let next = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        let current = tab.info.zoom;
        let reset = if tab.info.url.starts_with(paths::INTERNAL_SCHEME) {
            1.0
        } else {
            default_zoom
        };
        let next = match change {
            "in" => ZOOM_LEVELS
                .iter()
                .copied()
                .find(|level| *level > current + 0.001),
            "out" => ZOOM_LEVELS
                .iter()
                .rev()
                .copied()
                .find(|level| *level < current - 0.001),
            _ => Some(reset),
        }
        .unwrap_or(current);
        Some((next, tab.info.url.clone()))
    })
    .ok_or("That tab is no longer open.")?;
    let (next, url) = next;
    // Saved before the webview is told, so a failed zoom call still keeps the site value.
    commit_page_zoom(app, id, next, &url, change == "reset");
    if crate::engine::tab_is_remote(app, id) || crate::engine::owns(app, id) {
        crate::engine::zoom(app, id, next)?;
    } else if let Some(webview) = page_view(app, id) {
        webview.set_zoom(next).map_err(|error| error.to_string())?;
    }
    emit_tabs(app);
    Ok(next)
}

/// WebView2 changed the zoom on its own (Ctrl+scroll or Ctrl+/- that the page handled).
/// A document load also forces 100%; that reset is not a zoom the user chose.
pub fn observe_controller_zoom(app: &AppHandle, id: u32, factor: f64) {
    if !factor.is_finite() || factor <= 0.0 {
        return;
    }
    if OBSERVING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _guard = ObserveGuard;
    let Some((current, url)) = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        Some((tab.info.zoom, tab.info.url.clone()))
    }) else {
        return;
    };
    // The document load puts the webview back to 100% after the load handler already
    // applied the site zoom. Putting it back here is what makes the saved zoom stick
    // on the first paint. A reload used to be the only later call that won that race.
    if zoom_factor_is_document_reset(current, factor) {
        if let Some(webview) = page_view(app, id) {
            let _ = webview.set_zoom(current);
        }
        return;
    }
    let next = nearest_page_zoom(current, factor);
    if (next - current).abs() < 0.001 {
        return;
    }
    commit_page_zoom(app, id, next, &url, false);
    if (factor - next).abs() >= 0.02
        && let Some(webview) = page_view(app, id)
    {
        let _ = webview.set_zoom(next);
    }
    emit_tabs(app);
}

/// Stops `SetZoomFactor` from handling its own change notification.
static OBSERVING: AtomicBool = AtomicBool::new(false);

struct ObserveGuard;

impl Drop for ObserveGuard {
    fn drop(&mut self) {
        OBSERVING.store(false, Ordering::Release);
    }
}

fn commit_page_zoom(app: &AppHandle, id: u32, next: f64, url: &str, reset: bool) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.info.zoom = next;
        }
    });
    if url.starts_with("http://") || url.starts_with("https://") {
        let percent = (next * 100.0).round() as u32;
        let default_percent = (settings::get(app).page_zoom_factor() * 100.0).round() as u32;
        let remembered = if reset || percent == default_percent {
            0
        } else {
            percent
        };
        crate::page_rules::remember_zoom(app, url, remembered);
        apply_site_zoom(app, url, next, id);
    }
}

/// `true` when WebView2 has put a zoomed document back to 100% while it loads.
fn zoom_factor_is_document_reset(current: f64, factor: f64) -> bool {
    (factor - 1.0).abs() < 0.02 && (current - 1.0).abs() >= 0.02
}

/// Nearest page-zoom step. A tie stays on the step closer to `current`.
fn nearest_page_zoom(current: f64, factor: f64) -> f64 {
    ZOOM_LEVELS
        .iter()
        .copied()
        .min_by(|left, right| {
            let left_distance = (left - factor).abs();
            let right_distance = (right - factor).abs();
            left_distance
                .partial_cmp(&right_distance)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    let left_current = (left - current).abs();
                    let right_current = (right - current).abs();
                    left_current
                        .partial_cmp(&right_current)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        })
        .unwrap_or(current)
}

/// Other open tabs on the same site follow a zoom change.
fn apply_site_zoom(app: &AppHandle, url: &str, zoom: f64, except: u32) {
    let site = settings::sleep_site_key(url);
    if site.is_empty() {
        return;
    }
    let ids = with_state(app, |state| {
        let mut ids = Vec::new();
        for tab in &mut state.tabs {
            if tab.info.id != except
                && settings::sleep_site_key(&tab.info.url) == site
                && (tab.info.zoom - zoom).abs() > 0.001
            {
                tab.info.zoom = zoom;
                ids.push(tab.info.id);
            }
        }
        ids
    });
    for id in ids {
        if let Some(webview) = page_view(app, id) {
            let _ = webview.set_zoom(zoom);
        }
    }
}

/// Pages still on the previous default follow a new default. A page zoomed with Ctrl +/- stays put.
pub fn apply_default_page_zoom(app: &AppHandle, previous_percent: u32, next_percent: u32) {
    if previous_percent == next_percent {
        return;
    }
    let previous = f64::from(previous_percent) / 100.0;
    let next = f64::from(next_percent) / 100.0;
    let ids = with_state(app, |state| {
        let mut ids = Vec::new();
        for tab in &mut state.tabs {
            if tab.info.url.starts_with(paths::INTERNAL_SCHEME) {
                continue;
            }
            if (tab.info.zoom - previous).abs() > 0.02 {
                continue;
            }
            tab.info.zoom = next;
            ids.push(tab.info.id);
        }
        ids
    });
    if ids.is_empty() {
        return;
    }
    for id in ids {
        if let Some(webview) = page_view(app, id) {
            let _ = webview.set_zoom(next);
        }
    }
    emit_tabs(app);
}

/// Recalculate page bounds when browser controls change size.
pub fn apply_ui_zoom(app: &AppHandle, previous_percent: u32, next_percent: u32) {
    if previous_percent == next_percent || previous_percent == 0 {
        return;
    }
    if app.try_state::<Tabs>().is_some() {
        let windows = snapshot(app)
            .windows
            .into_iter()
            .map(|window| window.label)
            .collect::<Vec<_>>();
        for window in windows {
            place_pages(app, &window, true);
        }
    }
}


pub fn open_devtools(app: &AppHandle, id: u32) {
    if crate::engine::owns(app, id) {
        eprintln!("devtools: {}", crate::engine::unsupported("DevTools"));
        return;
    }
    let Some(window) = with_state(app, |state| state.tab_window(id)) else {
        return;
    };
    let close = with_state(app, |state| {
        state
            .chrome(&window)
            .is_some_and(|chrome| chrome.devtools.wants(id))
    });
    if close {
        close_devtools_tab(app, &window, id);
        return;
    }
    let plan = with_state(app, |state| {
        let page = state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .and_then(|tab| tab.webview.clone());
        let Some(devtools) = state.chrome_mut(&window).map(|chrome| &mut chrome.devtools) else {
            return None;
        };
        if devtools.tab == Some(id) && page.is_some() && devtools.page == page && devtools.ready {
            devtools.tabs.insert(id);
            devtools.pending = None;
            return Some(None);
        }
        devtools.pending = Some(id);
        devtools.ready = false;
        Some(Some(devtools.cancel_work()))
    });
    let Some(epoch) = plan else {
        return;
    };
    let Some(epoch) = epoch else {
        place_pages(app, &window, true);
        emit_tabs(app);
        watch_screencast(app, id);
        if let Some(webview) = app.get_webview(&devtools::label(&window)) {
            let _ = webview.set_focus();
        }
        return;
    };
    emit_tabs(app);
    let app = app.clone();
    std::thread::spawn(move || open_devtools_worker(&app, &window, id, epoch));
}

/// Turns the dock off for one tab. The window's inspector stays while another tab still has one.
fn close_devtools_tab(app: &AppHandle, window: &str, id: u32) {
    let last = with_state(app, |state| {
        let chrome = state.chrome_mut(window)?;
        quiet_viewport(chrome, id);
        Some(chrome.devtools.release(id))
    });
    if last == Some(true) {
        close_devtools(app, window);
        return;
    }
    place_pages(app, window, true);
    emit_tabs(app);
    if with_state(app, |state| state.active_of(window)) == Some(id) {
        apply_device_chrome(app, window);
        release_viewport_emulation(app, window);
    }
    focus_active(app, window);
}

fn close_devtools(app: &AppHandle, window: &str) {
    let label = devtools::label(window);
    with_state(app, |state| {
        let Some(chrome) = state.chrome_mut(window) else {
            return;
        };
        chrome.devtools.cancel_work();
        chrome.devtools.tabs.clear();
        chrome.devtools.pending = None;
        chrome.devtools.ready = false;
        chrome.devtools.tab = None;
        chrome.devtools.page = None;
        let now = Instant::now();
        let ids: Vec<u32> = chrome.viewports.keys().copied().collect();
        chrome.viewports.clear();
        for id in ids {
            chrome.viewport_quiet.insert(id, now);
        }
        if let Some(id) = chrome.active {
            chrome.viewport_quiet.insert(id, now);
        }
    });
    if let Some(webview) = app.get_webview(&label) {
        let _ = webview.close();
    }
    place_pages(app, window, true);
    emit_tabs(app);
    apply_device_chrome(app, window);
    release_viewport_emulation(app, window);
    focus_active(app, window);
}

fn open_devtools_worker(app: &AppHandle, window: &str, id: u32, epoch: u64) {
    if !devtools_epoch_is(app, window, epoch) {
        return;
    }
    let Some(target) = devtools_target(app, window, id) else {
        fail_devtools_open(app, window, epoch, id);
        return;
    };
    let url = match devtools::inspector_for(&target.webview, &target.profile) {
        Ok(url) => url,
        Err(error) => {
            eprintln!("docked devtools: {error}");
            fail_devtools_open(app, window, epoch, id);
            return;
        }
    };
    if !devtools_epoch_is(app, window, epoch) {
        return;
    }
    if let Err(error) = mount_devtools(app, window, &url) {
        eprintln!("docked devtools: {error}");
        fail_devtools_open(app, window, epoch, id);
        return;
    }
    if !devtools_epoch_is(app, window, epoch) {
        drop_inspector_if_idle(app, window);
        return;
    }
    let watched = target.id;
    let applied = with_state(app, |state| {
        let alive = state.index_of(target.id).is_some();
        let Some(devtools) = state.chrome_mut(window).map(|chrome| &mut chrome.devtools) else {
            return false;
        };
        if devtools.epoch != epoch || !alive {
            return false;
        }
        if devtools.pending == Some(target.id) {
            devtools.pending = None;
        }
        devtools.tabs.insert(target.id);
        devtools.ready = true;
        devtools.tab = Some(target.id);
        devtools.page = Some(target.page);
        true
    });
    if !applied {
        drop_inspector_if_idle(app, window);
        return;
    }
    place_pages(app, window, true);
    emit_tabs(app);
    watch_screencast(app, watched);
    if with_state(app, |state| state.active_of(window) == Some(watched))
        && let Some(webview) = app.get_webview(&devtools::label(window))
    {
        let _ = webview.set_focus();
    }
}

/// Closes the inspector webview when no tab in `window` still has a dock.
fn drop_inspector_if_idle(app: &AppHandle, window: &str) {
    let idle = with_state(app, |state| {
        state.chrome(window).is_some_and(|chrome| {
            chrome.devtools.tabs.is_empty() && chrome.devtools.pending.is_none()
        })
    });
    if idle && let Some(webview) = app.get_webview(&devtools::label(window)) {
        let _ = webview.close();
    }
}

fn fail_devtools_open(app: &AppHandle, window: &str, epoch: u64, id: u32) {
    let popout = with_state(app, |state| {
        let Some(devtools) = state.chrome_mut(window).map(|chrome| &mut chrome.devtools) else {
            return false;
        };
        if devtools.epoch != epoch {
            return false;
        }
        if devtools.pending == Some(id) {
            devtools.pending = None;
        }
        devtools.tabs.is_empty()
    });
    if !popout {
        emit_tabs(app);
        return;
    }
    emit_tabs(app);
    if let Some(webview) = page_view(app, id) {
        webview.open_devtools();
    }
}

struct DevtoolsTarget {
    id: u32,
    webview: Webview,
    profile: std::path::PathBuf,
    page: String,
}

struct FollowJob {
    job: u64,
    epoch: u64,
    tab: u32,
}

enum FollowEnd {
    Ignore,
    Layout,
    Again,
}

fn devtools_target(app: &AppHandle, window: &str, prefer: u32) -> Option<DevtoolsTarget> {
    let id = with_state(app, |state| {
        (state.tab_window(prefer).as_deref() == Some(window)).then_some(prefer)
    })?;
    let _ = ensure_webview(app, id);
    let page = with_state(app, |state| {
        state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .and_then(|tab| tab.webview.clone())
    })?;
    let webview = app.get_webview(&page)?;
    Some(DevtoolsTarget {
        id,
        webview,
        profile: tab_profile_dir(app, id),
        page,
    })
}

fn tab_profile_dir(app: &AppHandle, id: u32) -> std::path::PathBuf {
    let container = with_state(app, |state| {
        let tab = state.tabs.iter().find(|tab| tab.info.id == id)?;
        let group = tab.info.group_id?;
        state
            .groups
            .iter()
            .find(|item| item.id == group)
            .map(|item| item.container.clone())
            .filter(|container| !container.is_empty())
    });
    match container {
        Some(container) => crate::privacy::container_dir(app, &container),
        None => paths::profile_dir(app),
    }
}

fn devtools_epoch_is(app: &AppHandle, window: &str, epoch: u64) -> bool {
    with_state(app, |state| {
        state
            .chrome(window)
            .is_some_and(|chrome| chrome.devtools.epoch == epoch)
    })
}

fn mount_devtools(app: &AppHandle, window: &str, url: &str) -> Result<(), String> {
    let label = devtools::label(window);
    let parsed = Url::parse(url).map_err(|error| error.to_string())?;
    if let Some(webview) = app.get_webview(&label) {
        return webview.navigate(parsed).map_err(|error| error.to_string());
    }
    let host = app
        .get_window(window)
        .ok_or("The browser window is missing.")?;
    let (_, size) = page_rect(app, window);
    let painted_app = app.clone();
    let builder = base_builder(app, &label, WebviewUrl::External(parsed))
        .initialization_script(devtools::PREFER_ELEMENTS_SCRIPT)
        .disable_drag_drop_handler()
        .background_color(Color(24, 24, 27, 255))
        .focused(false)
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .on_page_load(move |webview, payload| {
            devtools_painted(
                &painted_app,
                webview.label(),
                matches!(payload.event(), PageLoadEvent::Finished),
                payload.url().as_str(),
            );
        });
    let webview = host
        .add_child(builder, parked_position(), size)
        .map_err(|error| error.to_string())?;
    webview2::attach_devtools_hooks(app, &webview);
    Ok(())
}

fn is_inspector_document(url: &str) -> bool {
    url.contains("/devtools/devtools_app.html") || url.contains("/devtools/inspector.html")
}

fn devtools_painted(app: &AppHandle, label: &str, finished: bool, url: &str) {
    if !finished || !is_inspector_document(url) {
        return;
    }
    let Some(window) = label.strip_prefix(devtools::LABEL_PREFIX) else {
        return;
    };
    let window = window.to_string();
    let show = with_state(app, |state| {
        let devtools = &mut state.chrome_mut(&window)?.devtools;
        let aimed = devtools.tab;
        let wanted = aimed.is_some_and(|id| devtools.wants(id)) || devtools.pending.is_some();
        if !wanted || devtools.ready {
            return None;
        }
        devtools.ready = true;
        Some(())
    });
    if show.is_some() {
        place_pages(app, &window, true);
        emit_tabs(app);
    }
}

/// Reattaches the inspector when the active tab's own dock is aimed at an old page.
/// A tab that never had tools opened does not take the dock.
fn devtools_follow(app: &AppHandle, window: &str) {
    let Some(job) = with_state(app, |state| {
        let (inflight, active, epoch, aimed_tab, aimed_page, docked) = {
            let chrome = state.chrome(window)?;
            (
                chrome.devtools.inflight,
                chrome.active,
                chrome.devtools.epoch,
                chrome.devtools.tab,
                chrome.devtools.page.clone(),
                chrome.devtools.tabs.clone(),
            )
        };
        if inflight {
            return None;
        }
        let active = active?;
        if !docked.contains(&active) {
            return None;
        }
        let page = state
            .tabs
            .iter()
            .find(|tab| tab.info.id == active)
            .and_then(|tab| tab.webview.clone())?;
        if aimed_tab == Some(active) && aimed_page.as_deref() == Some(page.as_str()) {
            return None;
        }
        let devtools = &mut state.chrome_mut(window)?.devtools;
        devtools.job = devtools.job.wrapping_add(1);
        devtools.inflight = true;
        devtools.ready = false;
        Some(FollowJob {
            job: devtools.job,
            epoch,
            tab: active,
        })
    }) else {
        return;
    };
    let app = app.clone();
    let window = window.to_string();
    std::thread::spawn(move || run_devtools_follow(&app, &window, job));
}

fn run_devtools_follow(app: &AppHandle, window: &str, job: FollowJob) {
    let outcome = (|| -> Result<(u32, String), String> {
        if !devtools_job_is(app, window, job.job) {
            return Err("cancelled".into());
        }
        let target = devtools_target(app, window, job.tab).ok_or("This page is not loaded yet.")?;
        let url = devtools::inspector_for(&target.webview, &target.profile)?;
        if !devtools_job_is(app, window, job.job) {
            return Err("cancelled".into());
        }
        mount_devtools(app, window, &url)?;
        if !devtools_job_is(app, window, job.job) {
            if let Some(webview) = app.get_webview(&devtools::label(window)) {
                let _ = webview.close();
            }
            return Err("cancelled".into());
        }
        Ok((target.id, target.page))
    })();
    match outcome {
        Ok(applied) => finish_devtools_follow(app, window, &job, Some(applied)),
        Err(error) => {
            if error != "cancelled" {
                eprintln!("docked devtools: {error}");
            }
            finish_devtools_follow(app, window, &job, None);
        }
    }
}

fn finish_devtools_follow(
    app: &AppHandle,
    window: &str,
    job: &FollowJob,
    applied: Option<(u32, String)>,
) {
    let watched = applied.as_ref().map(|(id, _)| *id);
    let end = with_state(app, |state| {
        let Some(devtools) = state.chrome_mut(window).map(|chrome| &mut chrome.devtools) else {
            return FollowEnd::Ignore;
        };
        if devtools.job != job.job {
            return FollowEnd::Ignore;
        }
        devtools.inflight = false;
        if devtools.epoch != job.epoch {
            return if !devtools.tabs.is_empty() {
                FollowEnd::Again
            } else {
                FollowEnd::Ignore
            };
        }
        if let Some((id, page)) = applied {
            devtools.tab = Some(id);
            devtools.page = Some(page);
            return FollowEnd::Layout;
        }
        FollowEnd::Ignore
    });
    match end {
        FollowEnd::Layout => {
            place_pages(app, window, true);
            if let Some(id) = watched {
                watch_screencast(app, id);
            }
        }
        FollowEnd::Again => devtools_follow(app, window),
        FollowEnd::Ignore => {}
    }
}

fn devtools_job_is(app: &AppHandle, window: &str, job: u64) -> bool {
    with_state(app, |state| {
        state
            .chrome(window)
            .is_some_and(|chrome| chrome.devtools.job == job)
    })
}

/// Smallest and largest share of `page_width` the pages can keep, so neither panel is narrower
/// than 10% of the window. When the page area cannot hold two panels of that size, the drag
/// can use the whole area.
fn devtools_ratio_bounds(page_width: f64, window_width: f64) -> (f64, f64) {
    if page_width <= 1.0 || window_width <= 1.0 {
        return (DEVTOOLS_PANEL_MIN, 1.0 - DEVTOOLS_PANEL_MIN);
    }
    let min_px = window_width * DEVTOOLS_PANEL_MIN;
    if page_width <= min_px * 2.0 {
        return (0.0, 1.0);
    }
    let min_ratio = min_px / page_width;
    (min_ratio, 1.0 - min_ratio)
}

fn clamp_devtools_ratio(ratio: f64, page_width: f64, window_width: f64) -> f64 {
    if !ratio.is_finite() {
        return DEVTOOLS_RATIO;
    }
    let (min_ratio, max_ratio) = devtools_ratio_bounds(page_width, window_width);
    ratio.clamp(min_ratio, max_ratio)
}

fn window_width(app: &AppHandle, window: &str) -> f64 {
    app.get_window(window)
        .and_then(|window| window.inner_size().ok())
        .map(|size| size.width as f64)
        .unwrap_or(0.0)
}

/// Ctrl+Shift+I. A website under the pointer opens its docked tools. The browser chrome and
/// built-in pages open the native tools for the webview being hovered.
pub fn inspect_hovered(app: &AppHandle) {
    match webview2::hovered_view() {
        Some(webview2::HoveredView::Chrome(window)) => open_ui_devtools(app, &window),
        Some(webview2::HoveredView::Page(id)) => inspect_page(app, id),
        None => {
            if let Some(id) = active_id(app) {
                inspect_page(app, id);
            }
        }
    }
}

/// The tools for one page. A website opens the docked inspector. A built-in page opens
/// WebView2's own window, which can see the app's document.
pub fn inspect_page(app: &AppHandle, id: u32) {
    if page_is_app(app, id) {
        open_popout_devtools(app, id);
    } else {
        open_devtools(app, id);
    }
}

fn page_is_app(app: &AppHandle, id: u32) -> bool {
    tab_page_url(app, id).is_some_and(|url| url.starts_with(paths::INTERNAL_SCHEME))
}

fn open_popout_devtools(app: &AppHandle, id: u32) {
    if let Some(webview) = page_view(app, id) {
        webview.open_devtools();
    }
}

/// Developer tools for the browser chrome of `window`, the React UI webview.
pub fn open_ui_devtools(app: &AppHandle, window: &str) {
    let label = with_state(app, |state| {
        state.chrome(window).map(|chrome| chrome.ui.clone())
    });
    if let Some(webview) = label.and_then(|label| app.get_webview(&label)) {
        webview.open_devtools();
    }
}

/// One tab in a window's current strip, for searches across tabs.
pub struct StripTab {
    pub id: u32,
    pub title: String,
    pub url: String,
    pub loaded: bool,
    pub sleeping: bool,
    pub failed: bool,
}

pub fn strip_tabs(app: &AppHandle, window: &str) -> Vec<StripTab> {
    with_state(app, |state| {
        state
            .strip_indexes(window)
            .into_iter()
            .map(|index| {
                let tab = &state.tabs[index];
                StripTab {
                    id: tab.info.id,
                    title: tab.info.title.clone(),
                    url: tab.info.url.clone(),
                    loaded: tab.webview.is_some() && tab.painted,
                    sleeping: tab.info.sleeping || tab.hidden,
                    failed: tab.info.failure.is_some(),
                }
            })
            .collect()
    })
}

pub fn set_fullscreen(app: &AppHandle, id: u32, fullscreen: bool) {
    let window_label = with_state(app, |state| {
        let window = state.tab_window(id)?;
        let chrome = state.chrome_mut(&window)?;
        if chrome.active != Some(id) || chrome.fullscreen == fullscreen {
            return None;
        }
        chrome.fullscreen = fullscreen;
        Some(window)
    });
    let Some(window_label) = window_label else {
        return;
    };
    let app = app.clone();
    let layout_label = window_label.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(window) = app.get_window(&layout_label) {
            let _ = window.set_fullscreen(fullscreen);
        }
        layout(&app, &layout_label);
        emit_tabs(&app);
    });
}

/// Active tab in one browser window. `None` when the tab list is busy, so a mouse hook
/// can skip the notch instead of waiting on the UI thread.
pub fn active_in(app: &AppHandle, window: &str) -> Option<u32> {
    let state = app.try_state::<Tabs>()?;
    let guard = state.inner().0.try_lock().ok()?;
    guard.active_of(window)
}

/// Read the active ID and the visible strip together, without copying page data.
pub(crate) fn strip_state(app: &AppHandle, window: &str) -> Option<(u32, Vec<u32>)> {
    let state = app.try_state::<Tabs>()?;
    let guard = state.inner().0.try_lock().ok()?;
    let active = guard.active_of(window)?;
    let ids: Vec<_> = guard
        .tabs
        .iter()
        .filter(|tab| tab.info.window == window && !tab.shelf)
        .map(|tab| tab.info.id)
        .collect();
    ids.contains(&active).then_some((active, ids))
}

/// Page area insets in CSS pixels: top, left, right, bottom.
/// Fullscreen is the whole window. `None` until the header has been measured, or while the
/// tab list is busy.
pub fn page_insets(app: &AppHandle, window: &str) -> Option<(f64, f64, f64, f64)> {
    let state = app.try_state::<Tabs>()?;
    let guard = state.inner().0.try_lock().ok()?;
    let chrome = guard.chrome(window)?;
    if chrome.fullscreen {
        return Some((0.0, 0.0, 0.0, 0.0));
    }
    if chrome.ui_height < 1.0 {
        return None;
    }
    Some((
        chrome.ui_height,
        chrome.ui_left,
        chrome.ui_right,
        chrome.ui_bottom,
    ))
}

/// `top` is the header height, `left` the vertical tab sidebar, `right` the tool strip,
/// and `bottom` the status bar, in CSS pixels. A zero bottom means the bar is hidden.
pub fn set_ui_insets(app: &AppHandle, window: &str, top: f64, left: f64, right: f64, bottom: f64) {
    let changed = with_state(app, |state| {
        // A zero report is the header before it has laid out. Treating it as the real
        // height parks every page at the top of the window and covers the window buttons.
        // A zero bottom is real: the status bar is hidden, or the window is fullscreen.
        if top < 1.0 {
            return None;
        }
        let left = left.max(0.0);
        let right = right.max(0.0);
        let bottom = bottom.max(0.0);
        let chrome = state.chrome_mut(window)?;
        if (chrome.ui_height - top).abs() < 0.5
            && (chrome.ui_left - left).abs() < 0.5
            && (chrome.ui_right - right).abs() < 0.5
            && (chrome.ui_bottom - bottom).abs() < 0.5
        {
            return None;
        }
        chrome.ui_height = top;
        chrome.ui_left = left;
        chrome.ui_right = right;
        chrome.ui_bottom = bottom;
        Some(())
    });
    if changed.is_some() {
        layout(app, window);
    }
}

/// Physical rectangle for page views: below the browser UI, right of the tab sidebar,
/// left of the tool strip, and above the status bar, or the whole window in fullscreen.
fn page_rect(app: &AppHandle, window_label: &str) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    let (ui_height, ui_left, ui_right, ui_bottom, fullscreen) = with_state(app, |state| {
        let panels = state.active_panels(window_label).to_vec();
        state
            .chrome(window_label)
            .map(|chrome| {
                let (panel_left, panel_right) = panel_insets(chrome.fullscreen, &panels);
                (
                    chrome.ui_height,
                    chrome.ui_left + panel_left,
                    chrome.ui_right + panel_right,
                    chrome.ui_bottom,
                    chrome.fullscreen,
                )
            })
            .unwrap_or((DEFAULT_UI_HEIGHT, 0.0, 0.0, 0.0, false))
    });
    let Some(window) = app.get_window(window_label) else {
        return (PhysicalPosition::new(0, 0), PhysicalSize::new(800, 600));
    };
    let size = window.inner_size().unwrap_or(PhysicalSize::new(800, 600));
    if fullscreen {
        return (PhysicalPosition::new(0, 0), size);
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let top = (((ui_height) * scale).round() as u32).min(size.height);
    let left = (((ui_left) * scale).round() as u32).min(size.width.saturating_sub(1));
    let right = (((ui_right) * scale).round() as u32)
        .min(size.width.saturating_sub(left).saturating_sub(1));
    let bottom =
        (((ui_bottom) * scale).round() as u32).min(size.height.saturating_sub(top));
    (
        PhysicalPosition::new(left as i32, top as i32),
        PhysicalSize::new(size.width - left - right, size.height - top - bottom),
    )
}

pub const AGENT_PANEL_PREFIX: &str = "agent-";
pub const AUTOMATION_PANEL_PREFIX: &str = "automations-";

pub fn agent_panel_label(window: &str) -> String {
    format!("{AGENT_PANEL_PREFIX}{window}")
}

pub fn automation_panel_label(window: &str) -> String {
    format!("{AUTOMATION_PANEL_PREFIX}{window}")
}

pub const SCRIPTING_PANEL_PREFIX: &str = "scripting-";

pub fn scripting_panel_label(window: &str) -> String {
    format!("{SCRIPTING_PANEL_PREFIX}{window}")
}

pub const CONSOLE_PANEL_PREFIX: &str = "console-";

pub fn console_panel_label(window: &str) -> String {
    format!("{CONSOLE_PANEL_PREFIX}{window}")
}


pub fn is_fullscreen(app: &AppHandle, window: &str) -> bool {
    with_state(app, |state| {
        state.chrome(window).is_some_and(|chrome| chrome.fullscreen)
    })
}

pub fn parse_panel_edge(side: &str) -> PanelEdge {
    if side == "left" {
        PanelEdge::Left
    } else {
        PanelEdge::Right
    }
}

fn dock_contains_id(panels: &[DockEntry], id: &str) -> bool {
    panels.iter().any(|entry| entry.id == id)
}

fn fallback_title(id: &str) -> String {
    match id {
        AGENT_PANEL_ID => "Agent".to_string(),
        AUTOMATIONS_PANEL_ID => "Automations".to_string(),
        SCRIPTING_PANEL_ID => "Scripting".to_string(),
        CONSOLE_PANEL_ID => "Console".to_string(),
        _ => id.to_string(),
    }
}

fn published_panels(window: &str, fullscreen: bool, panels: &[DockEntry]) -> Vec<SidePanelInfo> {
    if fullscreen {
        return Vec::new();
    }
    panels
        .iter()
        .map(|entry| SidePanelInfo {
            id: entry.id.clone(),
            title: if entry.title.is_empty() {
                fallback_title(&entry.id)
            } else {
                entry.title.clone()
            },
            edge: match entry.edge {
                PanelEdge::Left => "left".to_string(),
                PanelEdge::Right => "right".to_string(),
            },
            width: entry.width,
            collapsed: entry.collapsed,
            resizable: entry.resizable,
            pinned: entry.pinned,
            loaded: entry.collapsed
                || panel_view_label(window, &entry.id)
                    .is_some_and(|label| panel_view_loaded(&label)),
        })
        .collect()
}

pub fn column_width(entry: &DockEntry) -> f64 {
    if entry.collapsed {
        PANEL_RAIL
    } else {
        entry.width.max(entry.min).max(1.0)
    }
}

fn side_panel_width(fullscreen: bool, panels: &[DockEntry]) -> f64 {
    let (left, right) = panel_insets(fullscreen, panels);
    left + right
}

fn side_panel_edge(fullscreen: bool, panels: &[DockEntry]) -> String {
    let (left, right) = panel_insets(fullscreen, panels);
    if left > 0.0 && right > 0.0 {
        String::new()
    } else if left > 0.0 {
        "left".to_string()
    } else if right > 0.0 {
        "right".to_string()
    } else {
        String::new()
    }
}

fn panel_insets(fullscreen: bool, panels: &[DockEntry]) -> (f64, f64) {
    if fullscreen {
        return (0.0, 0.0);
    }
    let mut left = 0.0;
    let mut right = 0.0;
    for entry in panels {
        let width = column_width(entry);
        match entry.edge {
            PanelEdge::Left => left += width,
            PanelEdge::Right => right += width,
        }
    }
    (left, right)
}

/// On-screen width of every docked column except `except_id`.
pub fn other_columns(app: &AppHandle, window: &str, except_id: &str) -> f64 {
    with_state(app, |state| {
        state
            .active_panels(window)
            .iter()
            .filter(|entry| entry.id != except_id)
            .map(column_width)
            .sum()
    })
}

/// Columns on the same edge that sit further from the page than `id`.
pub fn outer_columns(app: &AppHandle, window: &str, id: &str) -> f64 {
    with_state(app, |state| {
        let panels = state.active_panels(window);
        let entry = panels.iter().find(|entry| entry.id == id)?;
        let edge = entry.edge;
        let mut seen = false;
        let mut sum = 0.0;
        for panel in panels.iter().filter(|panel| panel.edge == edge) {
            if panel.id == id {
                seen = true;
                continue;
            }
            if seen {
                sum += column_width(panel);
            }
        }
        Some(sum)
    })
    .unwrap_or(0.0)
}

pub fn dock_entry(app: &AppHandle, window: &str, id: &str) -> Option<DockEntry> {
    with_state(app, |state| {
        state
            .active_panels(window)
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    })
}

pub fn dock_contains(app: &AppHandle, window: &str, id: &str) -> bool {
    dock_entry(app, window, id).is_some()
}

/// True while `id` is docked and its content webview is on screen.
pub fn dock_expanded(app: &AppHandle, window: &str, id: &str) -> bool {
    dock_entry(app, window, id).is_some_and(|entry| !entry.collapsed)
}

fn dock_record(entry: &DockEntry) -> DockRecord {
    DockRecord {
        id: entry.id.clone(),
        title: if entry.title.is_empty() {
            fallback_title(&entry.id)
        } else {
            entry.title.clone()
        },
        edge: match entry.edge {
            PanelEdge::Left => "left".to_string(),
            PanelEdge::Right => "right".to_string(),
        },
        width: entry.width,
        collapsed: entry.collapsed,
        pinned: entry.pinned,
    }
}

/// The main window's visible dock. Older sessions stored this on the file instead of each tab.
pub fn saved_dock(app: &AppHandle) -> Vec<DockRecord> {
    with_state(app, |state| {
        state
            .active_panels(WINDOW)
            .iter()
            .map(dock_record)
            .collect()
    })
}

fn content_span(app: &AppHandle, window: &str) -> Option<f64> {
    let host = app.get_window(window)?;
    let scale = host.scale_factor().ok().filter(|scale| *scale > 0.0)?;
    let size = host.inner_size().ok()?;
    let (_, left, right, _) = page_insets(app, window)?;
    Some((size.width as f64 / scale) - left.max(0.0) - right.max(0.0))
}

/// Shrinks expanded neighbors to their minimum, then collapses `incoming` if the pages would
/// still fall under [`PANEL_PAGE_MIN`].
fn squeeze_panels(panels: &mut [DockEntry], incoming: &str, span: f64) {
    let budget = (span - PANEL_PAGE_MIN).max(0.0);
    let mut overflow = panels.iter().map(column_width).sum::<f64>() - budget;
    if overflow <= 0.5 {
        return;
    }
    for panel in panels
        .iter_mut()
        .filter(|panel| panel.id != incoming && !panel.collapsed)
    {
        let floor = panel.min.max(1.0);
        let slack = (panel.width - floor).max(0.0);
        let cut = slack.min(overflow);
        panel.width -= cut;
        overflow -= cut;
    }
    if overflow <= 0.5 {
        return;
    }
    if let Some(panel) = panels
        .iter_mut()
        .find(|panel| panel.id == incoming && !panel.collapsed)
    {
        let floor = panel.min.max(1.0);
        let slack = (panel.width - floor).max(0.0);
        let cut = slack.min(overflow);
        panel.width -= cut;
        overflow -= cut;
        if overflow > 0.5 {
            panel.collapsed = true;
        }
    }
}

/// Adds `id` to the active tab's dock, or brings it back if that tab already has it. Other panels stay open.
pub fn open_dock_panel(
    app: &AppHandle,
    window: &str,
    id: &str,
    title: &str,
    edge: PanelEdge,
    width: f64,
    min: f64,
    resizable: bool,
) {
    let width = if width.is_finite() {
        width.max(min)
    } else {
        min
    };
    let min = if min.is_finite() { min.max(1.0) } else { 1.0 };
    let span = content_span(app, window);
    with_state(app, |state| {
        let pinned_elsewhere = state.tabs.iter().any(|tab| {
            tab.info.window == window
                && tab
                    .panels
                    .iter()
                    .any(|entry| entry.id == id && entry.pinned)
        });
        let panels = state.active_panels_mut(window)?;
        if let Some(index) = panels.iter().position(|entry| entry.id == id) {
            let mut entry = panels.remove(index);
            entry.title = if title.is_empty() {
                fallback_title(id)
            } else {
                title.to_string()
            };
            entry.edge = edge;
            entry.width = width;
            entry.collapsed = false;
            entry.min = min;
            entry.resizable = resizable;
            panels.push(entry);
        } else {
            panels.push(DockEntry {
                id: id.to_string(),
                title: if title.is_empty() {
                    fallback_title(id)
                } else {
                    title.to_string()
                },
                edge,
                width,
                collapsed: false,
                min,
                resizable,
                pinned: pinned_elsewhere,
            });
        }
        if let Some(span) = span {
            squeeze_panels(panels, id, span);
        }
        state.spread_pinned(window);
        Some(())
    });
    layout(app, window);
    emit_tabs(app);
}

/// Removes one panel from the active tab. The same panel on another tab stays open unless it is pinned.
pub fn close_dock_panel(app: &AppHandle, window: &str, id: &str) {
    let removed = with_state(app, |state| {
        let panels = state.active_panels_mut(window)?;
        let pinned = panels.iter().any(|entry| entry.id == id && entry.pinned);
        let before = panels.len();
        panels.retain(|entry| entry.id != id);
        let removed = panels.len() != before;
        if pinned {
            state.remove_from_other_tabs(window, id);
        }
        removed.then_some(())
    });
    if removed.is_some() {
        layout(app, window);
        emit_tabs(app);
    }
}

/// Replaces one tab's dock without showing it. Restore uses this before the tab is selected.
pub fn set_tab_panels(app: &AppHandle, id: u32, panels: Vec<DockEntry>) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.panels = panels;
        }
    });
}

pub fn restore_active_dock(app: &AppHandle, entries: Vec<DockEntry>) {
    with_state(app, |state| {
        if let Some(panels) = state.active_panels_mut(WINDOW) {
            *panels = entries;
            state.spread_pinned(WINDOW);
        }
    });
}

pub fn set_dock_collapsed(app: &AppHandle, window: &str, id: &str, collapsed: bool) {
    let span = content_span(app, window);
    let changed = with_state(app, |state| {
        let panels = state.active_panels_mut(window)?;
        {
            let Some(entry) = panels.iter_mut().find(|entry| entry.id == id) else {
                return None;
            };
            if entry.collapsed == collapsed {
                return None;
            }
            entry.collapsed = collapsed;
        }
        if !collapsed && let Some(span) = span {
            squeeze_panels(panels, id, span);
        }
        state.spread_pinned(window);
        Some(())
    });
    if changed.is_some() {
        layout(app, window);
        emit_tabs(app);
    }
}

/// Pins `id` so every tab in `window` shows it, or unpins it so only the active tab keeps it.
pub fn set_dock_pinned(app: &AppHandle, window: &str, id: &str, pinned: bool) -> bool {
    let changed = with_state(app, |state| state.set_pinned(window, id, pinned));
    if changed {
        layout(app, window);
        emit_tabs(app);
    }
    changed
}

/// Moves `id` to `edge` on every tab in `window` that has it open. Returns whether anything moved.
pub fn set_dock_edge(app: &AppHandle, window: &str, id: &str, edge: PanelEdge) -> bool {
    let changed = with_state(app, |state| {
        let mut changed = false;
        for tab in state
            .tabs
            .iter_mut()
            .filter(|tab| tab.info.window == window)
        {
            for entry in tab.panels.iter_mut().filter(|entry| entry.id == id) {
                if entry.edge != edge {
                    entry.edge = edge;
                    changed = true;
                }
            }
        }
        changed
    });
    if changed {
        layout(app, window);
        emit_tabs(app);
    }
    changed
}

/// Moves one panel along its edge. `index` counts from the page outward among the panels that stay.
pub fn reorder_dock_panel(app: &AppHandle, window: &str, id: &str, index: usize) -> bool {
    let changed = with_state(app, |state| {
        let panels = state.active_panels_mut(window)?;
        let current = panels.iter().position(|entry| entry.id == id)?;
        let edge = panels[current].edge;
        let current_index = panels
            .iter()
            .filter(|entry| entry.edge == edge)
            .position(|entry| entry.id == id)?;
        if current_index == index {
            return Some(false);
        }
        let entry = panels.remove(current);
        let slots: Vec<usize> = panels
            .iter()
            .enumerate()
            .filter(|(_, panel)| panel.edge == edge)
            .map(|(slot, _)| slot)
            .collect();
        let insert_at = slots.get(index).copied().unwrap_or(panels.len());
        panels.insert(insert_at, entry);
        Some(true)
    });
    if changed == Some(true) {
        place_pages(app, window, true);
        crate::peek::relayout(app, window);
        place_toast(app, window);
        emit_dock_layout(app, window);
        true
    } else {
        false
    }
}

fn panel_view_label(window: &str, id: &str) -> Option<String> {
    match id {
        AGENT_PANEL_ID => Some(agent_panel_label(window)),
        AUTOMATIONS_PANEL_ID => Some(automation_panel_label(window)),
        SCRIPTING_PANEL_ID => Some(scripting_panel_label(window)),
        CONSOLE_PANEL_ID => Some(console_panel_label(window)),
        _ => None,
    }
}

/// Places the dock's panel views beside the pages without moving the pages.
/// `place_pages` skips the dock when the page layout is unchanged, which is the case when a
/// panel's document finishes loading.
pub(crate) fn place_dock_views(app: &AppHandle, window: &str) {
    let (position, page_size) = page_rect(app, window);
    let scale = app
        .get_window(window)
        .and_then(|window| window.scale_factor().ok())
        .unwrap_or(1.0);
    place_side_panel(app, window, position, page_size, scale);
}

/// Places every expanded panel and parks the rest. Collapsed rails are drawn by the UI.
fn place_side_panel(
    app: &AppHandle,
    window: &str,
    position: PhysicalPosition<i32>,
    page_size: PhysicalSize<u32>,
    scale: f64,
) {
    let (fullscreen, panels) = with_state(app, |state| {
        let fullscreen = state.chrome(window).is_some_and(|chrome| chrome.fullscreen);
        let panels = state.active_panels(window).to_vec();
        (fullscreen, panels)
    });
    let mut placed = HashSet::new();
    if !fullscreen {
        place_edge(
            app,
            window,
            PanelEdge::Right,
            &panels,
            position,
            page_size,
            scale,
            &mut placed,
        );
        place_edge(
            app,
            window,
            PanelEdge::Left,
            &panels,
            position,
            page_size,
            scale,
            &mut placed,
        );
    }
    park_closed_panels(app, window, &placed);
}

fn loaded_panel_views() -> &'static Mutex<HashSet<String>> {
    static LOADED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    LOADED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn pending_panel_focus() -> &'static Mutex<HashSet<String>> {
    static FOCUS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    FOCUS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn panel_view_loaded(label: &str) -> bool {
    loaded_panel_views()
        .lock()
        .map(|loaded| loaded.contains(label))
        .unwrap_or(true)
}

pub fn set_panel_view_loaded(label: &str, ready: bool) -> bool {
    let Ok(mut loaded) = loaded_panel_views().lock() else {
        return false;
    };
    if ready {
        loaded.insert(label.to_string())
    } else {
        loaded.remove(label)
    }
}

fn split_panel_view_label(label: &str) -> Option<(String, String)> {
    for (prefix, id) in [
        (AUTOMATION_PANEL_PREFIX, AUTOMATIONS_PANEL_ID),
        (AGENT_PANEL_PREFIX, AGENT_PANEL_ID),
        (SCRIPTING_PANEL_PREFIX, SCRIPTING_PANEL_ID),
        (CONSOLE_PANEL_PREFIX, CONSOLE_PANEL_ID),
    ] {
        if let Some(window) = label.strip_prefix(prefix).filter(|rest| !rest.is_empty()) {
            return Some((window.to_string(), id.to_string()));
        }
    }
    None
}

fn is_panel_view_label(label: &str) -> bool {
    split_panel_view_label(label).is_some()
}

/// Focuses `id`'s webview once its document is ready and its column is expanded.
pub fn request_panel_view_focus(app: &AppHandle, window: &str, id: &str) {
    let Some(label) = panel_view_label(window, id) else {
        return;
    };
    if !dock_expanded(app, window, id) {
        return;
    }
    if panel_view_loaded(&label) {
        if let Some(view) = app.get_webview(&label) {
            let _ = view.set_focus();
        }
        return;
    }
    if let Ok(mut pending) = pending_panel_focus().lock() {
        pending.insert(label);
    }
}

/// Marks a side panel webview ready and reveals it in its dock column if that column is open.
pub fn mark_panel_view_ready(app: &AppHandle, label: &str) {
    let changed = set_panel_view_loaded(label, true);
    let wants_focus = pending_panel_focus()
        .lock()
        .map(|mut pending| pending.remove(label))
        .unwrap_or(false);
    let Some((window, id)) = split_panel_view_label(label) else {
        return;
    };
    if changed && dock_contains(app, &window, &id) {
        place_dock_views(app, &window);
        emit_dock_layout(app, &window);
        emit_tabs(app);
    }
    if wants_focus
        && dock_expanded(app, &window, &id)
        && let Some(view) = app.get_webview(label)
    {
        let _ = view.set_focus();
    }
}

fn place_edge(
    app: &AppHandle,
    window: &str,
    edge: PanelEdge,
    panels: &[DockEntry],
    position: PhysicalPosition<i32>,
    page_size: PhysicalSize<u32>,
    scale: f64,
    placed: &mut HashSet<String>,
) {
    let mut cursor = 0.0;
    for entry in panels.iter().filter(|entry| entry.edge == edge) {
        let column = column_width(entry);
        if !entry.collapsed
            && let Some(label) = panel_view_label(window, &entry.id)
        {
            if place_panel_view(
                app, &label, edge, cursor, column, position, page_size, scale,
            ) {
                placed.insert(label);
            }
        }
        cursor += column;
    }
}

fn place_panel_view(
    app: &AppHandle,
    label: &str,
    edge: PanelEdge,
    cursor: f64,
    column: f64,
    position: PhysicalPosition<i32>,
    page_size: PhysicalSize<u32>,
    scale: f64,
) -> bool {
    let Some(webview) = app.get_webview(label) else {
        return false;
    };
    let seam = ((PANEL_SEAM * scale).round() as i32).max(0);
    let header = ((PANEL_HEADER * scale).round() as i32).max(0);
    let column_px = ((column * scale).round() as i32).max(1);
    let cursor_px = (cursor * scale).round() as i32;
    let width = (column_px - seam).max(1) as u32;
    let height = (page_size.height as i32 - header).max(1) as u32;
    let _ = webview.set_size(PhysicalSize::new(width, height));
    if !panel_view_loaded(label) {
        return false;
    }
    let was_parked = webview
        .position()
        .is_ok_and(|at| at.x <= -4_000 || at.y <= -4_000);
    let (x, y) = match edge {
        PanelEdge::Right => (
            position.x + page_size.width as i32 + cursor_px + seam,
            position.y + header,
        ),
        PanelEdge::Left => (position.x - cursor_px - column_px, position.y + header),
    };
    let _ = webview.set_position(PhysicalPosition::new(x, y));
    if was_parked {
        webview2::repaint_child(&webview);
    }
    true
}

fn park_closed_panels(app: &AppHandle, window: &str, placed: &HashSet<String>) {
    for label in [
        agent_panel_label(window),
        automation_panel_label(window),
        scripting_panel_label(window),
        console_panel_label(window),
    ] {
        if !placed.contains(&label)
            && let Some(webview) = app.get_webview(&label)
        {
            let _ = webview.set_position(parked_position());
        }
    }
}


/// Expanded width of the agent panel. Zero while it is closed or collapsed.
pub fn agent_panel_width(app: &AppHandle, window: &str) -> f64 {
    dock_panel_width(app, window, AGENT_PANEL_ID)
}

/// Expanded width of one docked panel. Zero while it is closed or collapsed.
pub fn dock_panel_width(app: &AppHandle, window: &str, id: &str) -> f64 {
    dock_entry(app, window, id)
        .filter(|entry| !entry.collapsed)
        .map(|entry| entry.width)
        .unwrap_or(0.0)
}

pub fn dock_panels(app: &AppHandle, window: &str) -> Vec<DockEntry> {
    with_state(app, |state| state.active_panels(window).to_vec())
}

/// Moves one expanded panel to `width` CSS pixels without emitting the tab snapshot.
/// The dock chrome follows `side-panels-layout` instead, so a drag can run at frame rate.
pub fn resize_dock_panel(app: &AppHandle, window: &str, id: &str, width: f64) -> Option<f64> {
    if !width.is_finite() {
        return None;
    }
    let applied = with_state(app, |state| {
        let panels = state.active_panels_mut(window)?;
        let entry = panels
            .iter_mut()
            .find(|entry| entry.id == id && !entry.collapsed)?;
        let next = width.max(entry.min);
        let changed = (entry.width - next).abs() >= 0.5;
        entry.width = next;
        let pinned = entry.pinned;
        if changed && pinned {
            state.spread_pinned(window);
        }
        Some((changed, next))
    })?;
    if applied.0 {
        place_pages(app, window, true);
        crate::peek::relayout(app, window);
        place_toast(app, window);
        emit_dock_layout(app, window);
    }
    Some(applied.1)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DockLayoutEvent {
    label: String,
    side_panels: Vec<SidePanelInfo>,
}

pub fn emit_dock_layout(app: &AppHandle, window: &str) {
    let side_panels = with_state(app, |state| {
        let fullscreen = state.chrome(window).is_some_and(|chrome| chrome.fullscreen);
        let panels = state.active_panels(window).to_vec();
        published_panels(window, fullscreen, &panels)
    });
    let _ = app.emit(
        "side-panels-layout",
        DockLayoutEvent {
            label: window.to_string(),
            side_panels,
        },
    );
}

/// Marks a tab as driven by automation. Automated tabs never sleep.
pub fn set_automated(app: &AppHandle, id: u32, automated: bool) {
    let changed = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.automated == automated {
            return None;
        }
        tab.info.automated = automated;
        Some(())
    });
    if changed.is_some() {
        emit_tabs(app);
    }
}

/// Creates the page view for a tab that has not loaded yet, such as a restored tab.
pub fn ensure_page_view(app: &AppHandle, id: u32) -> Result<(), String> {
    ensure_webview(app, id)
}

/// The tab's details, including tabs kept off the strip.
pub fn tab_info(app: &AppHandle, id: u32) -> Option<TabInfo> {
    with_state(app, |state| {
        let index = state.index_of(id)?;
        let mut info = state.tabs[index].info.clone();
        info.site = paths::site_of(&info.url);
        Some(info)
    })
}

/// Moves a hidden background tab onto its window's strip and selects it.
pub fn unshelve(app: &AppHandle, id: u32) -> Result<(), String> {
    let moved = with_state(app, |state| {
        let index = state.index_of(id)?;
        if !state.tabs[index].shelf {
            return Some(false);
        }
        let tab = state.tab_mut(id)?;
        tab.shelf = false;
        Some(true)
    })
    .ok_or("That tab is closed.")?;
    if moved {
        with_state(app, |state| {
            state.relocate(id, usize::MAX);
        });
    }
    activate(app, id)
}

/// The page area of a window in physical pixels, for views drawn over the pages.
pub fn page_area(
    app: &AppHandle,
    window_label: &str,
) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    page_rect(app, window_label)
}

pub fn schedule_resize(app: &AppHandle, label: &str, dpi_changed: bool) {
    let start = with_state(app, |state| {
        if dpi_changed {
            for tab in state.tabs.iter_mut().filter(|tab| tab.info.window == label) {
                tab.applied_bounds = None;
            }
        }
        let Some(chrome) = state.chrome_mut(label) else { return false };
        chrome.queue_resize()
    });
    if !start { return; }
    let app = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn(async move {
        while with_state(&app, |state| {
            let Some(chrome) = state.chrome_mut(&label) else { return false };
            chrome.take_resize()
        }) {
            layout(&app, &label);
        }
    });
}

pub fn layout(app: &AppHandle, window_label: &str) {
    #[cfg(debug_assertions)]
    let _timer = crate::debug::performance::Span("layout", std::time::Instant::now());
    let Some(window) = app.get_window(window_label) else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let ui_label = with_state(app, |state| {
        state.chrome(window_label).map(|chrome| chrome.ui.clone())
    });
    if let Some(ui) = ui_label.and_then(|label| app.get_webview(&label)) {
        let _ = ui.set_position(PhysicalPosition::new(0, 0));
        let _ = ui.set_size(size);
    }
    place_pages(app, window_label, true);
    crate::peek::relayout(app, window_label);
    crate::popup::close_all(app, window_label, false);
    place_toast(app, window_label);
}

/// Window and chrome fill use the theme. A remote page uses the Windows canvas instead.
pub fn apply_page_background(app: &AppHandle) {
    let color = settings::page_color(app);
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    crate::backdrop::apply_all(app);
    let chrome = with_state(app, |state| {
        state
            .windows
            .iter()
            .map(|window| (window.label.clone(), window.ui.clone()))
            .collect::<Vec<_>>()
    });
    for (label, ui) in chrome {
        let surface = if crate::backdrop::active(app, &label) {
            Color(0, 0, 0, 0)
        } else {
            color
        };
        if let Some(window) = app.get_window(&label) {
            let _ = window.set_background_color(Some(surface));
        }
        if let Some(webview) = app.get_webview(&ui) {
            let _ = webview.set_background_color(Some(surface));
        }
    }
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    let pages = with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter_map(|tab| {
                tab.webview
                    .as_ref()
                    .map(|label| (label.clone(), tab.info.url.clone()))
            })
            .collect::<Vec<_>>()
    });
    for (label, url) in pages {
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.set_background_color(Some(document_color(app, &url)));
        }
    }
    for (label, webview) in app.webviews() {
        if is_panel_view_label(&label) {
            let _ = webview.set_background_color(Some(color));
        }
    }
}

/// UI and page webviews. A container tab keeps its own WebView2 profile.
pub fn open_surface_views(app: &AppHandle) -> Vec<Webview> {
    if app.try_state::<Tabs>().is_none() {
        return Vec::new();
    }
    let labels = with_state(app, |state| {
        let mut labels = state.page_labels();
        for window in &state.windows {
            labels.push(window.ui.clone());
        }
        labels
    });
    labels
        .into_iter()
        .filter_map(|label| app.get_webview(&label))
        .collect()
}

/// The gap around a document. A remote page stays white until its host declares a dark
/// color scheme. App pages use the theme.
pub fn paint_document_background(app: &AppHandle, id: u32, url: &str) {
    let Some(webview) = page_view(app, id) else {
        return;
    };
    let _ = webview.set_background_color(Some(document_color(app, url)));
}

fn document_color(app: &AppHandle, url: &str) -> Color {
    if remote_document(app, url) {
        if crate::webview2::page_keeps_light_scheme(app, url) {
            Color(0xff, 0xff, 0xff, 255)
        } else {
            settings::site_canvas(app)
        }
    } else {
        settings::page_color(app)
    }
}

/// `http`, `https`, and `file` pages. `ce://` pages and extensions keep the browser theme.
fn remote_document(app: &AppHandle, raw: &str) -> bool {
    remote_scheme(&paths::display_url(app, raw))
}

fn remote_scheme(shown: &str) -> bool {
    if shown.starts_with(paths::INTERNAL_SCHEME) || shown.starts_with("chrome-extension:") {
        return false;
    }
    let scheme = shown.split(':').next().unwrap_or("").to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "file")
}

pub(crate) fn popup_surface_color(app: &AppHandle) -> Color {
    let (r, g, b) = settings::popup_surface(app);
    Color(r, g, b, 255)
}

/// Paints the document the same color as the webview before React mounts.
/// Toast webviews stay transparent so the empty surface does not flash before the
/// toast pill animates in with its text.
/// Paints a side panel document with the page theme color before CSS and React mount.
pub(crate) fn panel_paint_script(color: Color) -> String {
    format!(
        r##"(function () {{
  var color = "#{r:02x}{g:02x}{b:02x}";
  var root = document.documentElement;
  var paint = function () {{
    root.style.backgroundColor = color;
    if (document.body) document.body.style.backgroundColor = color;
  }};
  paint();
  document.addEventListener("DOMContentLoaded", paint);
}})();"##,
        r = color.0,
        g = color.1,
        b = color.2,
    )
}

pub(crate) fn popup_paint_script(color: Color) -> String {
    format!(
        r##"(function () {{
  if (location.hash.indexOf("#/popup/") !== 0) return;
  var color = "#{r:02x}{g:02x}{b:02x}";
  var root = document.documentElement;
  root.dataset.popup = "true";
  var toast = location.hash.indexOf("#/popup/toast") === 0;
  if (toast) {{
    root.dataset.toast = "true";
    root.style.overflow = "hidden";
    color = "transparent";
  }}
  var paint = function () {{
    root.style.backgroundColor = color;
    if (document.body) document.body.style.backgroundColor = color;
  }};
  paint();
  document.addEventListener("DOMContentLoaded", paint);
}})();"##,
        r = color.0,
        g = color.1,
        b = color.2,
    )
}

// Toasts

const TOAST_WIDTH: f64 = 400.0;
const TOAST_HEIGHT: f64 = 52.0;
const TOAST_MARGIN: f64 = 16.0;

/// Where the toast sits in the page area, in logical pixels. The `toastPosition` setting picks the
/// corner or edge.
fn toast_rect(app: &AppHandle, window_label: &str) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let (position, size) = page_rect(app, window_label);
    let scale = app
        .get_window(window_label)
        .and_then(|window| window.scale_factor().ok())
        .unwrap_or(1.0);
    let left = position.x as f64 / scale;
    let top = position.y as f64 / scale;
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;
    let toast_width = TOAST_WIDTH.min((width - 16.0).max(200.0));
    let placement = settings::get(app).toast_position;
    let (vertical, horizontal) = placement.split_once('-').unwrap_or(("bottom", "right"));
    let x = match horizontal {
        "left" => TOAST_MARGIN,
        "center" => ((width - toast_width) / 2.0).max(8.0),
        _ => (width - toast_width - TOAST_MARGIN).max(8.0),
    };
    let y = match vertical {
        "top" => TOAST_MARGIN,
        _ => (height - TOAST_HEIGHT - TOAST_MARGIN).max(8.0),
    };
    (
        LogicalPosition::new(left + x, top + y),
        LogicalSize::new(toast_width, TOAST_HEIGHT),
    )
}

/// Moves every open toast to where the current settings place it.
pub fn place_all_toasts(app: &AppHandle) {
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    let windows: Vec<String> = with_state(app, |state| {
        state
            .windows
            .iter()
            .map(|chrome| chrome.label.clone())
            .collect()
    });
    for window in windows {
        place_toast(app, &window);
    }
}

/// Shows a toast over the window's pages. A newer toast replaces the old one.
/// `params` is the query string the toast page reads.
pub fn show_toast(app: &AppHandle, window_label: &str, params: &str) -> Result<(), String> {
    close_toast(app, window_label);
    let window = app
        .get_window(window_label)
        .ok_or("The browser window is missing.")?;
    let label = with_state(app, |state| {
        state.next_popup += 1;
        let label = format!("toast-{}", state.next_popup);
        state.chrome_mut(window_label)?.toast = Some(label.clone());
        Some(label)
    })
    .ok_or("The browser window is missing.")?;
    let url = paths::internal_url(app, &format!("popup/toast?{params}"));
    let home = url.to_string();
    // Transparent so the webview does not show an empty zinc bar before React paints the toast.
    let surface = Color(0, 0, 0, 0);
    let (position, size) = toast_rect(app, window_label);
    let builder = base_builder(app, &label, WebviewUrl::External(url))
        .disable_drag_drop_handler()
        .background_color(surface)
        .focused(false)
        .initialization_script(popup_paint_script(surface));
    match window.add_child(builder, position, size) {
        Ok(webview) => {
            webview2::hold_app_page(&webview, &home);
            if let Ok(main) = window.hwnd() {
                webview2::round_popup(
                    &webview,
                    main.0 as isize,
                    size.width,
                    size.height,
                    10.0,
                    true,
                );
            }
            Ok(())
        }
        Err(error) => {
            with_state(app, |state| {
                if let Some(chrome) = state.chrome_mut(window_label) {
                    chrome.toast = None;
                }
            });
            Err(error.to_string())
        }
    }
}

pub fn close_toast(app: &AppHandle, window_label: &str) {
    let label = with_state(app, |state| state.chrome_mut(window_label)?.toast.take());
    if let Some(webview) = label.and_then(|label| app.get_webview(&label)) {
        let _ = webview.close();
    }
}

fn place_toast(app: &AppHandle, window_label: &str) {
    let label = with_state(app, |state| state.chrome(window_label)?.toast.clone());
    let Some(webview) = label.and_then(|label| app.get_webview(&label)) else {
        return;
    };
    let (position, size) = toast_rect(app, window_label);
    let _ = webview.set_size(size);
    let _ = webview.set_position(position);
}

/// The page that was showing when a download took the navigation. The file address is kept
/// only when this tab was opened directly onto it.
fn session_url(tab: &Tab) -> String {
    crate::downloads::session_address(
        &tab.info.url,
        &crate::page_errors::previous_page(tab.info.id),
        &crate::downloads::noted_download_url(tab.info.id),
    )
}

/// One tab as it was when the session was saved.
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub favicon: Option<String>,
    pub muted: bool,
    pub group_id: Option<u32>,
    pub refresh_secs: u32,
    pub watch_changes: bool,
    /// Panels that were open on this tab. Older sessions leave this empty.
    pub side_panels: Vec<DockRecord>,
}

pub struct SessionState {
    pub tabs: Vec<SessionTab>,
    pub active: Option<usize>,
    pub groups: Vec<TabGroup>,
    /// Indexes into `tabs` and the divider ratio.
    pub split: Option<(usize, usize, f64)>,
}

pub fn session_tabs(app: &AppHandle) -> SessionState {
    with_state(app, |state| {
        let position = |id: u32| -> Option<usize> {
            let index = state.index_of(id)?;
            if state.tabs[index].info.ephemeral || state.tabs[index].shelf {
                return None;
            }
            let skipped = state.tabs[..index]
                .iter()
                .filter(|tab| tab.shelf || tab.info.ephemeral)
                .count();
            Some(index - skipped)
        };
        let tabs = state
            .tabs
            .iter()
            .filter(|tab| !tab.info.ephemeral && !tab.shelf)
            .map(|tab| SessionTab {
                url: session_url(tab),
                title: tab.info.title.clone(),
                pinned: tab.info.pinned,
                favicon: tab.info.favicon.clone(),
                muted: tab.info.muted,
                group_id: tab.info.group_id,
                refresh_secs: tab.info.refresh_secs,
                watch_changes: tab.info.watch_changes,
                side_panels: tab.panels.iter().map(dock_record).collect(),
            })
            .collect();
        let active = state.active_of(WINDOW).and_then(position);
        let split = state.chrome(WINDOW).and_then(|chrome| {
            let split = chrome.split?;
            Some((position(split.left)?, position(split.right)?, split.ratio))
        });
        SessionState {
            tabs,
            active,
            groups: state.groups.clone(),
            split,
        }
    })
}

pub struct RestoreState {
    pub tabs: Vec<SessionTab>,
    pub active: Option<usize>,
    pub groups: Vec<TabGroup>,
    pub split: Option<(usize, usize, f64)>,
}

/// Restored tabs get their entry back but no page view until they are selected.
pub fn restore(app: &AppHandle, restored: RestoreState) -> Result<(), String> {
    // Both open and update publish a full snapshot. Keep incomplete strips
    // (and their session saves) private, including on early error returns.
    let hold = TabEmitHold::new();
    let result = restore_metadata(app, restored);
    drop(hold);
    flush_held_tab_emit(app);
    let (target, ids) = result?;
    let shown = match target {
        Some(id) => select_restored(app, id),
        None => create_tab(app, None, false, None).map(|_| ()),
    };
    load_restored_later(app, ids);
    shown
}

fn restore_metadata(app: &AppHandle, restored: RestoreState) -> Result<(Option<u32>, Vec<u32>), String> {
    let mut ids = Vec::new();
    let mut memberships = Vec::new();
    for tab in restored.tabs {
        let url = resolve(app, &tab.url);
        let recorded = crate::downloads::is_recorded(app, url.as_str());
        let id = open(
            app,
            OpenTab {
                background: true,
                pinned: tab.pinned,
                title: Some(tab.title),
                lazy: true,
                window: WINDOW.to_string(),
                muted: tab.muted,
                keep_bookmarks: true,
                history_quiet: tab.pinned,
                ..OpenTab::new(url)
            },
        )?;
        let refresh_secs = tab.refresh_secs;
        let watch_changes = tab.watch_changes;
        update(app, id, |entry| {
            entry.info.favicon = tab.favicon;
            entry.info.refresh_secs = refresh_secs;
            entry.info.watch_changes = watch_changes;
            entry.restore_address = Some(entry.info.url.clone());
            entry.hold_download = recorded;
        });
        if !tab.side_panels.is_empty() {
            crate::automation::panel::install_tab_dock(app, id, &tab.side_panels);
        }
        memberships.push((id, tab.group_id));
        ids.push(id);
    }
    // Groups are attached once every tab exists. Attaching them while tabs open would drop
    // each group that has no tab yet.
    with_state(app, |state| {
        state.groups = restored
            .groups
            .into_iter()
            .map(|mut group| {
                group.color = group_color(&group.color);
                group.window = WINDOW.to_string();
                if !crate::privacy::known_container(app, &group.container) {
                    group.container.clear();
                }
                group
            })
            .collect();
        state.next_group = state.groups.iter().map(|group| group.id).max().unwrap_or(0) + 1;
        for (id, group) in &memberships {
            if let Some(tab) = state.tab_mut(*id) {
                tab.info.group_id = *group;
            }
        }
        state.normalize_groups();
        if let Some((left, right, ratio)) = restored.split {
            if let (Some(left), Some(right)) = (ids.get(left), ids.get(right)) {
                let same_strip = state
                    .index_of(*left)
                    .zip(state.index_of(*right))
                    .is_some_and(|(a, b)| {
                        !state.tabs[a].info.pinned
                            && !state.tabs[b].info.pinned
                    });
                if same_strip && left != right {
                    if let Some(chrome) = state.chrome_mut(WINDOW) {
                        chrome.split = Some(Split {
                            left: *left,
                            right: *right,
                            ratio: clamp_ratio(ratio),
                        });
                    }
                }
            }
        }
    });
    let target = {
        restored
            .active
            .and_then(|index| ids.get(index))
            .or_else(|| ids.first())
            .copied()
    };
    #[cfg(debug_assertions)]
    crate::debug::performance::mark("metadata_ready");
    Ok((target, ids))
}

fn clamp_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(0.2, 0.8)
    } else {
        0.5
    }
}

// Audio

/// Mutes or unmutes each page view in `window` to match its tab and the background-mute setting.
pub fn apply_audio(app: &AppHandle, window: &str) {
    let background = settings::get(app).mute_background_tabs;
    let changes = with_state(app, |state| {
        let ids: Vec<u32> = state
            .indexes_in(window)
            .into_iter()
            .map(|index| state.tabs[index].info.id)
            .collect();
        let mut changes = Vec::new();
        for id in ids {
            let foreground = state.is_foreground(id);
            let Some(tab) = state.tab_mut(id) else {
                continue;
            };
            let Some(label) = tab.webview.clone() else {
                continue;
            };
            let muted = tab.info.muted || (background && !foreground);
            if tab.applied_mute != Some(muted) {
                tab.applied_mute = Some(muted);
                changes.push((label, muted));
            }
        }
        changes
    });
    for (label, muted) in changes {
        if let Some(webview) = app.get_webview(&label) {
            webview2::set_muted(&webview, muted);
        }
    }
}

pub fn apply_audio_all(app: &AppHandle) {
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    for window in browser_labels(app) {
        apply_audio(app, &window);
    }
}

pub fn update_audio(app: &AppHandle, id: u32, audible: bool) {
    let heard = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        if tab.info.audible == audible {
            return None;
        }
        tab.info.audible = audible;
        tab.last_heard = Instant::now();
        // The webview can be left silent after a background mute. Starting playback asks again.
        if audible && !tab.info.muted {
            tab.applied_mute = None;
        }
        Some(state.tab_window(id))
    });
    let Some(window) = heard else {
        return;
    };
    if let Some(window) = window {
        apply_audio(app, &window);
    }
    emit_tabs(app);
    // Muted video never raises this. The page script pauses that on its own.
    if audible {
        if let Some(webview) = page_view(app, id) {
            let _ = webview.eval("if (window.__ceStopAutoplay) window.__ceStopAutoplay()");
        }
    }
}

pub fn set_muted(app: &AppHandle, ids: &[u32], muted: bool) -> Result<(), String> {
    let windows = with_state(app, |state| {
        let mut windows = Vec::new();
        for id in ids {
            if let Some(tab) = state.tab_mut(*id) {
                tab.info.muted = muted;
                tab.applied_mute = None;
                if !windows.contains(&tab.info.window) {
                    windows.push(tab.info.window.clone());
                }
            }
        }
        windows
    });
    if windows.is_empty() {
        return Err("That tab is no longer open.".into());
    }
    for window in windows {
        apply_audio(app, &window);
    }
    emit_tabs(app);
    Ok(())
}

/// Mutes the selected tabs, or unmutes them when every one is already muted.
pub fn toggle_selected_muted(app: &AppHandle) -> Result<(), String> {
    let window = focused_window(app);
    let (ids, all_muted) = with_state(app, |state| {
        let ids = state.selection_in_order(Some(&window));
        let all_muted = ids.iter().all(|id| {
            state
                .index_of(*id)
                .is_some_and(|index| state.tabs[index].info.muted)
        });
        (ids, all_muted)
    });
    if ids.is_empty() {
        return Ok(());
    }
    set_muted(app, &ids, !all_muted)
}

// Sleep

pub(crate) fn teams_page(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|url| {
        url.scheme() == "https"
            && url.port().is_none()
            && matches!(url.host_str(), Some("teams.microsoft.com" | "teams.cloud.microsoft" | "teams.live.com"))
    })
}

pub(crate) fn meeting_state(app: &AppHandle, id: u32, source: &str, live: bool) {
    if teams_page(source) {
        with_state(app, |state| {
            if let Some(tab) = state.tab_mut(id)
                && teams_page(&tab.info.url)
            {
                tab.meeting_live = live;
            }
        });
    }
}

/// Tabs the sleep timer may suspend now.
pub fn sleep_candidates(app: &AppHandle) -> Vec<u32> {
    let sleep = settings::get(app).tab_sleep;
    if !sleep.enabled {
        return Vec::new();
    }
    let after = if crate::system::saver_active(app) {
        Duration::from_secs(5)
    } else {
        Duration::from_secs(u64::from(sleep.minutes) * 60)
    };
    with_state(app, |state| {
        let shown = state.shown_labels();
        let residents: Vec<u32> = state
            .windows
            .iter()
            .filter_map(|chrome| chrome.bookmarks)
            .collect();
        state
            .tabs
            .iter()
            .filter(|tab| {
                tab.webview
                    .as_ref()
                    .is_some_and(|label| !shown.contains(label))
                    && !tab.hidden
                    && !tab.info.sleeping
                    && !tab.info.audible
                    && !tab.meeting_live
                    && !residents.contains(&tab.info.id)
                    && !tab.preloaded_new_tab
                    && !tab.info.loading
                    && !tab.info.pinned
                    && !tab.info.automated
                    && tab.last_shown.elapsed() >= after
                    && tab.last_heard.elapsed() >= after
                    && !sleep.never_sleeps(&tab.info.url)
            })
            .map(|tab| tab.info.id)
            .filter(|id| !state.is_foreground(*id))
            .collect()
    })
}

pub fn sleep_tab(app: &AppHandle, id: u32) -> Result<(), String> {
    crate::engine::reject_hosted(app, id, "Sleeping a tab")?;
    let eligible = with_state(app, |state| {
        if state.is_foreground(id) {
            return Err("The tab on screen can't sleep.".to_string());
        }
        let tab = state
            .tabs
            .iter()
            .find(|tab| tab.info.id == id)
            .ok_or("That tab is no longer open.")?;
        let ready = !tab.info.pinned && !tab.info.sleeping && !tab.hidden && tab.webview.is_some();
        Ok(ready && !tab.preloaded_new_tab && !state.is_resident_bookmarks(id))
    })?;
    if !eligible {
        return Ok(());
    }
    let used = crate::status::tab_memory(app, id).unwrap_or(0);
    let label = with_state(app, |state| {
        if state.is_foreground(id) {
            return None;
        }
        let tab = state.tab_mut(id)?;
        if tab.info.pinned || tab.info.sleeping || tab.hidden || tab.meeting_live {
            return None;
        }
        let label = tab.webview.clone()?;
        tab.hidden = true;
        tab.info.sleep_saved = used;
        Some(label)
    });
    if let Some(webview) = label.and_then(|label| app.get_webview(&label)) {
        webview2::suspend(app, &webview, id);
    }
    Ok(())
}

pub fn sleep_other_tabs(app: &AppHandle, id: u32) -> Result<(), String> {
    let ids = with_state(app, |state| {
        let Some(window) = state.tab_window(id) else {
            return Vec::new();
        };
        state
            .indexes_in(&window)
            .into_iter()
            .map(|index| state.tabs[index].info.id)
            .filter(|other| *other != id && !state.is_foreground(*other))
            .collect::<Vec<_>>()
    });
    for other in ids {
        let _ = sleep_tab(app, other);
    }
    Ok(())
}

/// Sleeps every selected tab that is not on screen.
pub fn sleep_selected(app: &AppHandle, window: &str) -> Result<(), String> {
    let ids = with_state(app, |state| {
        state
            .selection_in_order(Some(window))
            .into_iter()
            .filter(|id| !state.is_foreground(*id))
            .collect::<Vec<_>>()
    });
    for id in ids {
        let _ = sleep_tab(app, id);
    }
    Ok(())
}

/// Called when WebView2 answers a suspend request.
pub fn finish_sleep(app: &AppHandle, id: u32, suspended: bool) {
    let result = with_state(app, |state| {
        let foreground = state.is_foreground(id);
        let tab = state.tab_mut(id)?;
        let label = tab.webview.clone()?;
        if suspended && tab.hidden && !foreground {
            tab.info.sleeping = true;
            return Some((label, false));
        }
        // Shown again while the request ran, or WebView2 refused: make the page visible again.
        tab.hidden = false;
        tab.info.sleeping = false;
        tab.info.sleep_saved = 0;
        Some((label, true))
    });
    let Some((label, wake)) = result else {
        return;
    };
    if wake {
        if let Some(webview) = app.get_webview(&label) {
            webview2::wake(&webview);
        }
    }
    emit_tabs(app);
}

/// Adds the tab's site to the never-sleep list.
pub fn never_sleep_site(app: &AppHandle, id: u32) -> Result<(), String> {
    let url = with_state(app, |state| {
        state
            .index_of(id)
            .map(|index| state.tabs[index].info.url.clone())
    })
    .ok_or("That tab is no longer open.")?;
    let site = settings::sleep_site_key(&url);
    if site.is_empty() {
        return Err("This page has no site to remember.".into());
    }
    settings::update(app, |settings| {
        if !settings.tab_sleep.never_sleep_sites.contains(&site) {
            settings.tab_sleep.never_sleep_sites.push(site);
        }
    })?;
    let sleeping = with_state(app, |state| {
        state
            .index_of(id)
            .is_some_and(|index| state.tabs[index].info.sleeping || state.tabs[index].hidden)
    });
    if sleeping {
        finish_sleep(app, id, false);
    }
    Ok(())
}

// Split view

/// Shows `id` beside the active tab, active on the left.
pub fn split_with(app: &AppHandle, id: u32) -> Result<(), String> {
    let window = with_state(app, |state| {
        let window = state.tab_window(id).ok_or("That tab is no longer open.")?;
        let active = state
            .active_of(&window)
            .ok_or("Open a tab to split with first.")?;
        if active == id {
            return Err("Choose a different tab to split with.".to_string());
        }
        let (Some(left_index), Some(right_index)) = (state.index_of(active), state.index_of(id))
        else {
            return Err("That tab is no longer open.".to_string());
        };
        let (left_tab, right_tab) = (&state.tabs[left_index].info, &state.tabs[right_index].info);
        if left_tab.pinned || right_tab.pinned {
            return Err("Pinned tabs can't be split. Unpin the tab first.".to_string());
        }
        let group = left_tab.group_id;
        let mut tab = state.tabs.remove(right_index);
        tab.info.group_id = group;
        let left_index = state.index_of(active).unwrap_or(0);
        state.tabs.insert(left_index + 1, tab);
        state.normalize_groups();
        state.end_split_with(active);
        state.end_split_with(id);
        if let Some(chrome) = state.chrome_mut(&window) {
            chrome.split = Some(Split {
                left: active,
                right: id,
                ratio: 0.5,
            });
        }
        Ok(window)
    })?;
    ensure_webview(app, id)?;
    place_pages(app, &window, true);
    emit_tabs(app);
    focus_active(app, &window);
    Ok(())
}

/// Opens `url` in a new tab on the right half of a split with the active tab.
pub fn open_in_split(app: &AppHandle, window: &str, url: &str) -> Result<u32, String> {
    let index = with_state(app, |state| {
        let active = state.active_of(window)?;
        state.local_index(active).map(|(_, local)| local + 1)
    });
    let id = create_tab_on(app, window, Some(url.to_string()), true, index)?;
    split_with(app, id)?;
    Ok(id)
}

pub fn swap_split(app: &AppHandle, window: &str) -> Result<(), String> {
    let changed = with_state(app, |state| {
        let chrome = state.chrome_mut(window)?;
        let split = chrome.split.as_mut()?;
        std::mem::swap(&mut split.left, &mut split.right);
        split.ratio = 1.0 - split.ratio;
        Some(())
    });
    if changed.is_some() {
        place_pages(app, window, true);
        emit_tabs(app);
    }
    Ok(())
}

pub fn exit_split(app: &AppHandle, window: &str) -> Result<(), String> {
    let changed = with_state(app, |state| state.chrome_mut(window)?.split.take());
    if changed.is_some() {
        place_pages(app, window, true);
        emit_tabs(app);
        focus_active(app, window);
    }
    Ok(())
}

pub fn set_split_ratio(app: &AppHandle, window: &str, ratio: f64) {
    let changed = with_state(app, |state| {
        let split = state.chrome_mut(window)?.split.as_mut()?;
        let ratio = clamp_ratio(ratio);
        if (split.ratio - ratio).abs() < 0.001 {
            return None;
        }
        split.ratio = ratio;
        Some(())
    });
    if changed.is_some() {
        place_pages(app, window, true);
        emit_tabs(app);
    }
}

pub fn set_devtools_ratio(app: &AppHandle, window: &str, ratio: f64) {
    let (_, page) = page_rect(app, window);
    let ratio = clamp_devtools_ratio(ratio, page.width as f64, window_width(app, window));
    let changed = with_state(app, |state| {
        let active = state.active_of(window);
        let devtools = &mut state.chrome_mut(window)?.devtools;
        if !active.is_some_and(|id| devtools.wants(id)) {
            return None;
        }
        if (devtools.ratio - ratio).abs() < 0.001 {
            return None;
        }
        devtools.ratio = ratio;
        Some(())
    });
    if changed.is_some() {
        place_pages(app, window, true);
        emit_tabs(app);
    }
}

/// A page view took focus. Clicking into the other half of a split makes that tab active,
/// and clicking a tab while a peek is open closes the peek.
pub fn page_focused(app: &AppHandle, id: u32) {
    let Some(window) = with_state(app, |state| state.tab_window(id)) else {
        return;
    };
    if !crate::peek::ignore_page_focus(&window) {
        crate::peek::dismiss(app, &window);
    }
    let changed = with_state(app, |state| {
        let chrome = state.chrome(&window)?;
        let split = chrome.split?;
        let active = chrome.active?;
        let in_split = |tab: u32| tab == split.left || tab == split.right;
        if active == id || !in_split(id) || !in_split(active) {
            return None;
        }
        state.set_window_active(&window, Some(id));
        state.select_only(id);
        Some(())
    });
    if changed.is_some() {
        place_pages(app, &window, true);
        emit_tabs(app);
    }
}

/// Re-focuses the window's active page. Used after a view drawn over the pages closes.
pub fn refocus(app: &AppHandle, window: &str) {
    focus_active(app, window);
}

// Groups

pub fn create_group(app: &AppHandle, ids: &[u32]) -> Result<u32, String> {
    let group = with_state(app, |state| {
        let first = ids
            .iter()
            .find_map(|id| state.index_of(*id))
            .ok_or("Those tabs are no longer open.")?;
        let window = state.tabs[first].info.window.clone();
        let members: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| {
                state.index_of(*id).is_some_and(|index| {
                    let tab = &state.tabs[index].info;
                    tab.window == window && !tab.pinned
                })
            })
            .collect();
        if members.is_empty() {
            return Err("Pinned tabs can't be grouped.".to_string());
        }
        let id = state.next_group;
        state.next_group += 1;
        let used: Vec<String> = state
            .groups
            .iter()
            .map(|group| group.color.clone())
            .collect();
        let color = GROUP_COLORS
            .iter()
            .skip(1)
            .find(|color| !used.iter().any(|used| used == *color))
            .unwrap_or(&GROUP_COLORS[1]);
        state.groups.push(TabGroup {
            id,
            name: String::new(),
            color: (*color).to_string(),
            collapsed: false,
            window,
            container: String::new(),
        });
        for member in &members {
            if let Some(tab) = state.tab_mut(*member) {
                tab.info.group_id = Some(id);
            }
        }
        state.normalize_groups();
        Ok(id)
    })?;
    emit_tabs(app);
    Ok(group)
}

pub fn add_to_group(app: &AppHandle, ids: &[u32], group: u32) -> Result<(), String> {
    with_state(app, |state| {
        let window = state
            .groups
            .iter()
            .find(|item| item.id == group)
            .map(|item| item.window.clone())
            .ok_or("That group no longer exists.")?;
        for id in ids {
            if let Some(tab) = state.tab_mut(*id) {
                if tab.info.window == window && !tab.info.pinned {
                    tab.info.group_id = Some(group);
                }
            }
        }
        state.normalize_groups();
        Ok::<(), String>(())
    })?;
    emit_tabs(app);
    Ok(())
}

pub fn remove_from_group(app: &AppHandle, ids: &[u32]) -> Result<(), String> {
    with_state(app, |state| {
        for id in ids {
            let Some(index) = state.index_of(*id) else {
                continue;
            };
            let Some(group) = state.tabs[index].info.group_id else {
                continue;
            };
            // The tab leaves at the end of its group so the rest stays together.
            let mut tab = state.tabs.remove(index);
            tab.info.group_id = None;
            let last = state
                .tabs
                .iter()
                .rposition(|other| other.info.group_id == Some(group))
                .map(|at| at + 1)
                .unwrap_or(index.min(state.tabs.len()));
            state.tabs.insert(last, tab);
        }
        state.normalize_groups();
    });
    emit_tabs(app);
    Ok(())
}

pub fn update_group(
    app: &AppHandle,
    id: u32,
    name: Option<String>,
    color: Option<String>,
    collapsed: Option<bool>,
) -> Result<(), String> {
    with_state(app, |state| {
        let group = state
            .groups
            .iter_mut()
            .find(|group| group.id == id)
            .ok_or("That group no longer exists.")?;
        if let Some(name) = name {
            group.name = name.trim().chars().take(60).collect();
        }
        if let Some(color) = color {
            group.color = group_color(&color);
        }
        if let Some(collapsed) = collapsed {
            group.collapsed = collapsed;
        }
        Ok::<(), String>(())
    })?;
    emit_tabs(app);
    Ok(())
}

pub fn ungroup(app: &AppHandle, id: u32) -> Result<(), String> {
    with_state(app, |state| {
        for tab in &mut state.tabs {
            if tab.info.group_id == Some(id) {
                tab.info.group_id = None;
            }
        }
        state.normalize_groups();
    });
    emit_tabs(app);
    Ok(())
}

pub fn close_group(app: &AppHandle, id: u32) -> Result<(), String> {
    let (ids, group) = with_state(app, |state| {
        let ids: Vec<u32> = state
            .tabs
            .iter()
            .filter(|tab| tab.info.group_id == Some(id))
            .map(|tab| tab.info.id)
            .collect();
        let group = state
            .groups
            .iter()
            .find(|group| group.id == id)
            .map(|group| {
                (
                    group.window.clone(),
                    ClosedGroup {
                        name: group.name.clone(),
                        color: group.color.clone(),
                        container: group.container.clone(),
                    },
                )
            });
        (ids, group)
    });
    let Some((window, group)) = group else {
        return Err("That group no longer exists.".into());
    };
    let entry = close_many(app, &ids, "group", Some(group))?;
    crate::undo::offer_closed(app, &window, entry);
    Ok(())
}

/// A group's name and the title and address of each of its tabs, for bookmarking.
pub fn group_links(app: &AppHandle, id: u32) -> Result<(String, Vec<(String, String)>), String> {
    with_state(app, |state| {
        let group = state
            .groups
            .iter()
            .find(|group| group.id == id)
            .ok_or("That group no longer exists.")?;
        let links = state
            .tabs
            .iter()
            .filter(|tab| tab.info.group_id == Some(id) && tab.info.url != paths::NEW_TAB)
            .map(|tab| (tab.info.title.clone(), tab.info.url.clone()))
            .collect::<Vec<_>>();
        if links.is_empty() {
            return Err("This group has no pages to save.".to_string());
        }
        Ok((group.name.clone(), links))
    })
}

const MAX_GROUP_OPEN: usize = 50;

/// Opens links as a new group named `name` at the end of the window's strip. The first tab is shown.
pub fn open_as_group(
    app: &AppHandle,
    window: &str,
    name: &str,
    links: &[(String, String)],
) -> Result<u32, String> {
    let links: Vec<&(String, String)> = links
        .iter()
        .filter(|(_, url)| !url.trim().is_empty())
        .take(MAX_GROUP_OPEN)
        .collect();
    if links.is_empty() {
        return Err("That folder has no links to open.".into());
    }
    let mut ids = Vec::new();
    for (position, (title, url)) in links.iter().enumerate() {
        let id = open(
            app,
            OpenTab {
                background: position > 0,
                lazy: position > 0,
                title: Some(title.clone()),
                window: window.to_string(),
                ..OpenTab::new(resolve(app, url))
            },
        )?;
        ids.push(id);
    }
    let group = create_group(app, &ids)?;
    update_group(app, group, Some(name.to_string()), None, None)?;
    Ok(group)
}

/// Groups the window's loose tabs by site. Sites with one tab stay as they are.
/// Returns how many groups were made or grew.
pub fn group_by_site(app: &AppHandle, window: &str) -> Result<usize, String> {
    let plan = with_state(app, |state| {
        let mut by_site: Vec<(String, Vec<u32>)> = Vec::new();
        for index in state.strip_indexes(window) {
            let tab = &state.tabs[index].info;
            if tab.pinned || tab.group_id.is_some() {
                continue;
            }
            let site = paths::site_of(&tab.url);
            if site.is_empty() {
                continue;
            }
            match by_site.iter_mut().find(|(key, _)| *key == site) {
                Some((_, ids)) => ids.push(tab.id),
                None => by_site.push((site, vec![tab.id])),
            }
        }
        by_site
            .into_iter()
            .filter_map(|(site, ids)| {
                let existing = state.groups.iter().find(|group| {
                    group.window == window
                        && group.name.eq_ignore_ascii_case(&site)
                        && state.tabs.iter().any(|tab| {
                            tab.info.group_id == Some(group.id)
                        })
                });
                match existing {
                    Some(group) => Some((site, ids, Some(group.id))),
                    None if ids.len() >= 2 => Some((site, ids, None)),
                    None => None,
                }
            })
            .collect::<Vec<_>>()
    });
    let count = plan.len();
    for (site, ids, existing) in plan {
        match existing {
            Some(group) => add_to_group(app, &ids, group)?,
            None => {
                let group = create_group(app, &ids)?;
                update_group(app, group, Some(site), None, None)?;
            }
        }
    }
    Ok(count)
}

pub fn new_tab_in_group(app: &AppHandle, id: u32) -> Result<u32, String> {
    let (window, index) = with_state(app, |state| {
        let last = state
            .tabs
            .iter()
            .rposition(|tab| tab.info.group_id == Some(id))?;
        let tab_id = state.tabs[last].info.id;
        let (window, local) = state.local_index(tab_id)?;
        if let Some(group) = state.groups.iter_mut().find(|group| group.id == id) {
            group.collapsed = false;
        }
        Some((window, local + 1))
    })
    .ok_or("That group no longer exists.")?;
    let url = fresh_tab_url(app);
    open(
        app,
        OpenTab {
            index: Some(index),
            window,
            group: Some(id),
            ..OpenTab::new(url)
        },
    )
}


pub fn create_ephemeral_tab(app: &AppHandle, window: &str) -> Result<u32, String> {
    let url = fresh_tab_url(app);
    open(
        app,
        OpenTab {
            ephemeral: true,
            window: window.to_string(),
            ..OpenTab::new(url)
        },
    )
}

/// Tabs in this group load again, because a page view cannot change profile after it is created.
pub fn set_group_container(app: &AppHandle, group_id: u32, container: &str) -> Result<(), String> {
    if !crate::privacy::known_container(app, container) {
        return Err("That container no longer exists.".into());
    }
    let ids = with_state(app, |state| {
        let group = state
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or("That group no longer exists.")?;
        group.container = container.to_string();
        Ok::<Vec<u32>, String>(
            state
                .tabs
                .iter()
                .filter(|tab| tab.info.group_id == Some(group_id))
                .map(|tab| tab.info.id)
                .collect(),
        )
    })?;
    for id in ids {
        rebuild_page(app, id)?;
    }
    emit_tabs(app);
    Ok(())
}

pub fn clear_container(app: &AppHandle, container: &str) {
    let ids = with_state(app, |state| {
        let group_ids: Vec<u32> = state
            .groups
            .iter()
            .filter(|group| group.container == container)
            .map(|group| group.id)
            .collect();
        for group in &mut state.groups {
            if group.container == container {
                group.container.clear();
            }
        }
        state
            .tabs
            .iter()
            .filter(|tab| tab.info.group_id.is_some_and(|id| group_ids.contains(&id)))
            .map(|tab| tab.info.id)
            .collect::<Vec<_>>()
    });
    for id in ids {
        let _ = rebuild_page(app, id);
    }
    emit_tabs(app);
}

fn rebuild_page(app: &AppHandle, id: u32) -> Result<(), String> {
    let saved = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        let webview = tab.webview.take();
        let url = tab.info.url.clone();
        let window = tab.info.window.clone();
        tab.info.loaded = false;
        tab.info.loading = false;
        tab.painted = false;
        tab.blank = false;
        tab.blank_next = false;
        tab.hidden = false;
        tab.info.sleeping = false;
        Some((webview, url, window))
    });
    let Some((webview, url, window)) = saved else {
        return Ok(());
    };
    retire_webview(app, webview);
    let resolved = resolve(app, &url);
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.pending_url = Some(resolved);
        }
    });
    let active = with_state(app, |state| state.active_of(&window) == Some(id));
    if active {
        ensure_webview(app, id)?;
        place_pages(app, &window, true);
        focus_active(app, &window);
    }
    Ok(())
}

const REFRESH_CHOICES: &[u32] = &[0, 15, 30, 60, 300, 900];

pub fn set_refresh(app: &AppHandle, id: u32, secs: u32, watch: bool) -> Result<(), String> {
    let secs = if REFRESH_CHOICES.contains(&secs) {
        secs
    } else {
        0
    };
    let found = with_state(app, |state| {
        let tab = state.tab_mut(id)?;
        tab.info.refresh_secs = secs;
        tab.info.watch_changes = watch && secs > 0;
        tab.last_refresh = Instant::now();
        tab.content_mark = None;
        if secs == 0 {
            tab.info.changed = false;
        }
        Some(())
    });
    if found.is_none() {
        return Err("That tab is no longer open.".into());
    }
    emit_tabs(app);
    Ok(())
}

/// Tabs whose reload interval has elapsed. The bool is whether to compare page text first.
pub fn refresh_due(app: &AppHandle) -> Vec<(u32, bool)> {
    if app.try_state::<Tabs>().is_none() {
        return Vec::new();
    }
    with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter(|tab| {
                tab.info.refresh_secs > 0
                    && tab.webview.is_some()
                    && !tab.info.sleeping
                    && !tab.hidden
                    && !tab.info.loading
                    && tab.info.url.starts_with("http")
                    && tab.last_refresh.elapsed()
                        >= Duration::from_secs(u64::from(tab.info.refresh_secs))
            })
            .map(|tab| (tab.info.id, tab.info.watch_changes))
            .collect()
    })
}

pub fn stamp_refresh(app: &AppHandle, id: u32) {
    with_state(app, |state| {
        if let Some(tab) = state.tab_mut(id) {
            tab.last_refresh = Instant::now();
        }
    });
}

/// Remembers the page text fingerprint. Returns true the first time it differs from a stored one.
pub fn note_content(app: &AppHandle, id: u32, mark: &str) -> bool {
    with_state(app, |state| {
        let Some(tab) = state.tab_mut(id) else {
            return false;
        };
        let changed = tab
            .content_mark
            .as_deref()
            .is_some_and(|previous| previous != mark);
        tab.content_mark = Some(mark.to_string());
        if changed {
            tab.info.changed = true;
        }
        changed
    })
}

/// Runs saved page scripts again in every open http(s) tab.
pub fn reinject_scripting(app: &AppHandle) {
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    let pages = with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter_map(|tab| {
                let label = tab.webview.clone()?;
                (tab.info.url.starts_with("http://") || tab.info.url.starts_with("https://"))
                    .then(|| (label, tab.info.url.clone()))
            })
            .collect::<Vec<_>>()
    });
    for (label, url) in pages {
        let script = crate::scripting::injection(app, &url);
        if script.is_empty() {
            continue;
        }
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.eval(script);
        }
    }
}

/// Runs the page-control script again in every open http(s) tab.
pub fn reinject_page_rules(app: &AppHandle) {
    if app.try_state::<Tabs>().is_none() {
        return;
    }
    let pages = with_state(app, |state| {
        state
            .tabs
            .iter()
            .filter_map(|tab| {
                let label = tab.webview.clone()?;
                (tab.info.url.starts_with("http://") || tab.info.url.starts_with("https://"))
                    .then(|| (label, tab.info.url.clone()))
            })
            .collect::<Vec<_>>()
    });
    for (label, url) in pages {
        let script = crate::page_rules::injection(app, &url);
        if script.is_empty() {
            continue;
        }
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.eval(script);
        }
    }
}

pub fn run_zapper(app: &AppHandle, id: u32) -> Result<(), String> {
    let webview = page_view(app, id).ok_or("This page is not loaded yet.")?;
    webview
        .eval(crate::page_rules::zapper_script())
        .map_err(|error| error.to_string())
}

pub fn run_inspector(app: &AppHandle, id: u32) -> Result<(), String> {
    let webview = page_view(app, id).ok_or("This page is not loaded yet.")?;
    webview
        .eval(crate::page_rules::inspector_script())
        .map_err(|error| error.to_string())
}

/// Browser window that shows tab `id`.
pub fn tab_window_label(app: &AppHandle, id: u32) -> Option<String> {
    with_state(app, |state| state.tab_window(id))
}

pub fn tab_page_url(app: &AppHandle, id: u32) -> Option<String> {
    with_state(app, |state| {
        state
            .index_of(id)
            .map(|index| state.tabs[index].info.url.clone())
    })
}

/// The tab's current address. `None` when the tab list is busy, so a mouse hook can skip
/// the lookup instead of waiting on the UI thread.
pub fn try_tab_url(app: &AppHandle, id: u32) -> Option<String> {
    let state = app.try_state::<Tabs>()?;
    let guard = state.inner().0.try_lock().ok()?;
    guard
        .index_of(id)
        .map(|index| guard.tabs[index].info.url.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bounds_only_write_changed_dimensions() {
        use crate::engine::PageBounds;
        let page = PageBounds { x: 0, y: 90, width: 800, height: 600, parked: false };
        assert_eq!(bounds_changes(None, page), (true, true));
        assert_eq!(bounds_changes(Some(page), page), (false, false));
        let parked = PageBounds { x: -10000, y: -10000, parked: true, ..page };
        assert_eq!(bounds_changes(Some(page), parked), (false, true));
        assert_eq!(bounds_changes(Some(parked), page), (false, true));
        let resized = PageBounds { width: 850, ..page };
        assert_eq!(bounds_changes(Some(page), resized), (true, false));
    }

    #[test]
    fn resize_bursts_keep_one_worker_and_a_final_pass() {
        let mut chrome = WindowChrome::new(WINDOW, UI);
        assert!(chrome.queue_resize());
        assert!(!chrome.queue_resize());
        assert!(chrome.take_resize());
        assert!(!chrome.queue_resize());
        assert!(chrome.take_resize());
        assert!(!chrome.take_resize());
        assert!(chrome.queue_resize());
    }

    #[test]
    fn delayed_activation_never_reselects_a_moved_closed_or_background_tab() {
        let mut state = state(vec![tab(1, None), tab(2, None)], &[]);
        state.set_window_active(WINDOW, Some(1));
        assert!(still_active(&state, WINDOW, 1));
        state.set_window_active(WINDOW, Some(2));
        assert!(!still_active(&state, WINDOW, 1));
        state.tabs[1].info.window = "second".into();
        assert!(!still_active(&state, WINDOW, 2));
        state.tabs.clear();
        assert!(!still_active(&state, WINDOW, 2));
    }

    #[test]
    fn teams_pip_requires_an_exact_secure_origin() {
        assert!(teams_page("https://teams.microsoft.com/v2/"));
        assert!(teams_page("https://teams.cloud.microsoft/meet"));
        assert!(teams_page("https://teams.live.com/"));
        assert!(!teams_page("https://teams.microsoft.com.example.org/"));
        assert!(!teams_page("https://teams.microsoft.com@other.example/"));
        assert!(!teams_page("http://teams.microsoft.com/"));
        assert!(!teams_page("https://teams.microsoft.com:444/"));
    }

    #[test]
    fn a_controller_zoom_snaps_to_the_nearest_page_step() {
        assert_eq!(super::nearest_page_zoom(1.0, 1.0), 1.0);
        assert_eq!(super::nearest_page_zoom(0.9, 1.12), 1.1);
        assert_eq!(super::nearest_page_zoom(0.9, 0.67), 0.67);
        // Halfway between 100% and 110% stays on the current step.
        assert_eq!(super::nearest_page_zoom(1.0, 1.05), 1.0);
        assert_eq!(super::nearest_page_zoom(1.1, 1.05), 1.1);
    }

    #[test]
    fn a_document_reset_to_100_percent_is_not_a_chosen_zoom() {
        assert!(super::zoom_factor_is_document_reset(0.9, 1.0));
        assert!(super::zoom_factor_is_document_reset(0.75, 1.01));
        assert!(!super::zoom_factor_is_document_reset(1.0, 1.0));
        assert!(!super::zoom_factor_is_document_reset(0.9, 1.1));
        assert!(!super::zoom_factor_is_document_reset(0.75, 0.8));
    }

    #[test]
    fn page_zoom_follows_the_site_and_stays_for_one_site() {
        assert_eq!(
            zoom_for_navigation("https://a.example/one", "https://a.example/two", 0.75, 0.75),
            None
        );
        assert_eq!(
            zoom_for_navigation("https://a.example/one", "https://a.example/two", 0.9, 0.75),
            None
        );
        assert_eq!(
            zoom_for_navigation("https://a.example/", "https://b.example/", 0.9, 0.75),
            Some(0.75)
        );
        assert_eq!(
            zoom_for_navigation("https://a.example/", "https://b.example/", 0.75, 0.75),
            None
        );
        assert_eq!(
            zoom_for_navigation("ce://newtab", "https://a.example/", 1.0, 0.75),
            Some(0.75)
        );
        assert_eq!(
            zoom_for_navigation("https://a.example/", "ce://settings", 0.75, 1.0),
            Some(1.0)
        );
        assert_eq!(
            zoom_for_navigation("https://a.example/", "https://a.example/", 0.75, 0.5),
            None
        );
        assert_eq!(
            zoom_for_navigation(
                "https://www.aliexpress.us/item/1",
                "https://www.aliexpress.us/_____tmd_____/punish?x5step=1",
                0.75,
                0.75
            ),
            Some(1.0)
        );
        assert_eq!(
            zoom_for_navigation(
                "https://www.aliexpress.us/_____tmd_____/punish?x5step=1",
                "https://www.aliexpress.us/",
                1.0,
                0.75
            ),
            Some(0.75)
        );
        assert_eq!(
            zoom_for_navigation(
                "https://www.aliexpress.us/_____tmd_____/punish?x5step=1",
                "https://www.aliexpress.us/_____tmd_____/punish?x5step=2",
                1.0,
                0.75
            ),
            None
        );
    }

    #[test]
    fn ctrl_shift_click_opens_one_background_tab() {
        assert!(link_click_background(true, true, false));
        assert!(!link_click_background(true, false, false));
        assert!(!link_click_background(false, true, false));
        assert!(!link_click_background(true, true, true));
        let url = "https://example.com/ctrl-shift-background";
        assert!(claim_background_link(4242, url));
        assert!(!claim_background_link(4242, url));
        assert!(background_link_taken(4242, url));
        assert!(!background_link_taken(4242, "https://example.com/other"));
        assert!(!claim_background_link(4242, "not a url"));
    }

    #[test]
    fn debugging_port_is_fixed_and_local() {
        let args = debugging_args(Some(9333));
        assert!(args.ends_with(" --remote-debugging-port=9333"));
        assert!(!args.contains("--remote-debugging-port=0"));
        assert!(!args.contains("remote-allow-origins"));
        assert!(!debugging_args(None).contains("remote-debugging"));
        assert!(!WEBVIEW_BROWSER_ARGS.contains("remote-debugging"));
        assert!(WEBVIEW_BROWSER_ARGS.contains("AcceptCHFrame"));
    }

    #[test]
    fn one_folder_keeps_one_debugging_port() {
        let dir = std::env::temp_dir().join("ce-automator-debugging-port-test");
        let first = browser_args(&dir);
        assert_eq!(browser_args(&dir), first);
        let port = debugging_port(&dir).expect("a free port");
        assert!(port != 0);
        assert!(first.ends_with(&format!(" --remote-debugging-port={port}")));
    }

    #[test]
    fn either_devtools_panel_can_shrink_to_ten_percent_of_the_window() {
        let (min_ratio, max_ratio) = devtools_ratio_bounds(1000.0, 1000.0);
        assert!((min_ratio - 0.1).abs() < 1e-9);
        assert!((max_ratio - 0.9).abs() < 1e-9);
        let (min_ratio, max_ratio) = devtools_ratio_bounds(800.0, 1000.0);
        assert!((min_ratio - 0.125).abs() < 1e-9);
        assert!((max_ratio - 0.875).abs() < 1e-9);
        assert_eq!(clamp_devtools_ratio(0.5, 1000.0, 1000.0), 0.5);
        assert_eq!(
            clamp_devtools_ratio(f64::NAN, 1000.0, 1000.0),
            DEVTOOLS_RATIO
        );
    }

    #[test]
    fn hash_changes_keep_the_same_document() {
        assert!(same_document(
            "https://example.com/a",
            "https://example.com/a#section"
        ));
        assert!(same_document(
            "https://example.com/a#one",
            "https://example.com/a#two"
        ));
        assert!(!same_document(
            "https://example.com/a",
            "https://example.com/b"
        ));
        assert!(!same_document(
            "https://example.com/a",
            "https://other.example/a"
        ));
        assert!(same_document("not a url", "not a url"));
        assert!(!same_document("not a url", "https://example.com"));
    }

    #[test]
    fn remote_pages_keep_their_own_canvas() {
        assert!(remote_scheme("https://mail.google.com/"));
        assert!(remote_scheme("http://example.com"));
        assert!(remote_scheme("file:///C:/page.html"));
        assert!(!remote_scheme("ce://settings"));
        assert!(!remote_scheme("chrome-extension://abc/popup.html"));
    }

    fn tab(id: u32, group: Option<u32>) -> Tab {
        Tab {
            info: TabInfo {
                id,
                url: format!("https://{id}.example"),
                title: String::new(),
                favicon: None,
                pinned: false,
                loading: false,
                can_go_back: false,
                can_go_forward: false,
                zoom: 1.0,
                loaded: false,
                window: WINDOW.into(),
                audible: false,
                muted: false,
                sleeping: false,
                group_id: group,
                refresh_secs: 0,
                watch_changes: false,
                changed: false,
                ephemeral: false,
                errors: 0,
                notified: false,
                unresponsive: false,
                accent: None,
                site: String::new(),
                last_active: 0,
                progress: 0,
                failure: None,
                sleep_saved: 0,
                automated: false,
            },
            pending_url: None,
            webview: None,
            painted: false,
            blank_next: false,
            blank: false,
            title_ready: false,
            history_quiet: false,
            restore_address: None,
            hold_download: false,
            last_shown: Instant::now(),
            applied_bounds: None,
            device_chrome_applied: false,
            last_heard: Instant::now(),
            meeting_live: false,
            hidden: false,
            applied_mute: None,
            last_refresh: Instant::now(),
            content_mark: None,
            accent_locked: false,
            shelf: false,
            preloaded_new_tab: false,
            panels: Vec::new(),
        }
    }

    fn state(tabs: Vec<Tab>, groups: &[u32]) -> TabsState {
        TabsState {
            tabs,
            windows: vec![WindowChrome::new(WINDOW, UI)],
            selected: Vec::new(),
            anchor: None,
            next_id: 100,
            next_window: 1,
            next_popup: 0,
            closed: Vec::new(),
            next_closed: 0,
            groups: groups
                .iter()
                .map(|id| TabGroup {
                    id: *id,
                    name: String::new(),
                    color: "blue".into(),
                    collapsed: false,
                    window: WINDOW.into(),
                    container: String::new(),
                })
                .collect(),
            next_group: 10,
        }
    }

    fn ids(state: &TabsState) -> Vec<u32> {
        state.tabs.iter().map(|tab| tab.info.id).collect()
    }

    #[test]
    fn preloaded_new_tab_is_hidden_and_consumed_once_in_its_window() {
        let mut spare = tab(7, None);
        spare.info.url = paths::NEW_TAB.into();
        spare.shelf = true;
        spare.preloaded_new_tab = true;
        spare.webview = Some("tab-7".into());
        spare.painted = false;
        let mut state = state(vec![spare], &[1]);
        assert!(state.snapshot().tabs.is_empty());
        assert!(state.take_new_tab(WINDOW, None).is_none());
        state.tabs[0].painted = true;
        state.tabs[0].info.loading = false;
        state.groups[0].container = "work".into();
        assert!(state.take_new_tab(WINDOW, Some(1)).is_none());
        assert!(state.take_new_tab("other", None).is_none());
        let page = state.take_new_tab(WINDOW, None).unwrap();
        assert_eq!(page.webview.as_deref(), Some("tab-7"));
        assert!(!page.shelf && !page.preloaded_new_tab);
        assert!(state.take_new_tab(WINDOW, None).is_none());
    }

    #[test]
    fn bookmarks_urls_and_a_shelved_tab_stay_out_of_the_strip() {
        assert!(bookmarks_target("ce://bookmarks").is_some_and(|target| target.folder.is_none()));
        assert_eq!(
            bookmarks_target("ce://bookmarks?folder=bar")
                .and_then(|target| target.folder)
                .as_deref(),
            Some("bar")
        );
        assert!(bookmarks_target("ce://history").is_none());
        assert!(bookmarks_target("https://example.com").is_none());

        let mut shelved = tab(1, None);
        shelved.shelf = true;
        shelved.info.url = "ce://bookmarks".into();
        let visible = tab(2, None);
        let mut state = state(vec![shelved, visible], &[]);
        state.windows[0].bookmarks = Some(1);
        let strip = state.strip_indexes(WINDOW);
        assert_eq!(strip, vec![1]);
        assert_eq!(state.tabs[strip[0]].info.id, 2);
        assert!(state.is_resident_bookmarks(1));
        assert!(!state.is_resident_bookmarks(2));
        let shown: Vec<u32> = state.snapshot().tabs.iter().map(|tab| tab.id).collect();
        assert_eq!(shown, vec![2]);
    }

    fn insert_pinned(state: &mut TabsState, url: &str, local: usize) {
        let mut tab = tab(state.next_id, None);
        state.next_id += 1;
        tab.info.url = url.to_string();
        tab.info.pinned = true;
        let pinned_count = state.pinned_count_of(WINDOW);
        let at = local.min(pinned_count);
        let index = state.global_index_of(WINDOW, at);
        state.tabs.insert(index, tab);
    }

    /// Same steps as `restore_saved_pins`, with new tabs inserted instead of webviews.
    fn replay_pin_restore(state: &mut TabsState, pins: &[&str]) {
        let saved: Vec<String> = pins.iter().map(|pin| (*pin).to_string()).collect();
        let bound = bind_pins(state, WINDOW, &saved);
        let mut next_local = 0usize;
        for (index, pin) in saved.iter().enumerate() {
            match bound.get(index) {
                Some(PinBind::Tab(id)) => {
                    let id = *id;
                    if let Some(local) = pinned_local(state, WINDOW, id) {
                        if local != next_local {
                            state.relocate(id, next_local);
                        }
                        next_local += 1;
                    }
                }
                Some(PinBind::Missing) => {
                    insert_pinned(state, pin, next_local);
                    next_local += 1;
                }
                _ => {}
            }
        }
    }

    fn pinned_url(url: &str, id: u32) -> Tab {
        let mut tab = tab(id, None);
        tab.info.url = url.to_string();
        tab.info.pinned = true;
        tab
    }

    #[test]
    fn closed_saved_pins_reopen_in_settings_order() {
        let mut loose = tab(4, None);
        loose.info.url = "https://loose.example".into();
        let mut state = state(
            vec![
                pinned_url("https://c.example/", 2),
                pinned_url("https://other.example", 3),
                pinned_url("https://a.example", 1),
                loose,
            ],
            &[],
        );
        replay_pin_restore(
            &mut state,
            &[
                "https://a.example",
                "https://b.example",
                "https://c.example",
            ],
        );
        let urls: Vec<String> = state.tabs.iter().map(|tab| tab.info.url.clone()).collect();
        assert_eq!(
            urls,
            vec![
                "https://a.example",
                "https://b.example",
                "https://c.example/",
                "https://other.example",
                "https://loose.example",
            ]
        );
        assert!(state.tabs[..4].iter().all(|tab| tab.info.pinned));
        assert!(!state.tabs[4].info.pinned);
    }

    #[test]
    fn an_open_saved_pin_is_not_opened_again() {
        let mut open = tab(1, None);
        open.info.url = "https://a.example".into();
        let mut elsewhere = tab(2, None);
        elsewhere.info.url = "https://b.example".into();
        elsewhere.info.pinned = true;
        let mut state = state(vec![open, elsewhere], &[]);
        replay_pin_restore(&mut state, &["https://a.example/", "https://b.example"]);
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(ids(&state), vec![2, 1]);
        assert!(state.tabs[0].info.pinned);
        assert!(!state.tabs[1].info.pinned);
        assert_eq!(state.tabs[1].info.url, "https://a.example");
    }

    #[test]
    fn restored_pins_load_in_strip_order_and_skip_failures() {
        let mut loaded = pinned_url("https://a.example", 1);
        loaded.webview = Some("tab-1".into());
        let mut loose = tab(4, None);
        loose.info.url = "https://loose.example".into();
        let state = state(
            vec![
                loaded,
                pinned_url("https://b.example", 2),
                pinned_url("https://c.example", 3),
                loose,
            ],
            &[],
        );
        assert_eq!(state.unloaded_pin(&[]), Some(2));
        assert_eq!(state.unloaded_pin(&[2]), Some(3));
        assert_eq!(state.unloaded_pin(&[2, 3]), None);
        assert!(!state.page_loading());
    }

    #[test]
    fn an_open_pin_that_navigated_is_not_opened_again() {
        let mut state = state(
            vec![
                pinned_url("https://www.a.example/inbox", 1),
                pinned_url("https://b.example/mail/u/0", 2),
            ],
            &[],
        );
        replay_pin_restore(
            &mut state,
            &[
                "https://a.example",
                "https://a.example/",
                "https://b.example/mail",
            ],
        );
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs[0].info.url, "https://www.a.example/inbox");
        assert_eq!(state.tabs[1].info.url, "https://b.example/mail/u/0");
    }

    #[test]
    fn a_group_keeps_its_tabs_together() {
        let mut state = state(
            vec![
                tab(1, Some(7)),
                tab(2, None),
                tab(3, Some(7)),
            ],
            &[7],
        );
        state.normalize_groups();
        assert_eq!(ids(&state), vec![1, 3, 2]);
    }

    #[test]
    fn empty_groups_and_unknown_ids_are_dropped() {
        let mut state = state(vec![tab(1, Some(9))], &[7]);
        state.normalize_groups();
        assert!(state.tabs[0].info.group_id.is_none());
        assert!(state.groups.is_empty());
    }

    #[test]
    fn a_device_preview_stays_on_the_tab_that_opened_it() {
        let mut chrome = WindowChrome::new("main", "ui");
        chrome.active = Some(1);
        chrome.devtools.tabs.insert(1);
        chrome.devtools.ready = true;
        chrome.devtools.tab = Some(1);
        chrome.viewports.insert(1, TabViewport::sized((390, 844)));
        assert_eq!(
            shown_viewport(&chrome).map(|viewport| viewport.size),
            Some((390, 844))
        );

        chrome.active = Some(2);
        assert!(shown_viewport(&chrome).is_none());
        assert!(published_viewport(&chrome).is_none());

        chrome.devtools.tabs.insert(2);
        chrome.devtools.ready = true;
        chrome.devtools.tab = Some(2);
        assert!(shown_viewport(&chrome).is_none());

        chrome.viewports.insert(2, TabViewport::sized((768, 1024)));
        assert_eq!(
            shown_viewport(&chrome).map(|viewport| viewport.size),
            Some((768, 1024))
        );
        assert_eq!(
            chrome.viewports.get(&1).map(|viewport| viewport.size),
            Some((390, 844))
        );

        chrome.devtools.tabs.remove(&2);
        assert!(shown_viewport(&chrome).is_none());
    }

    #[test]
    fn each_tab_keeps_its_own_side_panels() {
        let mut state = state(
            vec![
                tab(1, None),
                tab(2, None),
            ],
            &[],
        );
        state.tabs[0].panels.push(DockEntry {
            id: SCRIPTING_PANEL_ID.into(),
            title: "Scripting".into(),
            edge: PanelEdge::Right,
            width: 480.0,
            collapsed: false,
            min: 480.0,
            resizable: true,
            pinned: false,
        });
        state.tabs[1].panels.push(DockEntry {
            id: AGENT_PANEL_ID.into(),
            title: "Agent".into(),
            edge: PanelEdge::Right,
            width: 360.0,
            collapsed: true,
            min: 280.0,
            resizable: true,
            pinned: false,
        });
        state.windows[0].active = Some(1);
        let showing = state.snapshot();
        assert_eq!(showing.windows[0].side_panels[0].id, SCRIPTING_PANEL_ID);
        assert!(showing.windows[0].scripting_panel);
        assert!(!showing.windows[0].agent_panel);

        state.windows[0].active = Some(2);
        let showing = state.snapshot();
        assert_eq!(showing.windows[0].side_panels[0].id, AGENT_PANEL_ID);
        assert!(showing.windows[0].agent_panel);
        assert!(showing.windows[0].side_panels[0].collapsed);
        assert!(!showing.windows[0].scripting_panel);
        assert_eq!(state.tabs[0].panels[0].id, SCRIPTING_PANEL_ID);
    }

    #[test]
    fn a_pinned_panel_opens_on_every_tab_in_its_window() {
        let mut state = state(
            vec![
                tab(1, None),
                tab(2, None),
                tab(3, None),
            ],
            &[],
        );
        let console = CONSOLE_PANEL_ID.to_string();
        state.tabs[0].panels.push(DockEntry {
            id: console.clone(),
            title: "Console".into(),
            edge: PanelEdge::Left,
            width: 420.0,
            collapsed: false,
            min: 240.0,
            resizable: true,
            pinned: false,
        });
        state.windows[0].active = Some(1);

        assert!(state.set_pinned(WINDOW, &console, true));
        for tab in &state.tabs {
            assert_eq!(tab.panels.len(), 1);
            assert!(tab.panels[0].pinned);
            assert_eq!(tab.panels[0].edge, PanelEdge::Left);
        }
        assert_eq!(state.pinned_panels(WINDOW)[0].id, console);

        state.tabs[0].panels[0].width = 500.0;
        state.spread_pinned(WINDOW);
        assert_eq!(state.tabs[2].panels[0].width, 500.0);

        assert!(state.set_pinned(WINDOW, &console, false));
        assert_eq!(state.tabs[0].panels.len(), 1);
        assert!(!state.tabs[0].panels[0].pinned);
        assert!(state.tabs[1].panels.is_empty());
        assert!(state.tabs[2].panels.is_empty());
        assert!(state.pinned_panels(WINDOW).is_empty());
    }

    #[test]
    fn an_older_session_panel_is_not_pinned() {
        let record: DockRecord = serde_json::from_str(
            r#"{"id":"ext:bw","title":"Console","edge":"right","width":380,"collapsed":false}"#,
        )
        .unwrap();
        assert!(!record.pinned);
    }

    #[test]
    fn a_phone_screen_uses_the_iphone_corner() {
        assert_eq!(display_corner_radius("ios", 393, 852), 55.0);
        assert_eq!(display_corner_radius("android", 412, 923), 55.0);
        assert_eq!(display_corner_radius("ios", 932, 430), 55.0);
        assert_eq!(display_corner_radius("ios", 744, 1133), 18.0);
        assert_eq!(display_corner_radius("desktop", 1440, 900), 0.0);
    }

    #[test]
    fn a_device_frame_stays_inside_the_page() {
        let (x, y, width, height) = fit_device(1000, 700, 1280, 800);
        assert!(x + width <= 1000);
        assert!(y + height <= 700);
        assert_eq!(width, 1000);
        assert_eq!(height, 700);
        let (x, y, width, height) = fit_device(2000, 1400, 390, 844);
        assert_eq!((width, height), (390, 844));
        assert_eq!(x, (2000 - 390) / 2);
        assert_eq!(y, (1400 - 844) / 2);
    }

    #[test]
    fn a_sized_page_keeps_a_gutter_for_resize_handles() {
        let (x, y, width, height) =
            viewport_frame(Some((390, 844)), 800, 1000, 1.0, VIEWPORT_BAR).unwrap();
        assert_eq!((width, height), (390, 844));
        assert!(x >= 12);
        assert!(y >= 36 + 12);
        assert!(x + width as i32 <= 800 - 12);
        assert!(y + height as i32 <= 1000 - 12);

        let (x, y, width, height) =
            viewport_frame(Some((1180, 1400)), 800, 900, 1.0, VIEWPORT_BAR).unwrap();
        assert_eq!(
            (x, y, width, height),
            (12, 36 + 12, 800 - 24, 900 - 36 - 24)
        );
    }

    fn installed_phone(portrait: bool) -> ChromeSpec {
        ChromeSpec {
            cutout: true,
            home: true,
            installed: true,
            keyboard: false,
            portrait,
            style: "island".to_string(),
            platform: "ios".to_string(),
            browser: crate::webview2::PageBrowser {
                user_agent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1".to_string(),
                navigator_platform: "iPhone".to_string(),
                max_touch_points: 5,
                mobile: true,
                client_platform: "iOS".to_string(),
                client_platform_version: "18.5".to_string(),
                model: "iPhone".to_string(),
            },
            top: if portrait { 59 } else { 0 },
            right: if portrait { 0 } else { 59 },
            bottom: if portrait { 34 } else { 21 },
            left: if portrait { 0 } else { 59 },
        }
    }

    #[test]
    fn an_installed_phone_draws_a_status_bar_over_the_page() {
        let html = chrome_markup(&installed_phone(true));
        assert!(html.contains("ce-device-time"));
        assert!(html.contains("ce-device-status-shade"));
        assert!(html.contains("backdrop-filter:blur"));
        assert!(html.contains("ce-device-cutout"));
        assert!(html.contains("ce-device-home"));
        assert!(html.contains("9:41"));
        let script = device_chrome_script(&installed_phone(true));
        assert!(script.contains("display-mode"));
        assert!(script.contains("ceInstalledMedia"));
        assert!(script.contains("ceTouch"));
        assert!(script.contains("iPhone"));
        assert!(script.contains("ce-ios-keyboard"));
        assert!(script.contains(", true, true, false, "));
    }

    #[test]
    fn a_browser_page_keeps_the_notch_without_a_status_bar() {
        let html = chrome_markup(&ChromeSpec {
            cutout: true,
            home: true,
            installed: false,
            keyboard: false,
            portrait: true,
            style: "notch".to_string(),
            platform: "ios".to_string(),
            browser: crate::webview2::PageBrowser::none(),
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
        });
        assert!(html.contains("border-radius:0 0 18px 18px"));
        assert!(!html.contains("ce-device-time"));
    }

    #[test]
    fn landscape_puts_the_island_on_the_side() {
        let html = chrome_markup(&installed_phone(false));
        assert!(html.contains("left:11px"));
        assert!(html.contains("padding:0 59px 0 59px"));
    }

    #[test]
    fn a_plain_window_has_no_device_chrome() {
        assert!(chrome_markup(&ChromeSpec::plain()).is_empty());
    }

    #[test]
    fn strip_excludes_other_windows() {
        let mut state = state(
            vec![
                tab(1, None),
                tab(2, None),
                tab(3, None),
            ],
            &[],
        );
        state.tabs[1].info.window = "other".into();
        let strip: Vec<u32> = state
            .strip_indexes(WINDOW)
            .into_iter()
            .map(|index| state.tabs[index].info.id)
            .collect();
        assert_eq!(strip, vec![1, 3]);
        assert_eq!(state.strip_indexes("other"), vec![1]);
    }


    #[test]
    fn the_closed_list_keeps_the_newest_entries() {
        let mut state = state(Vec::new(), &[]);
        for number in 0..(MAX_CLOSED + 5) {
            state.push_closed(
                "tab",
                None,
                vec![ClosedTab {
                    url: format!("https://{number}.example"),
                    ..ClosedTab::default()
                }],
            );
        }
        assert_eq!(state.closed.len(), MAX_CLOSED);
        assert_eq!(state.closed[0].tabs[0].url, "https://5.example");
        let newest = state.take_closed(None).expect("an entry");
        assert_eq!(
            newest.tabs[0].url,
            format!("https://{}.example", MAX_CLOSED + 4)
        );
        assert!(state.push_closed("tab", None, Vec::new()).is_none());
    }

    #[test]
    fn an_older_closed_entry_without_new_keys_still_loads() {
        let entry: ClosedEntry =
            serde_json::from_str(r#"{"kind":"tab","tabs":[{"url":"https://a.example"}]}"#)
                .expect("closed entry");
        assert_eq!(entry.tabs[0].url, "https://a.example");
        assert!(entry.group.is_none());
    }

    #[test]
    fn a_point_on_a_strip_picks_the_tab_gap_under_it() {
        let layout = TabStripLayout {
            axis: "x".to_string(),
            x: 10.0,
            y: 0.0,
            width: 300.0,
            height: 40.0,
            slots: vec![
                TabStripSlot {
                    index: 0,
                    start: 20.0,
                    end: 100.0,
                },
                TabStripSlot {
                    index: 1,
                    start: 100.0,
                    end: 180.0,
                },
                TabStripSlot {
                    index: 2,
                    start: 180.0,
                    end: 260.0,
                },
            ],
        };
        assert_eq!(strip_index(&layout, 5.0, 10.0), None);
        assert_eq!(strip_index(&layout, 30.0, 50.0), None);
        assert_eq!(strip_index(&layout, 40.0, 10.0), Some(0));
        assert_eq!(strip_index(&layout, 70.0, 10.0), Some(1));
        assert_eq!(strip_index(&layout, 150.0, 10.0), Some(2));
        assert_eq!(strip_index(&layout, 250.0, 10.0), Some(3));
        let sidebar = TabStripLayout {
            axis: "y".to_string(),
            x: 0.0,
            y: 40.0,
            width: 48.0,
            height: 200.0,
            slots: vec![TabStripSlot {
                index: 0,
                start: 50.0,
                end: 90.0,
            }],
        };
        assert_eq!(strip_index(&sidebar, 10.0, 60.0), Some(0));
        assert_eq!(strip_index(&sidebar, 10.0, 120.0), Some(1));
        assert_eq!(strip_index(&sidebar, 80.0, 60.0), None);
    }
}
