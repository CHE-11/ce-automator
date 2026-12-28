use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use tauri::webview::Color;
use tauri::{AppHandle, Emitter, Manager};

use crate::paths;

const FILE: &str = "settings.json";

pub const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("google", "https://www.google.com/search?q=%s"),
    ("bing", "https://www.bing.com/search?q=%s"),
    ("duckduckgo", "https://duckduckgo.com/?q=%s"),
    ("brave", "https://search.brave.com/search?q=%s"),
    ("startpage", "https://www.startpage.com/do/search?q=%s"),
    ("kagi", "https://kagi.com/search?q=%s"),
    ("mojeek", "https://www.mojeek.com/search?q=%s"),
];
const STARTUP_MODES: &[&str] = &["restore", "home"];
const COLOR_MODES: &[&str] = &["dark", "light", "system"];
const UI_FONTS: &[&str] = &[
    "system",
    "inter",
    "source-sans",
    "roboto",
    "nunito",
    "atkinson",
    "plex",
    "source-serif",
    "space-grotesk",
    "bricolage",
    "fraunces",
    "literata",
    "newsreader",
    "jetbrains-mono",
    "space-mono",
    "martian-mono",
    "fira-code",
    "source-code",
    "share-tech-mono",
    "oxanium",
    "exo-2",
    "jura",
    "shantell",
    "comic-neue",
];
const BOOKMARK_TEXT_REM: (f32, f32) = (0.5, 1.5);
const BOOKMARK_PADDING_REM: (f32, f32) = (0.0, 1.5);
const TAB_WIDTH_PX: (u32, u32) = (88, 480);
/// Icons on tabs, menus, and the toolbar, in rem.
const ICON_REM: (f32, f32) = (0.5, 3.0);
/// Row and bar heights that always take space, in rem.
const HEIGHT_REM: (f32, f32) = (1.0, 4.0);
/// A menu row height that may be 0, meaning the text and padding decide.
const OPTIONAL_HEIGHT_REM: (f32, f32) = (0.0, 4.0);
const MENU_WIDTH_PX: (u32, u32) = (160, 480);
const PANEL_WIDTH_PX: (u32, u32) = (240, 720);
/// Docked side column, in CSS pixels. The agent panel stays at most 720 wide when it is open.
/// The automations panel may use a larger saved width; the window still caps it at half the page.
pub const AGENT_PANEL_WIDTH_PX: (u32, u32) = (280, 8192);
pub const AGENT_PANEL_DEFAULT_WIDTH: u32 = 380;
/// Height of the bookmark editor's place list, in rem.
const LIST_HEIGHT_REM: (f32, f32) = (8.0, 64.0);
/// Stroke of a bookmark divider, in CSS pixels.
const DIVIDER_THICKNESS_PX: (f32, f32) = (1.0, 12.0);
/// How much of the cross axis a bookmark divider fills, as a percent.
const DIVIDER_LENGTH_PERCENT: (f32, f32) = (10.0, 100.0);
/// Space at each end of a horizontal bookmark divider, in rem.
const DIVIDER_INSET_REM: (f32, f32) = (0.0, 2.0);
/// The bookmark the editor last placed, or the folder created after it. The next new bookmark
/// goes beside that bookmark, or at the end of that folder.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BookmarkEditorLastPlace {
    pub parent_id: String,
    /// Bookmark the new one sits beside. Empty when a folder was just created.
    pub bookmark_id: String,
    /// Index of that bookmark in its folder. Used when the bookmark is gone.
    pub index: u32,
}

impl Default for BookmarkEditorLastPlace {
    fn default() -> Self {
        Self {
            parent_id: String::new(),
            bookmark_id: String::new(),
            index: 0,
        }
    }
}

impl BookmarkEditorLastPlace {
    fn normalize(mut self) -> Option<Self> {
        self.parent_id = self.parent_id.trim().to_string();
        self.bookmark_id = self.bookmark_id.trim().to_string();
        if self.parent_id.is_empty() || self.parent_id.len() > 64 || self.bookmark_id.len() > 64 {
            return None;
        }
        Some(self)
    }
}

/// Fine-tune sizes and bookmarks bar alignment the Styles page copies from another profile. Theme, font, and zoom stay out.
pub const STYLE_METRIC_KEYS: &[&str] = &[
    "tabWidth",
    "verticalTabsWidth",
    "tabItemTextSize",
    "tabItemPadding",
    "tabItemHeight",
    "tabIconSize",
    "tabMenuTextSize",
    "tabMenuPadding",
    "tabMenuIconSize",
    "tabMenuHeight",
    "tabMenuWidth",
    "bookmarksBarTextSize",
    "bookmarksBarPadding",
    "bookmarksBarIconSize",
    "bookmarksBarHeight",
    "bookmarksBarAlign",
    "bookmarksBarDividerPadding",
    "bookmarksBarDividerThickness",
    "bookmarksBarDividerLength",
    "bookmarksBarDividerLine",
    "bookmarksBarDividerShape",
    "bookmarkFolderTextSize",
    "bookmarkFolderPadding",
    "bookmarkFolderIconSize",
    "bookmarkDividerPadding",
    "bookmarkDividerPaddingTop",
    "bookmarkDividerPaddingBottom",
    "bookmarkDividerLabelPaddingTop",
    "bookmarkDividerLabelPaddingBottom",
    "bookmarkDividerInset",
    "bookmarkDividerThickness",
    "bookmarkDividerLength",
    "bookmarkDividerLine",
    "bookmarkDividerShape",
    "bookmarksBarMenuTextSize",
    "bookmarksBarMenuPadding",
    "bookmarksBarMenuIconSize",
    "bookmarksBarMenuWidth",
    "bookmarkEditorTextSize",
    "bookmarkEditorPadding",
    "bookmarkEditorRowPadding",
    "bookmarkEditorIconSize",
    "bookmarkEditorListHeight",
    "bookmarkEditorWidth",
    "menuTextSize",
    "menuPadding",
    "menuHeight",
    "menuIconSize",
    "toolbarHeight",
    "toolbarButtonSize",
    "toolbarIconSize",
    "addressHeight",
    "addressTextSize",
    "omniboxRowHeight",
    "omniboxTextSize",
    "omniboxIconSize",
    "omniboxUrlSize",
    "downloadsPanelWidth",
    "downloadsTextSize",
    "downloadsPadding",
    "downloadsRowPadding",
    "downloadsIconSize",
    "historyPanelWidth",
    "historyTextSize",
    "historyMetaSize",
    "historyPadding",
    "historyRowPadding",
    "historyIconSize",
    "commandPaletteWidth",
    "commandPaletteInputHeight",
    "commandPaletteRowHeight",
    "commandPaletteTextSize",
    "commandPaletteHintSize",
];
pub const AI_PROVIDER_IDS: &[&str] = &["vercel", "local"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AiProviderSlot {
    pub endpoint: String,
    pub model: String,
    /// `low`, `medium`, or `high` when the model should think. Empty keeps the provider default.
    #[serde(default)]
    pub thinking: String,
}

impl Default for AiProviderSlot {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            model: String::new(),
            thinking: String::new(),
        }
    }
}

/// One saved endpoint and model per provider. Keys live in DPAPI, not here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AiProviders {
    pub vercel: AiProviderSlot,
    // Retain retired slots for existing profiles. They cannot route requests.
    pub openai: AiProviderSlot,
    pub claude: AiProviderSlot,
    pub custom: AiProviderSlot,
    pub local: AiProviderSlot,
}

impl Default for AiProviders {
    fn default() -> Self {
        Self {
            vercel: AiProviderSlot {
                endpoint: crate::ai::GATEWAY_ENDPOINT.into(),
                model: crate::ai::GATEWAY_MODEL.into(),
                thinking: String::new(),
            },
            openai: AiProviderSlot::default(),
            claude: AiProviderSlot::default(),
            custom: AiProviderSlot::default(),
            local: AiProviderSlot {
                endpoint: crate::ai::LOCAL_ENDPOINT.into(),
                model: "llama3.2".into(),
                thinking: String::new(),
            },
        }
    }
}

/// Retired PDF editor. An older file that still points here, and never set `native`, opens in Edge's PDF viewer.
pub const DEFAULT_PDF_EDITOR: &str = "https://ce-file-tools.vercel.app/pdf/view-and-markup";
pub const DEFAULT_PDF_INPUT: &str = "pdf-dropzone-input";

/// How one file type opens inside the browser.
/// A native PDF loads in Edge's PDF viewer. Every other row opens `url` and places the file on its file input.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileHandler {
    /// Lowercase extension without a dot, such as `pdf`.
    pub extension: String,
    /// `http` or `https` page. The file is placed on that page's file input. Empty when `native` is set.
    pub url: String,
    /// Element id of the file input. Empty uses the first file input on the page.
    pub input_id: String,
    /// Profile that opens this type when another program opens the file. Empty uses an open profile, or the default profile. A file opened from this profile, including its downloads, stays in this window.
    pub profile: String,
    /// Opens the file in Edge's PDF viewer. Only `pdf` keeps this.
    pub native: bool,
}

impl Default for FileHandler {
    fn default() -> Self {
        Self {
            extension: String::new(),
            url: String::new(),
            input_id: String::new(),
            profile: String::new(),
            native: false,
        }
    }
}

impl<'de> Deserialize<'de> for FileHandler {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            #[serde(default)]
            extension: String,
            #[serde(default)]
            url: String,
            #[serde(default)]
            input_id: String,
            #[serde(default)]
            profile: String,
            native: Option<bool>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let native = raw
            .native
            .unwrap_or_else(|| retired_pdf_editor(&raw.extension, &raw.url, &raw.input_id));
        Ok(Self {
            extension: raw.extension,
            url: raw.url,
            input_id: raw.input_id,
            profile: raw.profile,
            native,
        })
    }
}

/// The previous default PDF editor, on a file that has no `native` field.
fn retired_pdf_editor(extension: &str, url: &str, input_id: &str) -> bool {
    clean_extension(extension).as_deref() == Some("pdf")
        && url.trim() == DEFAULT_PDF_EDITOR
        && clean_input_id(input_id) == DEFAULT_PDF_INPUT
}

/// Used when `settings.json` has no `fileHandlers` key. A saved empty list stays empty.
/// PDF is the only default, and it opens in Edge's PDF viewer.
pub fn default_file_handlers() -> Vec<FileHandler> {
    vec![FileHandler {
        extension: "pdf".into(),
        url: String::new(),
        input_id: String::new(),
        profile: String::new(),
        native: true,
    }]
}

fn clean_extension(raw: &str) -> Option<String> {
    let text = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    if (1..=16).contains(&text.len())
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        Some(text)
    } else {
        None
    }
}

fn clean_handler_url(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.chars().any(|character| character.is_whitespace()) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return None;
    }
    let rest = text.split_once("://")?.1;
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }
    Some(text.chars().take(500).collect())
}

fn clean_profile(raw: &str) -> String {
    let text = raw.trim();
    if text.is_empty()
        || text.len() > 64
        || !text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return String::new();
    }
    text.to_string()
}

fn clean_input_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || *character == '-' || *character == '_'
        })
        .take(80)
        .collect()
}

/// Default pin for one built-in tool. The profile records it when that tool has no choice yet.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinToolbarSeed {
    pub id: String,
    /// Shown next to the address bar when this profile has not saved a pin. Otherwise the tools toolbar.
    #[serde(default)]
    pub address: bool,
}

/// Where one tool or extension is shown. Any combination can be set. All clear means unpinned.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolbarPlacement {
    pub primary: bool,
    pub secondary: bool,
    /// Shown inside the address field, to the left of the bookmark star.
    pub ab: bool,
}

impl Default for ToolbarPlacement {
    fn default() -> Self {
        Self {
            primary: false,
            secondary: false,
            ab: false,
        }
    }
}

fn normalize_file_handlers(handlers: Vec<FileHandler>) -> Vec<FileHandler> {
    let mut kept = Vec::new();
    for handler in handlers {
        let Some(extension) = clean_extension(&handler.extension) else {
            continue;
        };
        if kept
            .iter()
            .any(|item: &FileHandler| item.extension == extension)
        {
            continue;
        }
        if handler.native {
            if extension != "pdf" {
                continue;
            }
            kept.push(FileHandler {
                extension,
                url: String::new(),
                input_id: String::new(),
                profile: clean_profile(&handler.profile),
                native: true,
            });
        } else {
            let Some(url) = clean_handler_url(&handler.url) else {
                continue;
            };
            kept.push(FileHandler {
                extension,
                url,
                input_id: clean_input_id(&handler.input_id),
                profile: clean_profile(&handler.profile),
                native: false,
            });
        }
        if kept.len() >= 40 {
            break;
        }
    }
    kept
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BrowserSettings {
    #[serde(default, alias = "deskDive", deserialize_with = "crate::desk_drive::read_config")]
    pub desk_drive: crate::desk_drive::Config,
    #[serde(alias = "searchProvider")]
    pub search_engine: String,
    /// Used when `search_engine` is `custom`. `%s` is replaced with the query.
    pub custom_search_url: String,
    pub home_page: String,
    pub startup: String,
    /// URLs pinned every time this profile starts.
    #[serde(default)]
    pub pinned_tabs: Vec<String>,
    /// Empty means the system Downloads folder.
    pub download_dir: String,
    pub ask_where_to_save: bool,
    /// Large files use four connections when the server accepts ranges.
    #[serde(default = "default_true")]
    pub accelerate_downloads: bool,
    /// Empty keeps the name the site suggested. Tokens: `{site}`, `{date}`, `{name}`, `{ext}`.
    #[serde(default)]
    pub download_name_template: String,
    pub show_bookmarks_bar: bool,
    /// Folder icons on the bookmarks bar. Off leaves folder titles only. Site favicons always show.
    #[serde(default = "default_true")]
    pub bookmarks_bar_folder_icons: bool,
    /// Where folders and bookmarks sit on the bar: `left`, `center`, or `right`.
    #[serde(default = "default_bookmarks_bar_align")]
    pub bookmarks_bar_align: String,
    /// Text size of bookmarks on the bar, in rem.
    #[serde(default = "default_bar_text_size")]
    pub bookmarks_bar_text_size: f32,
    /// Side padding of bookmarks on the bar, in rem. Top and bottom get half.
    #[serde(default = "default_bar_padding")]
    pub bookmarks_bar_padding: f32,
    /// Text size of rows in a bookmark folder menu, in rem.
    #[serde(default = "default_folder_text_size")]
    pub bookmark_folder_text_size: f32,
    /// Side padding of rows in a bookmark folder menu, in rem. Top and bottom get half.
    #[serde(default = "default_folder_padding")]
    pub bookmark_folder_padding: f32,
    /// Text size of the bookmarks bar context menu, in rem.
    #[serde(default = "default_menu_text_size")]
    pub bookmarks_bar_menu_text_size: f32,
    /// Side padding of rows in the bookmarks bar context menu, in rem. Top and bottom get half.
    #[serde(default = "default_menu_padding")]
    pub bookmarks_bar_menu_padding: f32,
    /// Favicon and folder icon on the bookmarks bar, in rem.
    #[serde(default = "default_bookmarks_bar_icon_size")]
    pub bookmarks_bar_icon_size: f32,
    /// Minimum height of a bookmarks bar item, in rem.
    #[serde(default = "default_bookmarks_bar_height")]
    pub bookmarks_bar_height: f32,
    /// Space on each side of a vertical divider on the bookmarks bar, in rem.
    #[serde(default = "default_bar_divider_padding")]
    pub bookmarks_bar_divider_padding: f32,
    /// Width of a vertical divider on the bookmarks bar, in CSS pixels.
    #[serde(default = "default_bar_divider_thickness")]
    pub bookmarks_bar_divider_thickness: f32,
    /// How much of the bar height a vertical divider fills, as a percent.
    #[serde(default = "default_bar_divider_length")]
    pub bookmarks_bar_divider_length: f32,
    /// `solid`, `dashed`, `dotted`, or `double`.
    #[serde(default = "default_divider_line")]
    pub bookmarks_bar_divider_line: String,
    /// `square`, `round`, or `pill`.
    #[serde(default = "default_divider_shape")]
    pub bookmarks_bar_divider_shape: String,
    /// Icon in a bookmark folder menu, in rem.
    #[serde(default = "default_bookmark_folder_icon_size")]
    pub bookmark_folder_icon_size: f32,
    /// Retired single padding above and below a plain horizontal divider.
    /// Copied onto the top and bottom when those are missing.
    #[serde(default = "default_folder_divider_padding")]
    pub bookmark_divider_padding: f32,
    /// Space above a plain horizontal divider, in rem. An older file uses `bookmarkDividerPadding`.
    #[serde(default)]
    pub bookmark_divider_padding_top: Option<f32>,
    /// Space below a plain horizontal divider, in rem. An older file uses `bookmarkDividerPadding`.
    #[serde(default)]
    pub bookmark_divider_padding_bottom: Option<f32>,
    /// Space above a horizontal divider that has a label, in rem.
    #[serde(default)]
    pub bookmark_divider_label_padding_top: Option<f32>,
    /// Space below a horizontal divider that has a label, in rem.
    #[serde(default)]
    pub bookmark_divider_label_padding_bottom: Option<f32>,
    /// Space at each end of a horizontal bookmark divider, in rem.
    #[serde(default = "default_folder_divider_inset")]
    pub bookmark_divider_inset: f32,
    /// Width of a horizontal bookmark divider, in CSS pixels.
    #[serde(default = "default_folder_divider_thickness")]
    pub bookmark_divider_thickness: f32,
    /// How much of the row a horizontal bookmark divider fills, as a percent.
    #[serde(default = "default_folder_divider_length")]
    pub bookmark_divider_length: f32,
    /// `solid`, `dashed`, `dotted`, or `double`.
    #[serde(default = "default_divider_line")]
    pub bookmark_divider_line: String,
    /// `square`, `round`, or `pill`.
    #[serde(default = "default_divider_shape")]
    pub bookmark_divider_shape: String,
    /// Icon in the bookmarks bar context menu, in rem.
    #[serde(default = "default_bookmarks_bar_menu_icon_size")]
    pub bookmarks_bar_menu_icon_size: f32,
    /// Width of the bookmarks bar context menu, in CSS pixels at 100% UI size.
    #[serde(default = "default_bookmarks_bar_menu_width")]
    pub bookmarks_bar_menu_width: u32,
    /// Text size of the bookmark editor, in rem.
    #[serde(default = "default_bookmark_editor_text_size")]
    pub bookmark_editor_text_size: f32,
    /// Padding around the bookmark editor, in rem.
    #[serde(default = "default_bookmark_editor_padding")]
    pub bookmark_editor_padding: f32,
    /// Side padding of a row in the bookmark editor, in rem. Top and bottom get half.
    #[serde(default = "default_bookmark_editor_row_padding")]
    pub bookmark_editor_row_padding: f32,
    /// Favicon in the bookmark editor's place list, in rem.
    #[serde(default = "default_bookmark_editor_icon_size")]
    pub bookmark_editor_icon_size: f32,
    /// Height of the place list in the bookmark editor, in rem.
    #[serde(default = "default_bookmark_editor_list_height")]
    pub bookmark_editor_list_height: f32,
    /// Width of the bookmark editor, in CSS pixels at 100% UI size.
    #[serde(default = "default_bookmark_editor_width")]
    pub bookmark_editor_width: u32,
    /// Where the editor last saved a bookmark. The next new bookmark goes beside it.
    /// An older file omits this, so the first bookmark still lands at the end of the bar.
    #[serde(default)]
    pub bookmark_editor_last_place: Option<BookmarkEditorLastPlace>,
    /// Retired preset (`small`, `default`, `large`, `xlarge`). Read once and mapped onto the
    /// four values above.
    #[serde(rename = "bookmarkSize", skip_serializing)]
    pub legacy_bookmark_size: Option<String>,
    /// The status bar under every page. An older file omits this, so the bar stays on.
    #[serde(default = "default_true")]
    pub show_status_bar: bool,
    /// Memory, time and the other status readings. Off leaves the version and zoom.
    #[serde(default = "default_true")]
    pub status_stats: bool,
    pub theme: String,
    pub color_mode: String,
    /// Browser UI font. An older file omits this and keeps Segoe UI.
    #[serde(default = "default_ui_font")]
    pub ui_font: String,
    /// Font for the agent panel and ce://agent. An older file omits this and uses Atkinson Hyperlegible.
    #[serde(default = "default_agent_font")]
    pub agent_font: String,
    pub ui_zoom: u32,
    /// Default zoom for websites, as a percent. `ce://` pages stay on the UI size.
    #[serde(default = "default_page_zoom")]
    pub page_zoom: u32,
    /// Shared sync folder. Empty when sync is off. Kept on this computer, not copied into the folder.
    /// Older settings stored this as `syncFile`, a path to one combined file.
    #[serde(default, alias = "syncFile")]
    pub sync_folder: String,
    /// Highest revision applied from the sync folder. Older files stored only this.
    #[serde(default)]
    pub sync_revision: u64,
    #[serde(default)]
    pub sync_bookmarks_revision: u64,
    #[serde(default)]
    pub sync_settings_revision: u64,
    #[serde(default)]
    pub sync_history_revision: u64,
    /// Last choices in the Page to PNG popover.
    #[serde(default)]
    pub page_capture: PageCaptureSettings,
    /// Last choices in the Webpage to Markdown popover.
    #[serde(default)]
    pub page_markdown: PageMarkdownSettings,
    /// Extension ids left off the toolbars. An older file omits this, so every extension stays pinned.
    #[serde(default)]
    pub hidden_toolbar_extensions: Vec<String>,
    /// Explicit address-bar and tools-toolbar pins. A missing id keeps the old default.
    #[serde(default)]
    pub toolbar_placements: BTreeMap<String, ToolbarPlacement>,
    /// Order of pinned toolbar icons. Empty keeps the built-in order, then extensions.
    #[serde(default)]
    pub toolbar_order: Vec<String>,
    /// Built-in tool ids the user turned off. An older file omits this, so every built-in tool stays on.
    #[serde(default)]
    pub disabled_builtin_tools: Vec<String>,
    /// True after dev-tool defaults have been applied. An older file omits this.
    /// A dev build leaves Debug HUD on. A release build turns it off until the user enables it.
    #[serde(default)]
    pub dev_tools_settled: bool,
    /// Built-in tools sit on the right. Off lays that toolbar out above the bookmarks bar.
    /// An older file uses this until `toolbar_side` is set.
    #[serde(default = "default_true")]
    pub vertical_toolbar: bool,
    /// `top` or `right`. Empty on an older file, which still uses `vertical_toolbar`.
    #[serde(default)]
    pub toolbar_side: String,
    /// Short names under icons on the tools toolbar.
    #[serde(default)]
    pub vertical_toolbar_labels: bool,
    /// The tools toolbar is visible. Ctrl+Shift+T toggles it.
    #[serde(default = "default_true")]
    pub show_tools_toolbar: bool,
    /// Tint the active tab and address bar from the site's theme color or favicon.
    #[serde(default = "default_true")]
    pub site_accent: bool,
    /// Site theme color or favicon along the top of pinned tabs. An older file omits this and gets the border.
    #[serde(default = "default_true")]
    pub pin_tab_border: bool,
    /// Active AI provider: `vercel` or `local`.
    /// Empty means an older file has not been migrated yet.
    #[serde(default)]
    pub ai_provider: String,
    #[serde(default)]
    pub ai_providers: AiProviders,
    pub disabled_gateway_models: Vec<String>,
    /// Older installs stored the endpoint here. Read once, then dropped.
    #[serde(default, alias = "assistantEndpoint", skip_serializing)]
    pub legacy_assistant_endpoint: Option<String>,
    #[serde(default, alias = "assistantModel", skip_serializing)]
    pub legacy_assistant_model: Option<String>,
    /// Older installs stored a plaintext key here. Moved to DPAPI, then dropped.
    #[serde(default, alias = "assistantKey", skip_serializing)]
    pub legacy_assistant_key: Option<String>,
    /// Restores the window and focuses the address bar. Default is Ctrl+Alt+Space.
    #[serde(default = "default_hotkey")]
    pub summon_hotkey: String,
    /// On battery, background tabs sleep sooner and the visible page stays near 30 frames a second.
    #[serde(default = "default_true")]
    pub battery_saver: bool,
    /// Built-in ad blocker. An older file omits this, so blocking starts on with no paused sites.
    #[serde(default)]
    pub adblock: AdblockSettings,
    /// `horizontal` puts tabs above the address bar, `vertical` in a sidebar on the left.
    #[serde(default)]
    pub tab_layout: String,
    /// The vertical sidebar shows icons only.
    #[serde(default)]
    pub vertical_tabs_collapsed: bool,
    /// Width of the expanded vertical sidebar in CSS pixels.
    #[serde(default = "default_vertical_tabs_width")]
    pub vertical_tabs_width: u32,
    /// Tabs that are not on screen are muted.
    #[serde(default)]
    pub mute_background_tabs: bool,
    /// Shift+click on a link opens it in a peek instead of a new tab.
    #[serde(default = "default_true")]
    pub peek_on_shift_click: bool,
    /// Background tabs are suspended after a while.
    #[serde(default)]
    pub tab_sleep: TabSleepSettings,
    /// Closing the last tab in a window closes that window. The last window quits.
    /// An older file omits this and gets the same behavior.
    #[serde(default = "default_true")]
    pub close_window_with_last_tab: bool,
    /// Drop `utm_*` and other click identifiers from URLs.
    #[serde(default = "default_true")]
    pub strip_tracking: bool,
    /// Add stable noise to canvas, WebGL and audio reads.
    #[serde(default)]
    pub fingerprint_shield: bool,
    /// Load `http` pages over `https` unless the site is excepted.
    #[serde(default)]
    pub https_only: bool,
    /// Hosts that may stay on `http`, lowercase and without a leading `www.`.
    #[serde(default)]
    pub https_exceptions: Vec<String>,
    /// Save page text on this computer so history search can match words from the page.
    #[serde(default = "default_true")]
    pub index_page_text: bool,
    /// Ctrl+Tab order: `strip` follows the tab strip, `recent` goes to the last used tab first.
    #[serde(default = "default_tab_cycle_order")]
    pub tab_cycle_order: String,
    /// In recent order, Ctrl+Tab shows a switcher with thumbnails until Ctrl is released.
    #[serde(default = "default_true")]
    pub tab_switcher: bool,
    /// Resting on a tab shows a small preview of its page.
    #[serde(default = "default_true")]
    pub tab_hover_preview: bool,
    /// Console errors on a page draw the red line along the bottom of its tab. An older file omits this and gets the line.
    #[serde(default = "default_true")]
    pub tab_console_errors: bool,
    /// Preferred width of a horizontal tab, in CSS pixels. Tabs shrink when the strip is full.
    #[serde(default = "default_tab_width")]
    pub tab_width: u32,
    /// Text size of a tab title, in rem.
    #[serde(default = "default_tab_item_text_size")]
    pub tab_item_text_size: f32,
    /// Side padding of a tab, in rem. Top and bottom get half.
    #[serde(default = "default_tab_item_padding")]
    pub tab_item_padding: f32,
    /// Text size of the tab context menu, in rem.
    #[serde(default = "default_tab_menu_text_size")]
    pub tab_menu_text_size: f32,
    /// Side padding of rows in the tab context menu, in rem. Top and bottom get half.
    #[serde(default = "default_tab_menu_padding")]
    pub tab_menu_padding: f32,
    /// Minimum height of a horizontal tab, in rem.
    #[serde(default = "default_tab_item_height")]
    pub tab_item_height: f32,
    /// Favicon on a tab, in rem. The close icon is 0.875 times this.
    #[serde(default = "default_tab_icon_size")]
    pub tab_icon_size: f32,
    /// Icon in the tab context menu, in rem.
    #[serde(default = "default_tab_menu_icon_size")]
    pub tab_menu_icon_size: f32,
    /// Minimum height of a tab context menu row, in rem. Zero keeps the height of the text and padding.
    #[serde(default)]
    pub tab_menu_height: f32,
    /// Width of the tab context menu, in CSS pixels at 100% UI size.
    #[serde(default = "default_tab_menu_width")]
    pub tab_menu_width: u32,
    /// Text size of shared menu rows, in rem. Tab and bookmark menus keep their own sizes.
    #[serde(default = "default_menu_text_size")]
    pub menu_text_size: f32,
    /// Side padding of shared menu rows, in rem.
    #[serde(default = "default_menu_padding")]
    pub menu_padding: f32,
    /// Height of a shared menu row, in rem.
    #[serde(default = "default_menu_height")]
    pub menu_height: f32,
    /// Icon in a shared menu row, in rem.
    #[serde(default = "default_menu_icon_size")]
    pub menu_icon_size: f32,
    /// Height of the address bar, in rem.
    #[serde(default = "default_toolbar_height")]
    pub toolbar_height: f32,
    /// Address-bar and side-strip buttons, in rem.
    #[serde(default = "default_toolbar_button_size")]
    pub toolbar_button_size: f32,
    /// Icons in those buttons, in rem.
    #[serde(default = "default_toolbar_icon_size")]
    pub toolbar_icon_size: f32,
    /// Height of the address field, in rem.
    #[serde(default = "default_address_height")]
    pub address_height: f32,
    /// Text in the address field, in rem.
    #[serde(default = "default_address_text_size")]
    pub address_text_size: f32,
    /// Height of an omnibox suggestion, in rem.
    #[serde(default = "default_omnibox_row_height")]
    pub omnibox_row_height: f32,
    /// Title in an omnibox suggestion, in rem.
    #[serde(default = "default_menu_text_size")]
    pub omnibox_text_size: f32,
    /// Icon in an omnibox suggestion, in rem.
    #[serde(default = "default_menu_icon_size")]
    pub omnibox_icon_size: f32,
    /// Address beside an omnibox title, in rem.
    #[serde(default = "default_omnibox_url_size")]
    pub omnibox_url_size: f32,
    /// Width of the downloads panel, in CSS pixels at 100% UI size.
    #[serde(default = "default_downloads_panel_width")]
    pub downloads_panel_width: u32,
    /// File name in the downloads panel, in rem.
    #[serde(default = "default_menu_text_size")]
    pub downloads_text_size: f32,
    /// Side padding of a downloads panel row, in rem.
    #[serde(default = "default_panel_padding")]
    pub downloads_padding: f32,
    /// Top and bottom padding of a downloads panel row, in rem.
    #[serde(default = "default_panel_row_padding")]
    pub downloads_row_padding: f32,
    /// File icon in the downloads panel, in rem.
    #[serde(default = "default_downloads_icon_size")]
    pub downloads_icon_size: f32,
    /// Width of the history popover, in CSS pixels at 100% UI size.
    #[serde(default = "default_history_panel_width")]
    pub history_panel_width: u32,
    /// Title in the history popover, in rem.
    #[serde(default = "default_menu_text_size")]
    pub history_text_size: f32,
    /// Host and time in the history popover, in rem.
    #[serde(default = "default_omnibox_url_size")]
    pub history_meta_size: f32,
    /// Side padding of a history popover row, in rem.
    #[serde(default = "default_panel_padding")]
    pub history_padding: f32,
    /// Top and bottom padding of a history popover row, in rem.
    #[serde(default = "default_panel_row_padding")]
    pub history_row_padding: f32,
    /// Favicon in the history popover, in rem.
    #[serde(default = "default_menu_icon_size")]
    pub history_icon_size: f32,
    /// `none`, `mica` or `acrylic`. Windows draws it behind the tab strip and toolbars.
    #[serde(default = "default_backdrop")]
    pub window_backdrop: String,
    /// Check for a new version at startup and once a day.
    #[serde(default = "default_true")]
    pub auto_update: bool,
    /// Version that last ran.
    #[serde(default)]
    pub last_seen_version: String,
    /// Corner or edge of the page area where toasts appear, such as `bottom-right`.
    #[serde(default = "default_toast_position")]
    pub toast_position: String,
    /// Pages that open files of each type inside the browser. Missing means the PDF editor.
    #[serde(default = "default_file_handlers")]
    pub file_handlers: Vec<FileHandler>,
    /// Width of the docked agent panel, in CSS pixels. An older file omits this and opens at 380.
    #[serde(default = "default_agent_panel_width")]
    pub agent_panel_width: u32,
    /// Edge of the page the docked agent panel sits on: `left` or `right`. Older files open on the right.
    #[serde(default = "default_agent_panel_edge")]
    pub agent_panel_edge: String,
    /// Prompts offered in the agent panel. An older file omits this and gets the summary prompt.
    #[serde(default = "default_agent_suggestions")]
    pub agent_suggestions: Vec<String>,
    /// Hosts the agent will not read, screenshot, or answer about. Also blocked for automation.
    #[serde(default)]
    pub ai_blocked_sites: Vec<String>,
    /// Tokens of prompt text sent to the model. Older text is shortened to fit.
    /// An older file omits this and gets `AI_INPUT_TOKENS_DEFAULT`.
    #[serde(default = "default_ai_max_input_tokens")]
    pub ai_max_input_tokens: u32,
    /// Tokens a reply may use. On Claude, thinking raises a number under 8192.
    /// An older file omits this and gets `AI_OUTPUT_TOKENS_DEFAULT`.
    #[serde(default = "default_ai_max_output_tokens")]
    pub ai_max_output_tokens: u32,
    /// Agent, recorded flows, schedules and the MCP server. An older file omits this.
    #[serde(default)]
    pub automation: AutomationSettings,
}

pub const DEFAULT_MCP_PORT: u16 = 17345;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationSettings {
    pub enabled: bool,
    /// Model for the agent. Blank uses the AI provider's model.
    pub agent_model: String,
    /// Actions one agent run may take before it stops.
    pub max_steps: u32,
    /// Ask before purchases, sends, deletes, uploads and similar actions.
    pub confirm_sensitive: bool,
    /// When not empty, automation may only act on these hosts without asking.
    pub allowed_sites: Vec<String>,
    /// Hosts automation never touches.
    pub blocked_sites: Vec<String>,
    /// Send a screenshot with each step. Off sends the text snapshot only.
    pub screenshots_to_model: bool,
    pub mcp_enabled: bool,
    pub mcp_port: u16,
    /// MCP clients may read pages but not click, type or navigate.
    pub mcp_read_only: bool,
    /// MCP clients may run scripts in pages.
    pub mcp_allow_evaluate: bool,
    /// Scheduled flows and monitors run.
    pub scheduler_enabled: bool,
    /// Scheduled runs wait while the PC is on battery.
    pub pause_on_battery: bool,
    /// Autonomy new agent runs start with: `ask`, `auto` or `full`.
    pub default_autonomy: String,
    /// Helper agents one run may have working at once. Zero turns helpers off.
    pub max_parallel_agents: u32,
    /// The agent keeps notes across runs and reads them back.
    pub agent_memory: bool,
    /// Show a Windows notification when a background run finishes or needs you.
    pub agent_notify: bool,
    /// The agent may run JavaScript in pages.
    pub agent_allow_script: bool,
    /// Show the model's reply as it is written.
    pub stream_replies: bool,
    /// The agent may use the mouse and keyboard outside the browser. Off by default.
    pub desktop_control: bool,
    /// Optional default automation profile id per domain host.
    #[serde(default)]
    pub domain_profiles: std::collections::BTreeMap<String, String>,
}

pub const MAX_AGENT_STEPS: u32 = 500;
pub const MAX_PARALLEL_AGENTS: u32 = 6;

impl Default for AutomationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            agent_model: String::new(),
            max_steps: 30,
            confirm_sensitive: true,
            allowed_sites: Vec::new(),
            blocked_sites: Vec::new(),
            screenshots_to_model: true,
            mcp_enabled: false,
            mcp_port: DEFAULT_MCP_PORT,
            mcp_read_only: false,
            mcp_allow_evaluate: false,
            scheduler_enabled: true,
            pause_on_battery: true,
            default_autonomy: "ask".into(),
            max_parallel_agents: 3,
            agent_memory: true,
            agent_notify: true,
            agent_allow_script: false,
            stream_replies: true,
            desktop_control: false,
            domain_profiles: std::collections::BTreeMap::new(),
        }
    }
}

impl AutomationSettings {
    fn normalize(mut self) -> Self {
        self.agent_model = self.agent_model.trim().chars().take(120).collect();
        self.max_steps = self.max_steps.clamp(5, MAX_AGENT_STEPS);
        if !matches!(self.default_autonomy.as_str(), "ask" | "auto" | "full") {
            self.default_autonomy = "ask".into();
        }
        self.max_parallel_agents = self.max_parallel_agents.min(MAX_PARALLEL_AGENTS);
        if self.mcp_port < 1024 {
            self.mcp_port = DEFAULT_MCP_PORT;
        }
        self.allowed_sites = automation_hosts(&self.allowed_sites);
        self.blocked_sites = automation_hosts(&self.blocked_sites);
        self
    }
}

fn automation_hosts(list: &[String]) -> Vec<String> {
    let mut sites: Vec<String> = Vec::new();
    for raw in list {
        let host = sleep_site_key(raw);
        let host = if host.is_empty() {
            crate::adblock::site_key(raw.trim())
        } else {
            host
        };
        if host.is_empty()
            || host.len() > 253
            || host.chars().any(char::is_whitespace)
            || sites.contains(&host)
        {
            continue;
        }
        sites.push(host);
        if sites.len() >= 500 {
            break;
        }
    }
    sites
}

const TAB_LAYOUTS: &[&str] = &["horizontal", "vertical"];
pub const TOAST_POSITIONS: &[&str] = &[
    "top-left",
    "top-center",
    "top-right",
    "bottom-left",
    "bottom-center",
    "bottom-right",
];

fn default_toast_position() -> String {
    "bottom-right".into()
}
const TAB_CYCLE_ORDERS: &[&str] = &["strip", "recent"];

fn default_tab_cycle_order() -> String {
    "strip".into()
}

const BACKDROPS: &[&str] = &["none", "mica", "acrylic"];

fn default_backdrop() -> String {
    "none".into()
}

fn default_ui_font() -> String {
    "system".into()
}

fn default_agent_font() -> String {
    "atkinson".into()
}

fn default_true() -> bool {
    true
}


fn default_hotkey() -> String {
    crate::system::DEFAULT_HOTKEY.into()
}

fn default_vertical_tabs_width() -> u32 {
    240
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct TabSleepSettings {
    pub enabled: bool,
    /// Minutes a tab stays off screen before it sleeps.
    pub minutes: u32,
    /// Older files may set this. Pinned tabs never sleep, so load maps it to false.
    pub sleep_pinned: bool,
    /// Hosts that never sleep, lowercase and without a leading `www.`.
    pub never_sleep_sites: Vec<String>,
}

impl Default for TabSleepSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            minutes: 30,
            sleep_pinned: false,
            never_sleep_sites: Vec::new(),
        }
    }
}

impl TabSleepSettings {
    fn normalize(mut self) -> Self {
        self.minutes = self.minutes.clamp(5, 720);
        self.sleep_pinned = false;
        let mut sites: Vec<String> = Vec::new();
        for raw in &self.never_sleep_sites {
            let host = sleep_site_key(raw);
            if host.is_empty()
                || host.len() > 253
                || host.chars().any(char::is_whitespace)
                || sites.contains(&host)
            {
                continue;
            }
            sites.push(host);
            if sites.len() >= 1000 {
                break;
            }
        }
        self.never_sleep_sites = sites;
        self
    }

    pub fn never_sleeps(&self, url: &str) -> bool {
        let host = sleep_site_key(url);
        !host.is_empty()
            && self
                .never_sleep_sites
                .iter()
                .any(|site| host == *site || host.ends_with(&format!(".{site}")))
    }
}

/// What the agent says on a page blocked for AI, before it reads the page or takes a screenshot.
pub const AI_SITE_BLOCKED: &str = "Not allowed on this site.";

/// Host of a URL or a bare host, as the never-sleep list stores it. Empty for pages without a host.
pub fn sleep_site_key(raw: &str) -> String {
    let raw = raw.trim();
    let host = if raw.contains("://") {
        match url::Url::parse(raw) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => {
                url.host_str().unwrap_or_default().to_string()
            }
            _ => String::new(),
        }
    } else {
        raw.split('/').next().unwrap_or_default().to_string()
    };
    crate::adblock::site_key(&host)
}

impl BrowserSettings {
    /// Whether the agent may not read, screenshot, or answer about this page.
    pub fn ai_blocked(&self, url: &str) -> bool {
        let host = sleep_site_key(url);
        !host.is_empty()
            && self
                .ai_blocked_sites
                .iter()
                .any(|site| host == *site || host.ends_with(&format!(".{site}")))
    }

    /// Automation settings with every site blocked for AI included in the blocklist.
    pub fn automation_with_blocks(&self) -> AutomationSettings {
        let mut auto = self.automation.clone();
        for site in &self.ai_blocked_sites {
            if !auto.blocked_sites.iter().any(|item| item == site) {
                auto.blocked_sites.push(site.clone());
            }
        }
        auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AdblockSettings {
    pub enabled: bool,
    /// Hosts where blocking is paused, lowercase and without a leading `www.`.
    pub allowed_sites: Vec<String>,
    pub sponsored_disabled_sites: Vec<String>,
    /// Cosmetic selectors keyed by exact hostname, including any www prefix.
    #[serde(default, deserialize_with = "read_element_rules")]
    pub element_rules: BTreeMap<String, Vec<String>>,
}

fn read_element_rules<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let mut rules = BTreeMap::new();
    if let serde_json::Value::Object(entries) = serde_json::Value::deserialize(deserializer)? {
        for (host, value) in entries {
            if let serde_json::Value::Array(items) = value {
                let selectors = items.into_iter().filter_map(|item| match item {
                    serde_json::Value::String(selector) => Some(selector),
                    _ => None,
                });
                rules.insert(host, selectors.collect());
            }
        }
    }
    Ok(rules)
}

impl Default for AdblockSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            allowed_sites: Vec::new(),
            sponsored_disabled_sites: Vec::new(),
            element_rules: BTreeMap::new(),
        }
    }
}

impl AdblockSettings {
    fn normalize(mut self) -> Self {
        let mut sites: Vec<String> = Vec::new();
        for raw in &self.allowed_sites {
            let host = crate::adblock::site_key(raw);
            if host.is_empty()
                || host.len() > 253
                || host.chars().any(char::is_whitespace)
                || sites.contains(&host)
            {
                continue;
            }
            sites.push(host);
            if sites.len() >= 1000 {
                break;
            }
        }
        self.allowed_sites = sites;
        let mut disabled = Vec::new();
        for raw in &self.sponsored_disabled_sites {
            if let Some(site) = crate::adblock::sponsored_site(&crate::adblock::site_key(raw)) {
                let site = site.to_owned();
                if !disabled.contains(&site) {
                    disabled.push(site);
                }
            }
        }
        self.sponsored_disabled_sites = disabled;
        let mut rules = BTreeMap::<String, Vec<String>>::new();
        for (host, selectors) in self.element_rules {
            let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
            if host.is_empty() || host.len() > 253 || host.chars().any(char::is_whitespace) {
                continue;
            }
            let saved = rules.entry(host).or_default();
            for selector in selectors {
                let selector = selector.trim().to_owned();
                if !selector.is_empty() && selector.encode_utf16().count() <= 1024 && !saved.contains(&selector) {
                    saved.push(selector);
                }
            }
        }
        rules.retain(|_, selectors| !selectors.is_empty());
        self.element_rules = rules;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PageCaptureSettings {
    /// The whole document, not only what is on screen.
    pub full_page: bool,
    /// Scroll through the page first so lazy images load.
    pub load_lazy: bool,
}

impl Default for PageCaptureSettings {
    fn default() -> Self {
        Self {
            full_page: true,
            load_lazy: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PageMarkdownSettings {
    /// `article` keeps the main content. `page` keeps the whole document.
    pub scope: String,
    pub images: bool,
    pub links: bool,
    /// Title and source URL above the content.
    pub header: bool,
}

impl Default for PageMarkdownSettings {
    fn default() -> Self {
        Self {
            scope: "article".into(),
            images: true,
            links: true,
            header: true,
        }
    }
}

impl PageMarkdownSettings {
    fn normalize(mut self) -> Self {
        if self.scope != "article" && self.scope != "page" {
            self.scope = "article".into();
        }
        self
    }
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            desk_drive: Default::default(),
            search_engine: "google".into(),
            custom_search_url: String::new(),
            home_page: paths::BOOKMARKS.into(),
            startup: "restore".into(),
            pinned_tabs: Vec::new(),
            download_dir: String::new(),
            ask_where_to_save: false,
            accelerate_downloads: true,
            download_name_template: String::new(),
            show_bookmarks_bar: true,
            bookmarks_bar_folder_icons: true,
            bookmarks_bar_align: default_bookmarks_bar_align(),
            bookmarks_bar_text_size: default_bar_text_size(),
            bookmarks_bar_padding: default_bar_padding(),
            bookmark_folder_text_size: default_folder_text_size(),
            bookmark_folder_padding: default_folder_padding(),
            bookmarks_bar_menu_text_size: default_menu_text_size(),
            bookmarks_bar_menu_padding: default_menu_padding(),
            bookmarks_bar_icon_size: default_bookmarks_bar_icon_size(),
            bookmarks_bar_height: default_bookmarks_bar_height(),
            bookmarks_bar_divider_padding: default_bar_divider_padding(),
            bookmarks_bar_divider_thickness: default_bar_divider_thickness(),
            bookmarks_bar_divider_length: default_bar_divider_length(),
            bookmarks_bar_divider_line: default_divider_line(),
            bookmarks_bar_divider_shape: default_divider_shape(),
            bookmark_folder_icon_size: default_bookmark_folder_icon_size(),
            bookmark_divider_padding: default_folder_divider_padding(),
            bookmark_divider_padding_top: None,
            bookmark_divider_padding_bottom: None,
            bookmark_divider_label_padding_top: None,
            bookmark_divider_label_padding_bottom: None,
            bookmark_divider_inset: default_folder_divider_inset(),
            bookmark_divider_thickness: default_folder_divider_thickness(),
            bookmark_divider_length: default_folder_divider_length(),
            bookmark_divider_line: default_divider_line(),
            bookmark_divider_shape: default_divider_shape(),
            bookmarks_bar_menu_icon_size: default_bookmarks_bar_menu_icon_size(),
            bookmarks_bar_menu_width: default_bookmarks_bar_menu_width(),
            bookmark_editor_text_size: default_bookmark_editor_text_size(),
            bookmark_editor_padding: default_bookmark_editor_padding(),
            bookmark_editor_row_padding: default_bookmark_editor_row_padding(),
            bookmark_editor_icon_size: default_bookmark_editor_icon_size(),
            bookmark_editor_list_height: default_bookmark_editor_list_height(),
            bookmark_editor_width: default_bookmark_editor_width(),
            bookmark_editor_last_place: None,
            legacy_bookmark_size: None,
            show_status_bar: true,
            status_stats: true,
            theme: "zinc".into(),
            color_mode: "dark".into(),
            ui_font: default_ui_font(),
            agent_font: default_agent_font(),
            ui_zoom: 100,
            page_zoom: default_page_zoom(),
            sync_folder: String::new(),
            sync_revision: 0,
            sync_bookmarks_revision: 0,
            sync_settings_revision: 0,
            sync_history_revision: 0,
            page_capture: PageCaptureSettings::default(),
            page_markdown: PageMarkdownSettings::default(),
            hidden_toolbar_extensions: Vec::new(),
            toolbar_placements: BTreeMap::new(),
            toolbar_order: Vec::new(),
            disabled_builtin_tools: Vec::new(),
            dev_tools_settled: false,
            vertical_toolbar: true,
            toolbar_side: String::new(),
            vertical_toolbar_labels: false,
            show_tools_toolbar: true,
            site_accent: true,
            pin_tab_border: true,
            ai_provider: "local".into(),
            ai_providers: AiProviders::default(),
            disabled_gateway_models: Vec::new(),
            legacy_assistant_endpoint: None,
            legacy_assistant_model: None,
            legacy_assistant_key: None,
            summon_hotkey: default_hotkey(),
            battery_saver: true,
            adblock: AdblockSettings::default(),
            tab_layout: "horizontal".into(),
            vertical_tabs_collapsed: false,
            vertical_tabs_width: default_vertical_tabs_width(),
            mute_background_tabs: false,
            peek_on_shift_click: true,
            tab_sleep: TabSleepSettings::default(),
            close_window_with_last_tab: true,
            strip_tracking: true,
            fingerprint_shield: false,
            https_only: false,
            https_exceptions: Vec::new(),
            index_page_text: true,
            tab_cycle_order: default_tab_cycle_order(),
            tab_switcher: true,
            tab_hover_preview: true,
            tab_console_errors: true,
            tab_width: default_tab_width(),
            tab_item_text_size: default_tab_item_text_size(),
            tab_item_padding: default_tab_item_padding(),
            tab_menu_text_size: default_tab_menu_text_size(),
            tab_menu_padding: default_tab_menu_padding(),
            tab_item_height: default_tab_item_height(),
            tab_icon_size: default_tab_icon_size(),
            tab_menu_icon_size: default_tab_menu_icon_size(),
            tab_menu_height: 0.0,
            tab_menu_width: default_tab_menu_width(),
            menu_text_size: default_menu_text_size(),
            menu_padding: default_menu_padding(),
            menu_height: default_menu_height(),
            menu_icon_size: default_menu_icon_size(),
            toolbar_height: default_toolbar_height(),
            toolbar_button_size: default_toolbar_button_size(),
            toolbar_icon_size: default_toolbar_icon_size(),
            address_height: default_address_height(),
            address_text_size: default_address_text_size(),
            omnibox_row_height: default_omnibox_row_height(),
            omnibox_text_size: default_menu_text_size(),
            omnibox_icon_size: default_menu_icon_size(),
            omnibox_url_size: default_omnibox_url_size(),
            downloads_panel_width: default_downloads_panel_width(),
            downloads_text_size: default_menu_text_size(),
            downloads_padding: default_panel_padding(),
            downloads_row_padding: default_panel_row_padding(),
            downloads_icon_size: default_downloads_icon_size(),
            history_panel_width: default_history_panel_width(),
            history_text_size: default_menu_text_size(),
            history_meta_size: default_omnibox_url_size(),
            history_padding: default_panel_padding(),
            history_row_padding: default_panel_row_padding(),
            history_icon_size: default_menu_icon_size(),
            window_backdrop: default_backdrop(),
            auto_update: true,
            last_seen_version: String::new(),
            toast_position: default_toast_position(),
            file_handlers: default_file_handlers(),
            agent_panel_width: default_agent_panel_width(),
            agent_panel_edge: default_agent_panel_edge(),
            agent_suggestions: default_agent_suggestions(),
            ai_blocked_sites: Vec::new(),
            ai_max_input_tokens: AI_INPUT_TOKENS_DEFAULT,
            ai_max_output_tokens: AI_OUTPUT_TOKENS_DEFAULT,
            automation: AutomationSettings::default(),
        }
    }
}

impl BrowserSettings {
    pub fn normalize(mut self) -> Self {
        let defaults = Self::default();
        let custom_ok =
            self.search_engine == "custom" && self.custom_search_url.starts_with("http");
        if !custom_ok
            && !SEARCH_ENGINES
                .iter()
                .any(|(id, _)| *id == self.search_engine)
        {
            self.search_engine = defaults.search_engine;
        }
        if !STARTUP_MODES.contains(&self.startup.as_str()) {
            self.startup = defaults.startup;
        }
        if !COLOR_MODES.contains(&self.color_mode.as_str()) {
            self.color_mode = defaults.color_mode;
        }
        if !UI_FONTS.contains(&self.ui_font.as_str()) {
            self.ui_font = defaults.ui_font;
        }
        if !UI_FONTS.contains(&self.agent_font.as_str()) {
            self.agent_font = defaults.agent_font;
        }
        if let Some(preset) = self.legacy_bookmark_size.take() {
            let sizes = match preset.as_str() {
                "small" => Some((0.6875, 0.375, 0.8125, 0.625)),
                "large" => Some((0.875, 0.625, 0.9375, 0.75)),
                "xlarge" => Some((1.0, 0.75, 1.0, 0.875)),
                _ => None,
            };
            let untouched = self.bookmarks_bar_text_size == defaults.bookmarks_bar_text_size
                && self.bookmarks_bar_padding == defaults.bookmarks_bar_padding
                && self.bookmark_folder_text_size == defaults.bookmark_folder_text_size
                && self.bookmark_folder_padding == defaults.bookmark_folder_padding;
            if let (Some((bar_text, bar_padding, folder_text, folder_padding)), true) =
                (sizes, untouched)
            {
                self.bookmarks_bar_text_size = bar_text;
                self.bookmarks_bar_padding = bar_padding;
                self.bookmark_folder_text_size = folder_text;
                self.bookmark_folder_padding = folder_padding;
            }
        }
        if !matches!(
            self.bookmarks_bar_align.as_str(),
            "left" | "center" | "right"
        ) {
            self.bookmarks_bar_align = default_bookmarks_bar_align();
        }
        self.bookmarks_bar_text_size = rem_in(
            self.bookmarks_bar_text_size,
            BOOKMARK_TEXT_REM,
            defaults.bookmarks_bar_text_size,
        );
        self.bookmarks_bar_padding = rem_in(
            self.bookmarks_bar_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmarks_bar_padding,
        );
        self.bookmark_folder_text_size = rem_in(
            self.bookmark_folder_text_size,
            BOOKMARK_TEXT_REM,
            defaults.bookmark_folder_text_size,
        );
        self.bookmark_folder_padding = rem_in(
            self.bookmark_folder_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmark_folder_padding,
        );
        self.bookmarks_bar_menu_text_size = rem_in(
            self.bookmarks_bar_menu_text_size,
            BOOKMARK_TEXT_REM,
            defaults.bookmarks_bar_menu_text_size,
        );
        self.bookmarks_bar_menu_padding = rem_in(
            self.bookmarks_bar_menu_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmarks_bar_menu_padding,
        );
        self.tab_width = self.tab_width.clamp(TAB_WIDTH_PX.0, TAB_WIDTH_PX.1);
        self.tab_item_text_size = rem_in(
            self.tab_item_text_size,
            BOOKMARK_TEXT_REM,
            defaults.tab_item_text_size,
        );
        self.tab_item_padding = rem_in(
            self.tab_item_padding,
            BOOKMARK_PADDING_REM,
            defaults.tab_item_padding,
        );
        self.tab_menu_text_size = rem_in(
            self.tab_menu_text_size,
            BOOKMARK_TEXT_REM,
            defaults.tab_menu_text_size,
        );
        self.tab_menu_padding = rem_in(
            self.tab_menu_padding,
            BOOKMARK_PADDING_REM,
            defaults.tab_menu_padding,
        );
        self.tab_item_height = rem_in(self.tab_item_height, HEIGHT_REM, defaults.tab_item_height);
        self.tab_icon_size = rem_in(self.tab_icon_size, ICON_REM, defaults.tab_icon_size);
        self.tab_menu_icon_size = rem_in(
            self.tab_menu_icon_size,
            ICON_REM,
            defaults.tab_menu_icon_size,
        );
        self.tab_menu_height = rem_in(self.tab_menu_height, OPTIONAL_HEIGHT_REM, 0.0);
        self.tab_menu_width = self.tab_menu_width.clamp(MENU_WIDTH_PX.0, MENU_WIDTH_PX.1);
        self.bookmarks_bar_icon_size = rem_in(
            self.bookmarks_bar_icon_size,
            ICON_REM,
            defaults.bookmarks_bar_icon_size,
        );
        self.bookmarks_bar_height = rem_in(
            self.bookmarks_bar_height,
            HEIGHT_REM,
            defaults.bookmarks_bar_height,
        );
        self.bookmarks_bar_divider_padding = rem_in(
            self.bookmarks_bar_divider_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmarks_bar_divider_padding,
        );
        self.bookmarks_bar_divider_thickness = px_in(
            self.bookmarks_bar_divider_thickness,
            DIVIDER_THICKNESS_PX,
            defaults.bookmarks_bar_divider_thickness,
        );
        self.bookmarks_bar_divider_length = px_in(
            self.bookmarks_bar_divider_length,
            DIVIDER_LENGTH_PERCENT,
            defaults.bookmarks_bar_divider_length,
        );
        self.bookmarks_bar_divider_line = divider_line(&self.bookmarks_bar_divider_line);
        self.bookmarks_bar_divider_shape = divider_shape(&self.bookmarks_bar_divider_shape);
        self.bookmark_folder_icon_size = rem_in(
            self.bookmark_folder_icon_size,
            ICON_REM,
            defaults.bookmark_folder_icon_size,
        );
        self.bookmark_divider_padding = rem_in(
            self.bookmark_divider_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmark_divider_padding,
        );
        let plain = self.bookmark_divider_padding;
        let labeled = default_folder_divider_label_padding();
        self.bookmark_divider_padding_top =
            Some(optional_rem(self.bookmark_divider_padding_top, plain));
        self.bookmark_divider_padding_bottom =
            Some(optional_rem(self.bookmark_divider_padding_bottom, plain));
        self.bookmark_divider_label_padding_top = Some(optional_rem(
            self.bookmark_divider_label_padding_top,
            labeled,
        ));
        self.bookmark_divider_label_padding_bottom = Some(optional_rem(
            self.bookmark_divider_label_padding_bottom,
            labeled,
        ));
        self.bookmark_divider_inset = rem_in(
            self.bookmark_divider_inset,
            DIVIDER_INSET_REM,
            defaults.bookmark_divider_inset,
        );
        self.bookmark_divider_thickness = px_in(
            self.bookmark_divider_thickness,
            DIVIDER_THICKNESS_PX,
            defaults.bookmark_divider_thickness,
        );
        self.bookmark_divider_length = px_in(
            self.bookmark_divider_length,
            DIVIDER_LENGTH_PERCENT,
            defaults.bookmark_divider_length,
        );
        self.bookmark_divider_line = divider_line(&self.bookmark_divider_line);
        self.bookmark_divider_shape = divider_shape(&self.bookmark_divider_shape);
        self.bookmarks_bar_menu_icon_size = rem_in(
            self.bookmarks_bar_menu_icon_size,
            ICON_REM,
            defaults.bookmarks_bar_menu_icon_size,
        );
        self.bookmarks_bar_menu_width = self
            .bookmarks_bar_menu_width
            .clamp(MENU_WIDTH_PX.0, MENU_WIDTH_PX.1);
        self.bookmark_editor_text_size = rem_in(
            self.bookmark_editor_text_size,
            BOOKMARK_TEXT_REM,
            defaults.bookmark_editor_text_size,
        );
        self.bookmark_editor_padding = rem_in(
            self.bookmark_editor_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmark_editor_padding,
        );
        self.bookmark_editor_row_padding = rem_in(
            self.bookmark_editor_row_padding,
            BOOKMARK_PADDING_REM,
            defaults.bookmark_editor_row_padding,
        );
        self.bookmark_editor_icon_size = rem_in(
            self.bookmark_editor_icon_size,
            ICON_REM,
            defaults.bookmark_editor_icon_size,
        );
        self.bookmark_editor_list_height = rem_in(
            self.bookmark_editor_list_height,
            LIST_HEIGHT_REM,
            defaults.bookmark_editor_list_height,
        );
        self.bookmark_editor_width = self
            .bookmark_editor_width
            .clamp(PANEL_WIDTH_PX.0, PANEL_WIDTH_PX.1);
        self.bookmark_editor_last_place = self
            .bookmark_editor_last_place
            .take()
            .and_then(BookmarkEditorLastPlace::normalize);
        self.menu_text_size = rem_in(
            self.menu_text_size,
            BOOKMARK_TEXT_REM,
            defaults.menu_text_size,
        );
        self.menu_padding = rem_in(
            self.menu_padding,
            BOOKMARK_PADDING_REM,
            defaults.menu_padding,
        );
        self.menu_height = rem_in(self.menu_height, HEIGHT_REM, defaults.menu_height);
        self.menu_icon_size = rem_in(self.menu_icon_size, ICON_REM, defaults.menu_icon_size);
        self.toolbar_height = rem_in(self.toolbar_height, HEIGHT_REM, defaults.toolbar_height);
        self.toolbar_button_size = rem_in(
            self.toolbar_button_size,
            HEIGHT_REM,
            defaults.toolbar_button_size,
        );
        self.toolbar_icon_size =
            rem_in(self.toolbar_icon_size, ICON_REM, defaults.toolbar_icon_size);
        self.address_height = rem_in(self.address_height, HEIGHT_REM, defaults.address_height);
        self.address_text_size = rem_in(
            self.address_text_size,
            BOOKMARK_TEXT_REM,
            defaults.address_text_size,
        );
        self.omnibox_row_height = rem_in(
            self.omnibox_row_height,
            HEIGHT_REM,
            defaults.omnibox_row_height,
        );
        self.omnibox_text_size = rem_in(
            self.omnibox_text_size,
            BOOKMARK_TEXT_REM,
            defaults.omnibox_text_size,
        );
        self.omnibox_icon_size =
            rem_in(self.omnibox_icon_size, ICON_REM, defaults.omnibox_icon_size);
        self.omnibox_url_size = rem_in(
            self.omnibox_url_size,
            BOOKMARK_TEXT_REM,
            defaults.omnibox_url_size,
        );
        self.downloads_panel_width = self
            .downloads_panel_width
            .clamp(PANEL_WIDTH_PX.0, PANEL_WIDTH_PX.1);
        self.downloads_text_size = rem_in(
            self.downloads_text_size,
            BOOKMARK_TEXT_REM,
            defaults.downloads_text_size,
        );
        self.downloads_padding = rem_in(
            self.downloads_padding,
            BOOKMARK_PADDING_REM,
            defaults.downloads_padding,
        );
        self.downloads_row_padding = rem_in(
            self.downloads_row_padding,
            BOOKMARK_PADDING_REM,
            defaults.downloads_row_padding,
        );
        self.downloads_icon_size = rem_in(
            self.downloads_icon_size,
            ICON_REM,
            defaults.downloads_icon_size,
        );
        self.history_panel_width = self
            .history_panel_width
            .clamp(PANEL_WIDTH_PX.0, PANEL_WIDTH_PX.1);
        self.history_text_size = rem_in(
            self.history_text_size,
            BOOKMARK_TEXT_REM,
            defaults.history_text_size,
        );
        self.history_meta_size = rem_in(
            self.history_meta_size,
            BOOKMARK_TEXT_REM,
            defaults.history_meta_size,
        );
        self.history_padding = rem_in(
            self.history_padding,
            BOOKMARK_PADDING_REM,
            defaults.history_padding,
        );
        self.history_row_padding = rem_in(
            self.history_row_padding,
            BOOKMARK_PADDING_REM,
            defaults.history_row_padding,
        );
        self.history_icon_size =
            rem_in(self.history_icon_size, ICON_REM, defaults.history_icon_size);
        if self.theme.trim().is_empty() {
            self.theme = defaults.theme;
        }
        if self.home_page.trim().is_empty() || self.home_page == paths::NEW_TAB {
            self.home_page = defaults.home_page;
        }
        self.ui_zoom = ((self.ui_zoom.clamp(80, 150) + 2) / 5) * 5;
        self.page_zoom = snap_page_zoom(self.page_zoom);
        self.page_markdown = self.page_markdown.normalize();
        self.hidden_toolbar_extensions =
            toolbar_hidden(&self.hidden_toolbar_extensions);
        self.toolbar_placements = normalize_toolbar_placements(self.toolbar_placements);
        self.toolbar_order = toolbar_hidden(&self.toolbar_order);
        self.disabled_builtin_tools =
            toolbar_hidden(&self.disabled_builtin_tools);
        self.toolbar_side = normalize_toolbar_side(&self.toolbar_side, self.vertical_toolbar);
        self.vertical_toolbar = self.toolbar_side == "right";
        self.migrate_ai_provider();
        if hotkey_blank(&self.summon_hotkey) {
            self.summon_hotkey = default_hotkey();
        }
        self.adblock = self.adblock.normalize();
        self.agent_panel_width = self
            .agent_panel_width
            .clamp(AGENT_PANEL_WIDTH_PX.0, AGENT_PANEL_WIDTH_PX.1);
        if self.agent_panel_edge != "left" {
            self.agent_panel_edge = default_agent_panel_edge();
        }
        self.agent_suggestions = clean_agent_suggestions(&self.agent_suggestions);
        self.ai_blocked_sites = automation_hosts(&self.ai_blocked_sites);
        self.ai_max_input_tokens = clean_token_limit(
            self.ai_max_input_tokens,
            AI_INPUT_TOKENS_MIN,
            AI_INPUT_TOKENS_MAX,
            AI_INPUT_TOKENS_DEFAULT,
        );
        self.ai_max_output_tokens = clean_token_limit(
            self.ai_max_output_tokens,
            AI_OUTPUT_TOKENS_MIN,
            AI_OUTPUT_TOKENS_MAX,
            AI_OUTPUT_TOKENS_DEFAULT,
        );
        self.automation = self.automation.normalize();
        if !TAB_LAYOUTS.contains(&self.tab_layout.as_str()) {
            self.tab_layout = defaults.tab_layout.clone();
        }
        if !TAB_CYCLE_ORDERS.contains(&self.tab_cycle_order.as_str()) {
            self.tab_cycle_order = defaults.tab_cycle_order.clone();
        }
        if !BACKDROPS.contains(&self.window_backdrop.as_str()) {
            self.window_backdrop = defaults.window_backdrop.clone();
        }
        if !TOAST_POSITIONS.contains(&self.toast_position.as_str()) {
            self.toast_position = defaults.toast_position.clone();
        }
        self.last_seen_version = self.last_seen_version.trim().chars().take(40).collect();
        self.vertical_tabs_width = self.vertical_tabs_width.clamp(160, 400);
        self.tab_sleep = self.tab_sleep.normalize();
        self.https_exceptions = clean_hosts(&self.https_exceptions);
        self.download_name_template = self
            .download_name_template
            .trim()
            .chars()
            .take(180)
            .collect();
        self.file_handlers = normalize_file_handlers(std::mem::take(&mut self.file_handlers));
        self.sync_folder = folder_from_stored(&self.sync_folder);
        if self.sync_bookmarks_revision == 0
            && self.sync_settings_revision == 0
            && self.sync_history_revision == 0
            && self.sync_revision > 0
        {
            self.sync_bookmarks_revision = self.sync_revision;
            self.sync_settings_revision = self.sync_revision;
            self.sync_history_revision = self.sync_revision;
        }
        self
    }

    /// An older file stored one endpoint. A localhost address becomes Local; anything else becomes Custom.
    fn take_legacy_ai_key(&mut self) -> Option<(String, String)> {
        let key = self.legacy_assistant_key.take()?.trim().to_string();
        let provider = match self.ai_provider.trim() {
            "" => match self.legacy_assistant_endpoint.as_deref().map(str::trim) {
                None | Some("") => "local",
                Some(url) if crate::ai::localhost_endpoint(url) => "local",
                _ => "custom",
            },
            id => id,
        };
        (!key.is_empty()).then(|| (provider.to_string(), key))
    }

    fn migrate_ai_provider(&mut self) {
        if self.ai_provider.trim().is_empty() {
            let endpoint = self.legacy_assistant_endpoint.clone().unwrap_or_default();
            let model = self.legacy_assistant_model.clone().unwrap_or_default();
            let endpoint = endpoint.trim().to_string();
            let model = model.trim().to_string();
            if endpoint.is_empty() && model.is_empty() {
                self.ai_provider = "local".into();
            } else if endpoint.is_empty() || crate::ai::localhost_endpoint(&endpoint) {
                self.ai_provider = "local".into();
                if !endpoint.is_empty() {
                    self.ai_providers.local.endpoint = endpoint;
                }
                if !model.is_empty() {
                    self.ai_providers.local.model = model;
                }
            } else {
                self.ai_provider = "custom".into();
                self.ai_providers.custom.endpoint = endpoint;
                if !model.is_empty() {
                    self.ai_providers.custom.model = model;
                }
            }
        }
        if !AI_PROVIDER_IDS.contains(&self.ai_provider.as_str()) {
            self.ai_provider = "local".into();
        }
        let gateway = &mut self.ai_providers.vercel;
        gateway.endpoint = crate::ai::GATEWAY_ENDPOINT.into();
        gateway.model = gateway.model.trim().to_string();
        if gateway.model.is_empty() {
            gateway.model = crate::ai::GATEWAY_MODEL.into();
        }
        gateway.thinking = clean_thinking(&gateway.thinking);
        self.disabled_gateway_models.retain(|id| !id.trim().eq_ignore_ascii_case(&gateway.model));
        if self.ai_providers.local.endpoint.trim().is_empty() {
            self.ai_providers.local.endpoint = crate::ai::LOCAL_ENDPOINT.into();
        }
        if self.ai_providers.local.model.trim().is_empty() {
            self.ai_providers.local.model = "llama3.2".into();
        }
        self.ai_providers.openai.endpoint = self.ai_providers.openai.endpoint.trim().to_string();
        self.ai_providers.openai.model = self.ai_providers.openai.model.trim().to_string();
        self.ai_providers.openai.thinking = clean_thinking(&self.ai_providers.openai.thinking);
        self.ai_providers.claude.endpoint = self.ai_providers.claude.endpoint.trim().to_string();
        self.ai_providers.claude.model = self.ai_providers.claude.model.trim().to_string();
        self.ai_providers.claude.thinking = clean_thinking(&self.ai_providers.claude.thinking);
        self.ai_providers.custom.endpoint = self.ai_providers.custom.endpoint.trim().to_string();
        self.ai_providers.custom.model = self.ai_providers.custom.model.trim().to_string();
        self.ai_providers.custom.thinking = clean_thinking(&self.ai_providers.custom.thinking);
        self.ai_providers.local.endpoint = self.ai_providers.local.endpoint.trim().to_string();
        self.ai_providers.local.model = self.ai_providers.local.model.trim().to_string();
        self.ai_providers.local.thinking = clean_thinking(&self.ai_providers.local.thinking);
        self.legacy_assistant_endpoint = None;
        self.legacy_assistant_model = None;
    }

    pub fn page_zoom_factor(&self) -> f64 {
        f64::from(self.page_zoom) / 100.0
    }

    pub fn search_url(&self) -> String {
        if self.search_engine == "custom" && !self.custom_search_url.is_empty() {
            return self.custom_search_url.clone();
        }
        SEARCH_ENGINES
            .iter()
            .find(|(id, _)| *id == self.search_engine)
            .map(|(_, url)| (*url).to_string())
            .unwrap_or_else(|| SEARCH_ENGINES[0].1.to_string())
    }

    /// Name of the search engine for labels, such as `Google`. A custom URL is `the web`.
    pub fn search_engine_name(&self) -> &'static str {
        match self.search_engine.as_str() {
            "google" => "Google",
            "bing" => "Bing",
            "duckduckgo" => "DuckDuckGo",
            "brave" => "Brave",
            "startpage" => "Startpage",
            "kagi" => "Kagi",
            "mojeek" => "Mojeek",
            _ => "the web",
        }
    }

    /// The handler for `extension`, compared without a leading dot.
    pub fn handler_for(&self, extension: &str) -> Option<&FileHandler> {
        let extension = clean_extension(extension)?;
        self.file_handlers
            .iter()
            .find(|handler| handler.extension == extension)
    }

    pub fn download_dir(&self, app: &AppHandle) -> PathBuf {
        let configured = self.download_dir.trim();
        if !configured.is_empty() {
            return PathBuf::from(configured);
        }
        app.path()
            .download_dir()
            .unwrap_or_else(|_| paths::data_dir(app).join("Downloads"))
    }
}

pub struct SettingsState(Mutex<BrowserSettings>);

/// First read of an older file applies dev-tool defaults. A file that already settled is left as it is,
/// including when the client omits the flag and `previous_settled` is set.
pub(crate) fn settle_dev_tools(
    settings: &mut BrowserSettings,
    previous_settled: bool,
    release: bool,
) {
    if settings.dev_tools_settled || previous_settled {
        settings.dev_tools_settled = true;
        return;
    }
    if release
        && !settings
            .disabled_builtin_tools
            .iter()
            .any(|id| id == crate::debug::DEBUG_HUD_ID)
    {
        settings
            .disabled_builtin_tools
            .push(crate::debug::DEBUG_HUD_ID.to_string());
    }
    settings.dev_tools_settled = true;
}

pub fn init(app: &AppHandle) {
    if crate::guest::active() {
        let mut loaded = BrowserSettings::default().normalize();
        crate::guest::initial(&mut loaded);
        crate::adblock::configure(&loaded.adblock);
        crate::debug::apply_tool(app, &loaded.disabled_builtin_tools);
        app.manage(SettingsState(Mutex::new(loaded)));
        return;
    }
    let path = paths::data_file(app, FILE);
    let mut loaded: BrowserSettings = crate::sync_conflicts::read_json(app, &path);
    let legacy_key = loaded.take_legacy_ai_key();
    loaded = loaded.normalize();
    settle_dev_tools(&mut loaded, false, !tauri::is_dev());
    if let Some((provider, key)) = legacy_key {
        if crate::secrets::store_legacy_key(app, &provider, &key).is_ok() {
            let _ = crate::files::write_json(&path, &loaded);
        }
    }
    loaded.pinned_tabs = canonicalize_pins(app, &loaded);
    apply_shared_sync_folder(&mut loaded);
    crate::adblock::configure(&loaded.adblock);
    crate::debug::apply_tool(app, &loaded.disabled_builtin_tools);
    app.manage(SettingsState(Mutex::new(loaded)));
    crate::sync_conflicts::note(app, &paths::data_file(app, FILE));
}

fn prefers_light(app: &AppHandle, color_mode: &str) -> bool {
    match color_mode {
        "light" => true,
        "dark" => false,
        _ => app
            .get_window(crate::tabs::WINDOW)
            .and_then(|window| window.theme().ok())
            .is_some_and(|theme| theme == tauri::Theme::Light),
    }
}

/// Popup surface (`--app-zinc-900`) for the saved theme, so a new webview matches the menu before CSS loads.
pub fn popup_surface(app: &AppHandle) -> (u8, u8, u8) {
    let settings = get(app);
    surface_rgb(&settings.theme, prefers_light(app, &settings.color_mode))
}

/// Page background (`--app-zinc-950`) for the saved theme.
pub fn page_surface(app: &AppHandle) -> (u8, u8, u8) {
    let settings = get(app);
    page_rgb(&settings.theme, prefers_light(app, &settings.color_mode))
}

pub fn page_color(app: &AppHandle) -> Color {
    let (r, g, b) = page_surface(app);
    Color(r, g, b, 255)
}

/// Writes the Windows app and system theme. `1` is light and `0` is dark, matching `AppsUseLightTheme`.
pub fn write_windows_color_scheme(light: bool) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW};
    use windows::core::HSTRING;

    let value: u32 = u32::from(light);
    let subkey = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &subkey,
                &HSTRING::from(name),
                REG_DWORD.0,
                Some((&raw const value).cast()),
                4,
            )
        };
        if status != ERROR_SUCCESS {
            return Err("Couldn't change Windows light and dark mode.".into());
        }
    }
    Ok(())
}

/// Asks every window to read the theme written by `write_windows_color_scheme`.
pub fn notify_windows_color_scheme() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SendNotifyMessageW, WM_SETTINGCHANGE,
    };
    use windows::core::w;

    let notice = w!("ImmersiveColorSet");
    let _ = unsafe {
        SendNotifyMessageW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(notice.as_ptr() as isize),
        )
    };
}

/// The Windows app theme. Browser light and dark mode do not change this.
pub fn windows_uses_light(app: &AppHandle) -> bool {
    let theme_of = |label: &str| app.get_window(label).and_then(|window| window.theme().ok());
    if let Some(theme) = theme_of(crate::tabs::WINDOW) {
        return theme == tauri::Theme::Light;
    }
    if app.try_state::<crate::tabs::Tabs>().is_none() {
        return false;
    }
    crate::tabs::browser_labels(app)
        .iter()
        .any(|label| theme_of(label) == Some(tauri::Theme::Light))
}

/// Fill behind a remote page. Matches Windows so a dark site is not framed in white.
pub fn site_canvas(app: &AppHandle) -> Color {
    if windows_uses_light(app) {
        Color(0xff, 0xff, 0xff, 255)
    } else {
        Color(0x20, 0x21, 0x24, 255)
    }
}

fn surface_rgb(theme: &str, light: bool) -> (u8, u8, u8) {
    let table: &[(&str, u8, u8, u8)] = if light {
        &[
            ("nord", 0xe5, 0xe9, 0xf0),
            ("catppuccin", 0xe6, 0xe9, 0xef),
            ("solarized", 0xee, 0xe8, 0xd5),
            ("dracula", 0xf0, 0xf0, 0xe8),
            ("gruvbox", 0xf2, 0xe5, 0xbc),
            ("tokyo", 0xd8, 0xdb, 0xe6),
            ("rosepine", 0xff, 0xfa, 0xf3),
            ("github", 0xf6, 0xf8, 0xfa),
            ("onedark", 0xf4, 0xf4, 0xf4),
            ("slate", 0xff, 0xff, 0xff),
            ("stone", 0xff, 0xff, 0xff),
            ("paper", 0xf4, 0xf4, 0xf0),
            ("graphite", 0xff, 0xff, 0xff),
            ("ink", 0xf4, 0xf4, 0xf4),
            ("fog", 0xf5, 0xf6, 0xf8),
            ("plain", 0xff, 0xff, 0xff),
            ("line", 0xff, 0xff, 0xff),
            ("soft", 0xf7, 0xf4, 0xef),
            ("lift", 0xf6, 0xf6, 0xf6),
            ("sharp", 0xff, 0xff, 0xff),
            ("contrast", 0xff, 0xff, 0xff),
        ]
    } else {
        &[
            ("nord", 0x3b, 0x42, 0x52),
            ("catppuccin", 0x1e, 0x1e, 0x2e),
            ("solarized", 0x07, 0x36, 0x42),
            ("dracula", 0x34, 0x37, 0x46),
            ("gruvbox", 0x32, 0x30, 0x2f),
            ("tokyo", 0x1f, 0x23, 0x35),
            ("rosepine", 0x1f, 0x1d, 0x2e),
            ("github", 0x16, 0x1b, 0x22),
            ("onedark", 0x2c, 0x31, 0x3a),
            ("slate", 0x1e, 0x29, 0x3b),
            ("stone", 0x29, 0x25, 0x24),
            ("paper", 0x2a, 0x2a, 0x27),
            ("graphite", 0x38, 0x38, 0x38),
            ("ink", 0x17, 0x17, 0x17),
            ("fog", 0x36, 0x3c, 0x45),
            ("plain", 0x1f, 0x1f, 0x1f),
            ("line", 0x1a, 0x23, 0x30),
            ("soft", 0x24, 0x22, 0x20),
            ("lift", 0x23, 0x23, 0x23),
            ("sharp", 0x18, 0x18, 0x18),
            ("contrast", 0x0a, 0x0a, 0x0a),
        ]
    };
    table
        .iter()
        .find(|(id, _, _, _)| *id == theme)
        .map(|(_, r, g, b)| (*r, *g, *b))
        .unwrap_or(if light {
            (0xf4, 0xf4, 0xf5)
        } else {
            (0x18, 0x18, 0x1b)
        })
}

fn page_rgb(theme: &str, light: bool) -> (u8, u8, u8) {
    let table: &[(&str, u8, u8, u8)] = if light {
        &[
            ("nord", 0xec, 0xef, 0xf4),
            ("catppuccin", 0xef, 0xf1, 0xf5),
            ("solarized", 0xfd, 0xf6, 0xe3),
            ("dracula", 0xf8, 0xf8, 0xf2),
            ("gruvbox", 0xfb, 0xf1, 0xc7),
            ("tokyo", 0xe1, 0xe2, 0xe7),
            ("rosepine", 0xfa, 0xf4, 0xed),
            ("github", 0xff, 0xff, 0xff),
            ("onedark", 0xfa, 0xfa, 0xfa),
            ("slate", 0xf8, 0xfa, 0xfc),
            ("stone", 0xfa, 0xfa, 0xf9),
            ("paper", 0xff, 0xff, 0xff),
            ("graphite", 0xf3, 0xf3, 0xf3),
            ("ink", 0xff, 0xff, 0xff),
            ("fog", 0xe8, 0xea, 0xed),
            ("plain", 0xf7, 0xf7, 0xf7),
            ("line", 0xf8, 0xfa, 0xfc),
            ("soft", 0xfa, 0xf8, 0xf5),
            ("lift", 0xf3, 0xf3, 0xf3),
            ("sharp", 0xf7, 0xf7, 0xf7),
            ("contrast", 0xff, 0xff, 0xff),
        ]
    } else {
        &[
            ("nord", 0x2e, 0x34, 0x40),
            ("catppuccin", 0x11, 0x11, 0x1b),
            ("solarized", 0x00, 0x2b, 0x36),
            ("dracula", 0x28, 0x2a, 0x36),
            ("gruvbox", 0x28, 0x28, 0x28),
            ("tokyo", 0x1a, 0x1b, 0x26),
            ("rosepine", 0x19, 0x17, 0x24),
            ("github", 0x0d, 0x11, 0x17),
            ("onedark", 0x28, 0x2c, 0x34),
            ("slate", 0x0f, 0x17, 0x2a),
            ("stone", 0x1c, 0x19, 0x17),
            ("paper", 0x1e, 0x1e, 0x1c),
            ("graphite", 0x2b, 0x2b, 0x2b),
            ("ink", 0x0c, 0x0c, 0x0c),
            ("fog", 0x2c, 0x31, 0x38),
            ("plain", 0x14, 0x14, 0x14),
            ("line", 0x10, 0x14, 0x1a),
            ("soft", 0x1a, 0x19, 0x17),
            ("lift", 0x16, 0x16, 0x16),
            ("sharp", 0x10, 0x10, 0x10),
            ("contrast", 0x00, 0x00, 0x00),
        ]
    };
    table
        .iter()
        .find(|(id, _, _, _)| *id == theme)
        .map(|(_, r, g, b)| (*r, *g, *b))
        .unwrap_or(if light {
            (0xfa, 0xfa, 0xfa)
        } else {
            (0x09, 0x09, 0x0b)
        })
}

/// Copies present style keys from `source` onto `current`, then clamps them.
/// A key the source omits stays as it is. Theme and every other key are ignored.
pub fn overlay_style_metrics(
    current: serde_json::Value,
    source: &serde_json::Map<String, serde_json::Value>,
) -> Result<BrowserSettings, String> {
    let mut current = current;
    let Some(object) = current.as_object_mut() else {
        return Err("Settings could not be read.".into());
    };
    for key in STYLE_METRIC_KEYS {
        if let Some(value) = source.get(*key) {
            object.insert((*key).to_string(), value.clone());
        }
    }
    // An older profile stored one padding for a plain divider. Split it when that profile
    // has not saved the separate top and bottom yet.
    if !source.contains_key("bookmarkDividerPaddingTop") {
        if let Some(padding) = source.get("bookmarkDividerPadding") {
            object.insert("bookmarkDividerPaddingTop".to_string(), padding.clone());
            object.insert("bookmarkDividerPaddingBottom".to_string(), padding.clone());
        }
    }
    serde_json::from_value(current)
        .map(BrowserSettings::normalize)
        .map_err(|_| "Settings could not be read.".to_string())
}

/// Copies fine-tune sizes from another profile into this one.
pub fn import_style_metrics(app: &AppHandle, profile_id: &str) -> Result<BrowserSettings, String> {
    let id = profile_id.trim();
    if id.is_empty() {
        return Err("Choose a profile.".into());
    }
    if id == crate::profiles::active_id() {
        return Err("Choose a different profile.".into());
    }
    if !crate::profiles::list(app)
        .iter()
        .any(|profile| profile.id == id)
    {
        return Err("That profile no longer exists.".into());
    }
    let path = paths::profile_data_dir(app, id).join(FILE);
    let source = read_style_source(&path)?;
    let current = serde_json::to_value(get(app)).map_err(|error| error.to_string())?;
    let merged = overlay_style_metrics(current, &source)?;
    save(app, merged)
}

fn read_style_source(
    path: &std::path::Path,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    if !path.is_file() {
        return Ok(serde_json::Map::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| "That profile's settings could not be read.".to_string())?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| "That profile's settings could not be read.".into())
}

pub fn reload(app: &AppHandle) {
    let path = paths::data_file(app, FILE);
    let mut loaded: BrowserSettings = crate::sync_conflicts::read_json(app, &path);
    let legacy_key = loaded.take_legacy_ai_key();
    loaded = loaded.normalize();
    if let Some((provider, key)) = legacy_key {
        if crate::secrets::store_legacy_key(app, &provider, &key).is_ok() {
            let _ = crate::files::write_json(&path, &loaded);
        }
    }
    loaded.pinned_tabs = canonicalize_pins(app, &loaded);
    apply_shared_sync_folder(&mut loaded);
    crate::adblock::configure(&loaded.adblock);
    let (previous_page_zoom, previous_ui_zoom) = {
        let state = app.state::<SettingsState>();
        let mut guard = state.0.lock().expect("settings lock");
        settle_dev_tools(&mut loaded, guard.dev_tools_settled, !tauri::is_dev());
        keep_this_computer(&mut loaded, &guard);
        apply_shared_sync_folder(&mut loaded);
        let previous_page_zoom = guard.page_zoom;
        let previous_ui_zoom = guard.ui_zoom;
        *guard = loaded.clone();
        (previous_page_zoom, previous_ui_zoom)
    };
    crate::debug::apply_tool(app, &loaded.disabled_builtin_tools);
    if loaded.page_zoom != previous_page_zoom {
        crate::tabs::apply_default_page_zoom(app, previous_page_zoom, loaded.page_zoom);
    }
    if loaded.ui_zoom != previous_ui_zoom {
        crate::tabs::apply_ui_zoom(app, previous_ui_zoom, loaded.ui_zoom);
    }
    let _ = app.emit("settings-changed", &loaded);
    crate::tabs::apply_page_background(app);
    crate::tabs::apply_audio_all(app);
    crate::tabs::place_all_toasts(app);
}

pub fn get(app: &AppHandle) -> BrowserSettings {
    app.state::<SettingsState>()
        .0
        .lock()
        .expect("settings lock")
        .clone()
}

pub fn save(app: &AppHandle, settings: BrowserSettings) -> Result<BrowserSettings, String> {
    let saved = store(app, settings, true)?;
    crate::sync::touch();
    Ok(saved)
}

/// Guest keeps security on and never writes a settings file or a sync folder.
fn store_guest(app: &AppHandle, settings: BrowserSettings) -> Result<BrowserSettings, String> {
    let mut settings = settings.normalize();
    crate::guest::lock(&mut settings);
    let (saved, previous_page_zoom, previous_ui_zoom) = {
        let state = app.state::<SettingsState>();
        let mut guard = state.0.lock().expect("settings lock");
        let previous_page_zoom = guard.page_zoom;
        let previous_ui_zoom = guard.ui_zoom;
        *guard = settings.clone();
        (settings, previous_page_zoom, previous_ui_zoom)
    };
    crate::adblock::configure(&saved.adblock);
    crate::debug::apply_tool(app, &saved.disabled_builtin_tools);
    if saved.page_zoom != previous_page_zoom {
        crate::tabs::apply_default_page_zoom(app, previous_page_zoom, saved.page_zoom);
    }
    if saved.ui_zoom != previous_ui_zoom {
        crate::tabs::apply_ui_zoom(app, previous_ui_zoom, saved.ui_zoom);
    }
    let _ = app.emit("settings-changed", &saved);
    crate::tabs::apply_page_background(app);
    crate::tabs::apply_audio_all(app);
    crate::tabs::place_all_toasts(app);
    Ok(saved)
}

/// Writes settings. When `keep_sync` is set, the sync path and revision already stored on this
/// computer stay as they are, so a settings change cannot clear them.
pub fn store(
    app: &AppHandle,
    settings: BrowserSettings,
    keep_sync: bool,
) -> Result<BrowserSettings, String> {
    if crate::guest::active() {
        return store_guest(app, settings);
    }
    let mut settings = settings;
    let legacy_key = settings.take_legacy_ai_key();
    let mut settings = settings.normalize();
    if let Some((provider, key)) = legacy_key {
        let _ = crate::secrets::store_legacy_key(app, &provider, &key);
    }
    settings.pinned_tabs = canonicalize_pins(app, &settings);
    if crate::profiles::active_id() != crate::profiles::DEFAULT_ID {
        apply_shared_sync_folder(&mut settings);
    }
    let (saved, previous_page_zoom, previous_ui_zoom) = {
        let state = app.state::<SettingsState>();
        let mut guard = state.0.lock().expect("settings lock");
        if keep_sync {
            if crate::profiles::active_id() == crate::profiles::DEFAULT_ID {
                settings.sync_folder.clone_from(&guard.sync_folder);
            }
            settings.sync_revision = guard.sync_revision;
            settings.sync_bookmarks_revision = guard.sync_bookmarks_revision;
            settings.sync_settings_revision = guard.sync_settings_revision;
            settings.sync_history_revision = guard.sync_history_revision;
        }
        let previous_page_zoom = guard.page_zoom;
        let previous_ui_zoom = guard.ui_zoom;
        settle_dev_tools(&mut settings, guard.dev_tools_settled, !tauri::is_dev());
        let path = paths::data_file(app, FILE);
        crate::sync_conflicts::store(app, &path, &settings)?;
        if paths::storage_root().is_some() {
            let mut loaded: BrowserSettings = crate::sync_conflicts::read_json(app, &path);
            loaded = loaded.normalize();
            settle_dev_tools(&mut loaded, settings.dev_tools_settled, !tauri::is_dev());
            keep_this_computer(&mut loaded, &settings);
            apply_shared_sync_folder(&mut loaded);
            loaded.pinned_tabs = canonicalize_pins(app, &loaded);
            settings = loaded;
        }
        crate::adblock::configure(&settings.adblock);
        *guard = settings.clone();
        (settings, previous_page_zoom, previous_ui_zoom)
    };
    crate::debug::apply_tool(app, &saved.disabled_builtin_tools);
    if saved.page_zoom != previous_page_zoom {
        crate::tabs::apply_default_page_zoom(app, previous_page_zoom, saved.page_zoom);
    }
    if saved.ui_zoom != previous_ui_zoom {
        crate::tabs::apply_ui_zoom(app, previous_ui_zoom, saved.ui_zoom);
    }
    let _ = app.emit("settings-changed", &saved);
    crate::tabs::apply_page_background(app);
    crate::tabs::apply_audio_all(app);
    crate::tabs::place_all_toasts(app);
    Ok(saved)
}

/// Download folder and sync bookkeeping stay on this computer. Theme and the other shared
/// fields come from the file the other computer wrote.
fn keep_this_computer(loaded: &mut BrowserSettings, previous: &BrowserSettings) {
    loaded.download_dir.clone_from(&previous.download_dir);
    loaded.sync_folder.clone_from(&previous.sync_folder);
    loaded.sync_revision = previous.sync_revision;
    loaded.sync_bookmarks_revision = previous.sync_bookmarks_revision;
    loaded.sync_settings_revision = previous.sync_settings_revision;
    loaded.sync_history_revision = previous.sync_history_revision;
}

/// The sync folder belongs to the Default profile. A storage root already chosen on this
/// computer replaces whatever this file stored. Another profile with no shared folder
/// drops a path of its own so it cannot point somewhere else.
fn apply_shared_sync_folder(loaded: &mut BrowserSettings) {
    if paths::LOCAL_DEV_PROFILE {
        loaded.sync_folder.clear();
        return;
    }
    if let Some(root) = paths::storage_root() {
        loaded.sync_folder = root.to_string_lossy().into_owned();
        return;
    }
    if crate::profiles::active_id() != crate::profiles::DEFAULT_ID {
        loaded.sync_folder.clear();
    }
}

/// A stored `syncFile` points at one json file. The folder beside that file is the sync folder.
fn folder_from_stored(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let path = std::path::Path::new(trimmed);
    if path.is_dir() {
        return trimmed.to_string();
    }
    let looks_like_file = path.is_file() || path.extension().is_some();
    if looks_like_file {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                return parent.to_string_lossy().into_owned();
            }
        }
    }
    trimmed.to_string()
}

fn default_page_zoom() -> u32 {
    100
}

fn default_bar_text_size() -> f32 {
    0.75
}

fn default_bookmarks_bar_align() -> String {
    "left".into()
}

fn default_bar_padding() -> f32 {
    0.5
}

fn default_folder_text_size() -> f32 {
    0.875
}

fn default_folder_padding() -> f32 {
    0.75
}

fn default_menu_text_size() -> f32 {
    0.875
}

fn default_menu_padding() -> f32 {
    0.625
}

fn default_tab_width() -> u32 {
    220
}

fn default_tab_item_text_size() -> f32 {
    0.6875
}

fn default_tab_item_padding() -> f32 {
    0.625
}

fn default_tab_menu_text_size() -> f32 {
    0.875
}

fn default_tab_menu_padding() -> f32 {
    0.625
}

fn default_tab_item_height() -> f32 {
    1.875
}

fn default_tab_icon_size() -> f32 {
    1.0
}

fn default_tab_menu_icon_size() -> f32 {
    1.0
}

fn default_tab_menu_width() -> u32 {
    260
}

fn default_bookmarks_bar_icon_size() -> f32 {
    0.9
}

fn default_bookmarks_bar_height() -> f32 {
    1.5
}

fn default_bar_divider_padding() -> f32 {
    0.375
}

fn default_bar_divider_thickness() -> f32 {
    1.0
}

fn default_bar_divider_length() -> f32 {
    67.0
}

fn default_divider_line() -> String {
    "solid".into()
}

fn default_divider_shape() -> String {
    "square".into()
}

fn default_folder_divider_padding() -> f32 {
    0.375
}

fn default_folder_divider_label_padding() -> f32 {
    0.5
}

fn optional_rem(value: Option<f32>, fallback: f32) -> f32 {
    rem_in(value.unwrap_or(fallback), BOOKMARK_PADDING_REM, fallback)
}

fn default_folder_divider_inset() -> f32 {
    0.75
}

fn default_folder_divider_thickness() -> f32 {
    1.0
}

fn default_folder_divider_length() -> f32 {
    100.0
}

fn divider_line(value: &str) -> String {
    match value {
        "dashed" | "dotted" | "double" => value.to_string(),
        _ => default_divider_line(),
    }
}

fn divider_shape(value: &str) -> String {
    match value {
        "round" | "pill" => value.to_string(),
        _ => default_divider_shape(),
    }
}

fn px_in(value: f32, range: (f32, f32), fallback: f32) -> f32 {
    if !value.is_finite() {
        return fallback;
    }
    value.clamp(range.0, range.1).round()
}

fn default_bookmark_folder_icon_size() -> f32 {
    1.0
}

fn default_bookmarks_bar_menu_icon_size() -> f32 {
    1.0
}

fn default_bookmarks_bar_menu_width() -> u32 {
    280
}

fn default_bookmark_editor_text_size() -> f32 {
    0.75
}

fn default_bookmark_editor_padding() -> f32 {
    0.5
}

fn default_bookmark_editor_row_padding() -> f32 {
    0.5
}

fn default_bookmark_editor_icon_size() -> f32 {
    1.0
}

fn default_bookmark_editor_list_height() -> f32 {
    24.0
}

fn default_bookmark_editor_width() -> u32 {
    400
}

fn default_menu_height() -> f32 {
    2.25
}

fn default_menu_icon_size() -> f32 {
    1.0
}

fn default_toolbar_height() -> f32 {
    2.5
}

fn default_toolbar_button_size() -> f32 {
    2.0
}

fn default_toolbar_icon_size() -> f32 {
    1.0
}

fn default_address_height() -> f32 {
    2.0
}

fn default_address_text_size() -> f32 {
    0.875
}

fn default_omnibox_row_height() -> f32 {
    2.25
}

fn default_omnibox_url_size() -> f32 {
    0.75
}

fn default_downloads_panel_width() -> u32 {
    380
}

fn default_panel_padding() -> f32 {
    0.75
}

fn default_panel_row_padding() -> f32 {
    0.5
}

fn default_downloads_icon_size() -> f32 {
    2.0
}

fn default_history_panel_width() -> u32 {
    380
}

fn default_agent_panel_edge() -> String {
    "right".into()
}

fn default_agent_panel_width() -> u32 {
    AGENT_PANEL_DEFAULT_WIDTH
}

fn default_agent_suggestions() -> Vec<String> {
    vec!["Summarize this page and list the key facts".into()]
}

fn clean_agent_suggestions(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let text: String = item.trim().chars().take(240).collect();
        if text.is_empty() || out.iter().any(|kept: &String| kept == &text) {
            continue;
        }
        out.push(text);
        if out.len() == 12 {
            break;
        }
    }
    out
}

/// Clamps a rem value into `range` and rounds it to 0.0001. Not a number falls back.
fn rem_in(value: f32, range: (f32, f32), fallback: f32) -> f32 {
    if !value.is_finite() {
        return fallback;
    }
    (value.clamp(range.0, range.1) * 10000.0).round() / 10000.0
}

const PAGE_ZOOM_LEVELS: &[u32] = &[
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300,
];

fn snap_page_zoom(value: u32) -> u32 {
    PAGE_ZOOM_LEVELS
        .iter()
        .copied()
        .min_by_key(|level| level.abs_diff(value))
        .unwrap_or(100)
}

/// Drops blanks, duplicates and ids that cannot be an extension id.
fn clean_hosts(hosts: &[String]) -> Vec<String> {
    let mut kept = Vec::new();
    for raw in hosts {
        let host = sleep_site_key(raw);
        if host.is_empty()
            || host.len() > 253
            || host.chars().any(char::is_whitespace)
            || kept.contains(&host)
        {
            continue;
        }
        kept.push(host);
        if kept.len() >= 1000 {
            break;
        }
    }
    kept
}

/// Saved ids that are still available, in that order, then any available id the list does not mention.
pub fn hotkey_blank(token: &str) -> bool {
    token.trim().is_empty() || crate::system::hotkey_mods(token).is_none()
}

/// Lowest, highest, and default prompt size, in tokens.
pub const AI_INPUT_TOKENS_MIN: u32 = 256;
pub const AI_INPUT_TOKENS_MAX: u32 = 1_000_000;
pub const AI_INPUT_TOKENS_DEFAULT: u32 = 128_000;
/// Lowest, highest, and default reply size, in tokens.
pub const AI_OUTPUT_TOKENS_MIN: u32 = 64;
pub const AI_OUTPUT_TOKENS_MAX: u32 = 128_000;
pub const AI_OUTPUT_TOKENS_DEFAULT: u32 = 16_384;

fn default_ai_max_input_tokens() -> u32 {
    AI_INPUT_TOKENS_DEFAULT
}

fn default_ai_max_output_tokens() -> u32 {
    AI_OUTPUT_TOKENS_DEFAULT
}

/// Zero is not a limit, so it becomes the default. Anything outside the range is pulled back in.
fn clean_token_limit(value: u32, min: u32, max: u32, fallback: u32) -> u32 {
    if value == 0 {
        fallback
    } else {
        value.clamp(min, max)
    }
}

fn clean_thinking(value: &str) -> String {
    match value.trim() {
        "low" | "medium" | "high" => value.trim().to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
fn toolbar_order(saved: &[String], available: &[String]) -> Vec<String> {
    let mut ordered = Vec::new();
    for id in saved {
        if available.iter().any(|item| item == id) && !ordered.iter().any(|item| item == id) {
            ordered.push(id.clone());
        }
    }
    for id in available {
        if !ordered.iter().any(|item| item == id) {
            ordered.push(id.clone());
        }
    }
    ordered
}

const BUILTIN_TOOLS: [&str; 14] = [
    "ad-blocker",
    "agent",
    "automations",
    "record-flow",
    "extract",
    "clear-cache",
    "clear-site-data",
    "console",
    "debug-hud",
    "network",
    "network-speed",
    "page-capture",
    "page-controls",
    "scripting",
];

fn normalize_toolbar_side(side: &str, vertical_toolbar: bool) -> String {
    match side {
        "top" | "bottom" => "top".to_string(),
        "right" | "left" => "right".to_string(),
        _ if vertical_toolbar => "right".to_string(),
        _ => "top".to_string(),
    }
}

fn normalize_toolbar_placements(
    placements: BTreeMap<String, ToolbarPlacement>,
) -> BTreeMap<String, ToolbarPlacement> {
    let mut next = BTreeMap::new();
    for (id, placement) in placements {
        let id = id.trim();
        if !BUILTIN_TOOLS.contains(&id) {
            continue;
        }
        next.entry(id.to_string())
            .and_modify(|kept: &mut ToolbarPlacement| {
                kept.primary |= placement.primary;
                kept.secondary |= placement.secondary;
                kept.ab |= placement.ab;
            })
            .or_insert(placement);
    }
    next
}

fn toolbar_hidden(ids: &[String]) -> Vec<String> {
    let mut hidden = Vec::new();
    for id in ids {
        let id = id.trim();
        if !BUILTIN_TOOLS.contains(&id)
            || hidden.iter().any(|kept: &String| kept == id)
        {
            continue;
        }
        hidden.push(id.to_string());
        if hidden.len() >= 200 {
            break;
        }
    }
    hidden
}

fn canonicalize_pins(app: &AppHandle, settings: &BrowserSettings) -> Vec<String> {
    let search = settings.search_url();
    let mut pins = Vec::new();
    for raw in &settings.pinned_tabs {
        let Some(url) = paths::pin_url(app, raw, &search) else {
            continue;
        };
        if pins
            .iter()
            .any(|existing: &String| paths::pin_key(existing) == paths::pin_key(&url))
        {
            continue;
        }
        pins.push(url);
        if pins.len() >= 50 {
            break;
        }
    }
    pins
}

/// Records each built-in tool's pin location, pin status, and place in the toolbar order.
///
/// A saved placement stays as it is, and a saved place in `toolbar_order` stays as it is.
/// A tool the hidden list already names, with no placement yet, is stored as unpinned.
/// Returns whether anything was filled in.
pub fn fill_builtin_toolbar(settings: &mut BrowserSettings, seeds: &[BuiltinToolbarSeed]) -> bool {
    let mut changed = false;
    for seed in seeds {
        let id = seed.id.trim();
        if !BUILTIN_TOOLS.contains(&id) {
            continue;
        }
        let id = id.to_string();
        if !settings.toolbar_placements.contains_key(&id) {
            let unpinned = settings
                .hidden_toolbar_extensions
                .iter()
                .any(|item| item == &id);
            settings.toolbar_placements.insert(
                id.clone(),
                if unpinned {
                    ToolbarPlacement::default()
                } else if seed.address {
                    ToolbarPlacement {
                        primary: true,
                        secondary: false,
                        ab: false,
                    }
                } else {
                    ToolbarPlacement {
                        primary: false,
                        secondary: true,
                        ab: false,
                    }
                },
            );
            changed = true;
        }
        let pinned = settings
            .toolbar_placements
            .get(&id)
            .is_some_and(|place| place.primary || place.secondary || place.ab);
        let was_hidden = settings
            .hidden_toolbar_extensions
            .iter()
            .any(|item| item == &id);
        if pinned && was_hidden {
            settings
                .hidden_toolbar_extensions
                .retain(|item| item != &id);
            changed = true;
        } else if !pinned && !was_hidden {
            settings.hidden_toolbar_extensions.push(id.clone());
            changed = true;
        }
        if !settings.toolbar_order.iter().any(|item| item == &id) {
            settings.toolbar_order.push(id);
            changed = true;
        }
    }
    changed
}

pub fn update(
    app: &AppHandle,
    change: impl FnOnce(&mut BrowserSettings),
) -> Result<BrowserSettings, String> {
    let mut settings = get(app);
    change(&mut settings);
    save(app, settings)
}

#[cfg(test)]
mod tests {
    use super::{folder_from_stored, snap_page_zoom};

    #[test]
    fn the_old_new_tab_home_page_opens_bookmarks() {
        let mut settings = super::BrowserSettings::default();
        settings.home_page = crate::paths::NEW_TAB.into();
        assert_eq!(settings.normalize().home_page, crate::paths::BOOKMARKS);
        let mut custom = super::BrowserSettings::default();
        custom.home_page = "https://example.com".into();
        assert_eq!(custom.normalize().home_page, "https://example.com");
    }

    #[test]
    fn older_settings_get_page_tool_defaults() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"searchEngine":"bing","printEditor":{"paper":"a9","textSize":400}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.search_engine, "bing");
        assert!(loaded.page_capture.full_page);
        assert_eq!(loaded.page_markdown.scope, "article");
        assert!(loaded.page_markdown.images);
        assert!(loaded.page_markdown.links);
        assert!(loaded.page_markdown.header);
        assert!(loaded.hidden_toolbar_extensions.is_empty());
        assert!(loaded.toolbar_placements.is_empty());
    }

    #[test]
    fn a_bad_markdown_scope_falls_back_to_article() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"searchEngine":"bing","pageMarkdown":{"scope":"nope","images":false}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.page_markdown.scope, "article");
        assert!(!loaded.page_markdown.images);
        assert!(loaded.page_markdown.links);
        assert!(loaded.page_markdown.header);
    }

    #[test]
    fn older_settings_get_ad_blocker_defaults() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert!(loaded.adblock.enabled);
        assert!(loaded.adblock.allowed_sites.is_empty());
        assert!(loaded.accelerate_downloads);
        assert!(loaded.download_name_template.is_empty());
        assert!(loaded.show_status_bar);
        assert!(loaded.status_stats);
    }

    #[test]
    fn older_settings_get_privacy_defaults() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert!(loaded.strip_tracking);
        assert!(!loaded.fingerprint_shield);
        assert!(!loaded.https_only);
        assert!(loaded.https_exceptions.is_empty());
        assert!(loaded.index_page_text);
    }

    #[test]
    fn older_settings_get_tab_feature_defaults() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.tab_layout, "horizontal");
        assert!(!loaded.vertical_tabs_collapsed);
        assert_eq!(loaded.vertical_tabs_width, 240);
        assert!(!loaded.mute_background_tabs);
        assert!(loaded.peek_on_shift_click);
        assert!(loaded.tab_hover_preview);
        assert!(loaded.tab_console_errors);
        assert!(loaded.pin_tab_border);
        assert_eq!(loaded.tab_width, 220);
        assert_eq!(loaded.tab_item_text_size, 0.6875);
        assert_eq!(loaded.tab_item_padding, 0.625);
        assert_eq!(loaded.tab_menu_text_size, 0.875);
        assert_eq!(loaded.tab_menu_padding, 0.625);
        assert!(loaded.tab_sleep.enabled);
        assert_eq!(loaded.tab_sleep.minutes, 30);
        assert!(!loaded.tab_sleep.sleep_pinned);
        assert!(loaded.close_window_with_last_tab);
    }

    #[test]
    fn an_older_file_that_let_pinned_tabs_sleep_keeps_them_awake() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"tabSleep":{"enabled":true,"minutes":30,"sleepPinned":true,"neverSleepSites":[]}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert!(!loaded.tab_sleep.sleep_pinned);
        assert!(loaded.tab_sleep.enabled);
    }

    #[test]
    fn older_settings_keep_extensions_on_the_address_bar() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert!(loaded.vertical_toolbar);
        assert!(!loaded.vertical_toolbar_labels);
        assert!(loaded.show_tools_toolbar);
        assert_eq!(loaded.toolbar_side, "right");
        assert!(loaded.disabled_builtin_tools.is_empty());
    }

    #[test]
    fn an_older_release_file_turns_debug_hud_off_once() {
        let mut older = super::BrowserSettings::default();
        assert!(!older.dev_tools_settled);
        super::settle_dev_tools(&mut older, false, true);
        assert!(older.dev_tools_settled);
        assert_eq!(older.disabled_builtin_tools, vec!["debug-hud".to_string()]);

        older.disabled_builtin_tools.clear();
        let enabled = older.clone();
        super::settle_dev_tools(&mut older, true, true);
        assert_eq!(older, enabled);

        let mut current = enabled.clone();
        super::settle_dev_tools(&mut current, false, true);
        assert_eq!(current, enabled);
    }

    #[test]
    fn a_dev_build_leaves_debug_hud_on() {
        let mut older = super::BrowserSettings::default();
        super::settle_dev_tools(&mut older, false, false);
        assert!(older.dev_tools_settled);
        assert!(older.disabled_builtin_tools.is_empty());
        let again = older.clone();
        let mut older = older;
        super::settle_dev_tools(&mut older, false, false);
        assert_eq!(older, again);
    }


    #[test]
    fn toolbar_side_keeps_an_older_top_bar_and_migrates_retired_edges() {
        let top: super::BrowserSettings =
            serde_json::from_str(r#"{"verticalToolbar":false}"#).expect("settings parse");
        let top = top.normalize();
        assert_eq!(top.toolbar_side, "top");
        assert!(!top.vertical_toolbar);

        let bottom: super::BrowserSettings =
            serde_json::from_str(r#"{"toolbarSide":"bottom","verticalToolbar":true}"#)
                .expect("settings parse");
        let bottom = bottom.normalize();
        assert_eq!(bottom.toolbar_side, "top");
        assert!(!bottom.vertical_toolbar);

        let left: super::BrowserSettings =
            serde_json::from_str(r#"{"toolbarSide":"left","verticalToolbar":false}"#)
                .expect("settings parse");
        let left = left.normalize();
        assert_eq!(left.toolbar_side, "right");
        assert!(left.vertical_toolbar);
        assert_eq!(super::normalize_toolbar_side("sideways", true), "right");
    }

    #[test]
    fn bookmark_sizes_default_clamp_and_migrate_the_old_preset() {
        let older: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let older = older.normalize();
        assert_eq!(older.bookmarks_bar_text_size, 0.75);
        assert_eq!(older.bookmark_folder_padding, 0.75);
        assert_eq!(older.bookmarks_bar_menu_text_size, 0.875);
        assert_eq!(older.bookmarks_bar_menu_padding, 0.625);
        assert!(older.bookmarks_bar_folder_icons);
        assert_eq!(older.bookmarks_bar_align, "left");

        let center: super::BrowserSettings =
            serde_json::from_str(r#"{"bookmarksBarAlign":"center"}"#).expect("settings parse");
        assert_eq!(center.normalize().bookmarks_bar_align, "center");
        let unknown: super::BrowserSettings =
            serde_json::from_str(r#"{"bookmarksBarAlign":"justify"}"#).expect("settings parse");
        assert_eq!(unknown.normalize().bookmarks_bar_align, "left");

        let no_icons: super::BrowserSettings =
            serde_json::from_str(r#"{"bookmarksBarFolderIcons":false}"#).expect("settings parse");
        assert!(!no_icons.normalize().bookmarks_bar_folder_icons);

        let preset: super::BrowserSettings =
            serde_json::from_str(r#"{"bookmarkSize":"small"}"#).expect("settings parse");
        let preset = preset.normalize();
        assert_eq!(preset.bookmarks_bar_text_size, 0.6875);
        assert_eq!(preset.bookmark_folder_text_size, 0.8125);
        let saved = serde_json::to_string(&preset).expect("settings save");
        assert!(!saved.contains("bookmarkSize"));
        assert!(saved.contains("\"bookmarksBarTextSize\":0.6875"));

        let custom: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarkSize":"large","bookmarksBarTextSize":0.6,"bookmarksBarPadding":9,"bookmarkFolderTextSize":0.1}"#,
        )
        .expect("settings parse");
        let custom = custom.normalize();
        assert_eq!(custom.bookmarks_bar_text_size, 0.6);
        assert_eq!(custom.bookmarks_bar_padding, 1.5);
        assert_eq!(custom.bookmark_folder_text_size, 0.5);
    }

    #[test]
    fn bookmark_divider_styles_default_and_reject_unknown() {
        let older: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let older = older.normalize();
        assert_eq!(older.bookmarks_bar_divider_padding, 0.375);
        assert_eq!(older.bookmarks_bar_divider_thickness, 1.0);
        assert_eq!(older.bookmarks_bar_divider_length, 67.0);
        assert_eq!(older.bookmarks_bar_divider_line, "solid");
        assert_eq!(older.bookmarks_bar_divider_shape, "square");
        assert_eq!(older.bookmark_divider_padding, 0.375);
        assert_eq!(older.bookmark_divider_padding_top, Some(0.375));
        assert_eq!(older.bookmark_divider_padding_bottom, Some(0.375));
        assert_eq!(older.bookmark_divider_label_padding_top, Some(0.5));
        assert_eq!(older.bookmark_divider_label_padding_bottom, Some(0.5));

        let shared: super::BrowserSettings =
            serde_json::from_str(r#"{"bookmarkDividerPadding":1}"#).expect("settings parse");
        let shared = shared.normalize();
        assert_eq!(shared.bookmark_divider_padding_top, Some(1.0));
        assert_eq!(shared.bookmark_divider_padding_bottom, Some(1.0));
        assert_eq!(shared.bookmark_divider_label_padding_top, Some(0.5));

        let split: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarkDividerPadding":1,"bookmarkDividerPaddingTop":0.2,"bookmarkDividerPaddingBottom":0.8,"bookmarkDividerLabelPaddingTop":0.6,"bookmarkDividerLabelPaddingBottom":0.25}"#,
        )
        .expect("settings parse");
        let split = split.normalize();
        assert_eq!(split.bookmark_divider_padding_top, Some(0.2));
        assert_eq!(split.bookmark_divider_padding_bottom, Some(0.8));
        assert_eq!(split.bookmark_divider_label_padding_top, Some(0.6));
        assert_eq!(split.bookmark_divider_label_padding_bottom, Some(0.25));
        assert_eq!(older.bookmark_divider_inset, 0.75);
        assert_eq!(older.bookmark_divider_thickness, 1.0);
        assert_eq!(older.bookmark_divider_length, 100.0);
        assert_eq!(older.bookmark_divider_line, "solid");
        assert_eq!(older.bookmark_divider_shape, "square");

        let bad: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarksBarDividerLine":"wavy","bookmarksBarDividerShape":"star","bookmarkDividerLine":"double","bookmarkDividerShape":"pill","bookmarkDividerThickness":0,"bookmarksBarDividerLength":500,"bookmarkDividerInset":9}"#,
        )
        .expect("settings parse");
        let bad = bad.normalize();
        assert_eq!(bad.bookmarks_bar_divider_line, "solid");
        assert_eq!(bad.bookmarks_bar_divider_shape, "square");
        assert_eq!(bad.bookmark_divider_line, "double");
        assert_eq!(bad.bookmark_divider_shape, "pill");
        assert_eq!(bad.bookmark_divider_thickness, 1.0);
        assert_eq!(bad.bookmarks_bar_divider_length, 100.0);
        assert_eq!(bad.bookmark_divider_inset, 2.0);
    }

    #[test]
    fn tab_settings_out_of_range_fall_back() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"tabLayout":"diagonal","verticalTabsWidth":9000,"tabWidth":9000,"tabItemTextSize":9,"tabItemPadding":-1,"tabMenuTextSize":9,"tabMenuPadding":-1,"tabSleep":{"minutes":1,"neverSleepSites":["https://www.Mail.example.com/inbox","mail.example.com",""]}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.tab_layout, "horizontal");
        assert_eq!(loaded.vertical_tabs_width, 400);
        assert_eq!(loaded.tab_width, 480);
        assert_eq!(loaded.tab_item_text_size, 1.5);
        assert_eq!(loaded.tab_item_padding, 0.0);
        assert_eq!(loaded.tab_menu_text_size, 1.5);
        assert_eq!(loaded.tab_menu_padding, 0.0);
        assert_eq!(loaded.tab_item_height, 1.875);
        assert_eq!(loaded.tab_menu_height, 0.0);
        assert_eq!(loaded.tab_sleep.minutes, 5);
        assert_eq!(
            loaded.tab_sleep.never_sleep_sites,
            vec!["mail.example.com".to_string()]
        );
        assert!(
            loaded
                .tab_sleep
                .never_sleeps("https://inbox.mail.example.com/x")
        );
        assert!(!loaded.tab_sleep.never_sleeps("https://example.com/"));
    }

    #[test]
    fn older_settings_keep_the_current_chrome_sizes() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.tab_item_height, 1.875);
        assert_eq!(loaded.tab_icon_size, 1.0);
        assert_eq!(loaded.tab_menu_icon_size, 1.0);
        assert_eq!(loaded.tab_menu_height, 0.0);
        assert_eq!(loaded.tab_menu_width, 260);
        assert_eq!(loaded.bookmarks_bar_icon_size, 0.9);
        assert_eq!(loaded.bookmarks_bar_height, 1.5);
        assert_eq!(loaded.bookmark_folder_icon_size, 1.0);
        assert_eq!(loaded.bookmarks_bar_menu_width, 280);
        assert_eq!(loaded.bookmark_editor_text_size, 0.75);
        assert_eq!(loaded.bookmark_editor_padding, 0.5);
        assert_eq!(loaded.bookmark_editor_row_padding, 0.5);
        assert_eq!(loaded.bookmark_editor_icon_size, 1.0);
        assert_eq!(loaded.bookmark_editor_list_height, 24.0);
        assert_eq!(loaded.bookmark_editor_width, 400);
        assert!(loaded.bookmark_editor_last_place.is_none());
        assert_eq!(loaded.menu_text_size, 0.875);
        assert_eq!(loaded.menu_padding, 0.625);
        assert_eq!(loaded.menu_height, 2.25);
        assert_eq!(loaded.menu_icon_size, 1.0);
        assert_eq!(loaded.toolbar_height, 2.5);
        assert_eq!(loaded.toolbar_button_size, 2.0);
        assert_eq!(loaded.address_height, 2.0);
        assert_eq!(loaded.omnibox_row_height, 2.25);
        assert_eq!(loaded.downloads_panel_width, 380);
        assert_eq!(loaded.downloads_icon_size, 2.0);
        assert_eq!(loaded.history_panel_width, 380);
        assert_eq!(loaded.agent_panel_width, 380);
    }

    #[test]
    fn chrome_sizes_out_of_range_clamp() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"tabItemHeight":9,"tabIconSize":0,"tabMenuHeight":-1,"tabMenuWidth":10,"menuHeight":0,"downloadsPanelWidth":9000,"commandPaletteWidth":10,"omniboxUrlSize":4}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.tab_item_height, 4.0);
        assert_eq!(loaded.tab_icon_size, 0.5);
        assert_eq!(loaded.tab_menu_height, 0.0);
        assert_eq!(loaded.tab_menu_width, 160);
        assert_eq!(loaded.menu_height, 1.0);
        assert_eq!(loaded.downloads_panel_width, 720);
        assert_eq!(loaded.omnibox_url_size, 1.5);
    }

    #[test]
    fn bookmark_editor_last_place_is_kept_and_blank_values_clear() {
        let saved: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarkEditorLastPlace":{"parentId":"bar","bookmarkId":"b1a","index":3}}"#,
        )
        .expect("settings parse");
        let saved = saved.normalize();
        let place = saved.bookmark_editor_last_place.expect("last place");
        assert_eq!(place.parent_id, "bar");
        assert_eq!(place.bookmark_id, "b1a");
        assert_eq!(place.index, 3);

        let blank: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarkEditorLastPlace":{"parentId":"  ","bookmarkId":"b1a","index":2}}"#,
        )
        .expect("settings parse");
        assert!(blank.normalize().bookmark_editor_last_place.is_none());

        let folder: super::BrowserSettings = serde_json::from_str(
            r#"{"bookmarkEditorLastPlace":{"parentId":"f9","bookmarkId":"","index":0}}"#,
        )
        .expect("settings parse");
        let place = folder
            .normalize()
            .bookmark_editor_last_place
            .expect("folder place");
        assert_eq!(place.parent_id, "f9");
        assert!(place.bookmark_id.is_empty());
    }

    #[test]
    fn agent_panel_width_defaults_and_clamps() {
        let missing: super::BrowserSettings = serde_json::from_str("{}").expect("settings parse");
        assert_eq!(missing.normalize().agent_panel_width, 380);
        let narrow: super::BrowserSettings =
            serde_json::from_str(r#"{"agentPanelWidth":9}"#).expect("settings parse");
        assert_eq!(narrow.normalize().agent_panel_width, 280);
        let wide: super::BrowserSettings =
            serde_json::from_str(r#"{"agentPanelWidth":9000}"#).expect("settings parse");
        assert_eq!(wide.normalize().agent_panel_width, 8192);
    }

    #[test]
    fn agent_suggestions_default_when_missing_and_keep_a_saved_list() {
        let missing: super::BrowserSettings = serde_json::from_str("{}").expect("settings parse");
        assert_eq!(
            missing.normalize().agent_suggestions,
            vec!["Summarize this page and list the key facts".to_string()]
        );
        let long = "a".repeat(300);
        let saved: super::BrowserSettings = serde_json::from_str(&format!(
            r#"{{"agentSuggestions":["  Find the price  ","","Find the price","{long}"]}}"#
        ))
        .expect("settings parse");
        let saved = saved.normalize();
        assert_eq!(saved.agent_suggestions[0], "Find the price");
        assert_eq!(saved.agent_suggestions.len(), 2);
        assert_eq!(saved.agent_suggestions[1].chars().count(), 240);
        let empty: super::BrowserSettings =
            serde_json::from_str(r#"{"agentSuggestions":[]}"#).expect("settings parse");
        assert!(empty.normalize().agent_suggestions.is_empty());
    }

    #[test]
    fn ai_blocked_sites_default_when_missing_and_join_the_automation_blocklist() {
        let missing: super::BrowserSettings = serde_json::from_str("{}").expect("settings parse");
        assert!(missing.normalize().ai_blocked_sites.is_empty());
        let saved: super::BrowserSettings = serde_json::from_str(
            r#"{"aiBlockedSites":["https://www.Bank.com/login","not a host","bank.com"],"automation":{"blockedSites":["shop.example"]}}"#,
        )
        .expect("settings parse");
        let saved = saved.normalize();
        assert_eq!(saved.ai_blocked_sites, vec!["bank.com".to_string()]);
        assert!(saved.ai_blocked("https://accounts.bank.com/a"));
        assert!(!saved.ai_blocked("https://example.com"));
        let guard = saved.automation_with_blocks();
        assert!(guard.blocked_sites.iter().any(|site| site == "bank.com"));
        assert!(
            guard
                .blocked_sites
                .iter()
                .any(|site| site == "shop.example")
        );
    }

    #[test]
    fn style_import_copies_a_present_size_and_leaves_the_rest() {
        let mut current = super::BrowserSettings::default();
        current.theme = "nord".into();
        current.tab_icon_size = 1.5;
        let current = serde_json::to_value(current).expect("settings value");
        let source = serde_json::json!({
            "tabItemHeight": 2.5,
            "theme": "dracula",
            "tabItemTextSize": 9
        });
        let source = source.as_object().expect("source object");
        let merged = super::overlay_style_metrics(current, source).expect("overlay");
        assert_eq!(merged.theme, "nord");
        assert_eq!(merged.tab_item_height, 2.5);
        assert_eq!(merged.tab_icon_size, 1.5);
        assert_eq!(merged.tab_item_text_size, 1.5);
        assert_eq!(merged.tab_menu_width, 260);
    }

    #[test]
    fn a_synced_file_keeps_this_computers_folders_and_takes_the_theme() {
        let mut loaded = super::BrowserSettings::default();
        loaded.theme = "nord".into();
        loaded.download_dir = "D:\\theirs".into();
        loaded.sync_folder = "D:\\sync".into();
        loaded.sync_revision = 9;
        let mut previous = super::BrowserSettings::default();
        previous.theme = "zinc".into();
        previous.download_dir = "C:\\mine".into();
        previous.sync_folder = "C:\\sync".into();
        previous.sync_revision = 4;
        super::keep_this_computer(&mut loaded, &previous);
        assert_eq!(loaded.theme, "nord");
        assert_eq!(loaded.download_dir, "C:\\mine");
        assert_eq!(loaded.sync_folder, "C:\\sync");
        assert_eq!(loaded.sync_revision, 4);
    }

    #[test]
    fn paused_sites_are_cleaned_up() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"adblock":{"enabled":false,"allowedSites":[" WWW.Example.com ","example.com","","a b"]}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert!(!loaded.adblock.enabled);
        assert!(loaded.adblock.sponsored_disabled_sites.is_empty());
        assert!(loaded.adblock.element_rules.is_empty());
        assert_eq!(
            loaded.adblock.allowed_sites,
            vec!["example.com".to_string()]
        );
    }

    #[test]
    fn element_rules_preserve_exact_hosts_and_selector_case() {
        let settings: super::AdblockSettings = serde_json::from_str(
            r##"{"enabled":false,"elementRules":{" WWW.Example.com. ":[" #Ad ", "#Ad", "", 3],"example.com":[".banner"],"invalid":null}}"##,
        ).unwrap();
        let normalized = settings.normalize();
        assert!(!normalized.enabled);
        assert_eq!(normalized.element_rules.len(), 2);
        assert_eq!(normalized.element_rules["www.example.com"], ["#Ad"]);
        assert_eq!(normalized.element_rules["example.com"], [".banner"]);
        let saved = serde_json::to_string(&normalized).unwrap();
        let loaded: super::AdblockSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.normalize(), normalized);
    }

    #[test]
    fn sponsored_preferences_round_trip_independently_of_pauses() {
        let settings: super::BrowserSettings = serde_json::from_str(
            r#"{"adblock":{"allowedSites":["bestbuy.com"],"sponsoredDisabledSites":[" WWW.Amazon.com. ","shop.amazon.com","notamazon.com","other.com"]}}"#,
        ).unwrap();
        let normalized = settings.normalize().adblock;
        assert_eq!(normalized.sponsored_disabled_sites, ["amazon.com"]);
        assert_eq!(normalized.allowed_sites, ["bestbuy.com"]);
        let saved = serde_json::to_value(&normalized).unwrap();
        assert_eq!(saved["sponsoredDisabledSites"][0], "amazon.com");
        let loaded: super::AdblockSettings = serde_json::from_value(saved).unwrap();
        assert_eq!(loaded.normalize(), normalized);
    }

    #[test]
    fn an_empty_toolbar_order_keeps_the_default_sequence() {
        let available = ["page-controls", "page-capture", "ext-a"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        assert_eq!(super::toolbar_order(&[], &available), available);
    }

    #[test]
    fn a_saved_toolbar_order_drops_an_unpinned_id() {
        let available = ["page-controls".to_string(), "ad-blocker".to_string()];
        let saved = [
            "missing".to_string(),
            "ad-blocker".to_string(),
            "page-controls".to_string(),
        ];
        assert_eq!(
            super::toolbar_order(&saved, &available),
            vec!["ad-blocker".to_string(), "page-controls".to_string()]
        );
    }

    #[test]
    fn toolbar_pins_ignore_blank_and_duplicate_ids() {
        let mut settings = super::BrowserSettings::default();
        settings.hidden_toolbar_extensions = vec![
            " page-controls ".into(),
            "page-controls".into(),
            String::new(),
            "not an id".into(),
        ];
        assert_eq!(
            settings.normalize().hidden_toolbar_extensions,
            vec!["page-controls".to_string()]
        );
    }

    #[test]
    fn toolbar_placements_keep_a_pin_on_both_bars() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"toolbarPlacements":{" agent ":{"primary":true,"secondary":true},"page-controls":{"primary":true}," ":{"primary":true},"agent":{"ab":true}}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.toolbar_placements.len(), 2);
        assert!(loaded.toolbar_placements["agent"].primary);
        assert!(loaded.toolbar_placements["agent"].secondary);
        assert!(loaded.toolbar_placements["agent"].ab);
        assert!(loaded.toolbar_placements["page-controls"].primary);
        assert!(!loaded.toolbar_placements["page-controls"].secondary);
        assert!(!loaded.toolbar_placements["page-controls"].ab);
    }

    #[test]
    fn page_zoom_snaps_to_a_page_level() {
        assert_eq!(snap_page_zoom(100), 100);
        assert_eq!(snap_page_zoom(0), 25);
        assert_eq!(snap_page_zoom(130), 125);
        assert_eq!(snap_page_zoom(900), 300);
    }

    #[test]
    fn a_sync_file_path_becomes_its_folder() {
        assert_eq!(
            folder_from_stored(r"D:\share\ce-automator-sync.json"),
            r"D:\share"
        );
        assert_eq!(folder_from_stored(""), "");
    }

    #[test]
    fn an_existing_folder_stays_a_folder() {
        let dir = std::env::temp_dir();
        let stored = folder_from_stored(dir.to_string_lossy().as_ref());
        assert_eq!(stored, dir.to_string_lossy());
    }

    #[test]
    fn a_missing_file_handler_list_opens_pdfs_in_the_edge_viewer() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing"}"#).expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.file_handlers.len(), 1);
        assert_eq!(loaded.file_handlers[0].extension, "pdf");
        assert!(loaded.file_handlers[0].native);
        assert_eq!(loaded.file_handlers[0].url, "");
        assert_eq!(loaded.file_handlers[0].input_id, "");
        assert_eq!(loaded.file_handlers[0].profile, "");
        assert_eq!(
            loaded.clone().normalize().file_handlers,
            loaded.file_handlers
        );
    }

    #[test]
    fn an_old_pdf_editor_opens_in_the_edge_viewer() {
        let loaded: super::BrowserSettings = serde_json::from_str(&format!(
            r#"{{"fileHandlers":[{{"extension":"pdf","url":"{}","inputId":"{}"}}]}}"#,
            super::DEFAULT_PDF_EDITOR,
            super::DEFAULT_PDF_INPUT
        ))
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.file_handlers.len(), 1);
        assert!(loaded.file_handlers[0].native);
        assert_eq!(loaded.file_handlers[0].url, "");
        assert_eq!(loaded.file_handlers[0].input_id, "");
        assert_eq!(
            loaded.clone().normalize().file_handlers,
            loaded.file_handlers
        );
    }

    #[test]
    fn a_pdf_page_chosen_on_purpose_stays() {
        let loaded: super::BrowserSettings = serde_json::from_str(&format!(
            r#"{{"fileHandlers":[{{"extension":"pdf","url":"{}","inputId":"{}","native":false}}]}}"#,
            super::DEFAULT_PDF_EDITOR,
            super::DEFAULT_PDF_INPUT
        ))
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert!(!loaded.file_handlers[0].native);
        assert_eq!(loaded.file_handlers[0].url, super::DEFAULT_PDF_EDITOR);
        assert_eq!(loaded.file_handlers[0].input_id, super::DEFAULT_PDF_INPUT);
    }

    #[test]
    fn an_empty_file_handler_list_stays_empty() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"fileHandlers":[]}"#).expect("settings parse");
        assert!(loaded.normalize().file_handlers.is_empty());
    }

    #[test]
    fn a_bad_file_handler_is_dropped_and_the_first_extension_wins() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"fileHandlers":[
                {"extension":".PNG","url":"https://example.com/png","inputId":"drop zone"},
                {"extension":"png","url":"https://example.com/second","inputId":"other"},
                {"extension":"","url":"https://example.com/x","inputId":""},
                {"extension":"pdf","url":"not a url","inputId":"pdf-dropzone-input"}
            ]}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.file_handlers.len(), 1);
        assert_eq!(loaded.file_handlers[0].extension, "png");
        assert_eq!(loaded.file_handlers[0].url, "https://example.com/png");
        assert_eq!(loaded.file_handlers[0].input_id, "dropzone");
        assert_eq!(loaded.file_handlers[0].profile, "");
        assert!(!loaded.file_handlers[0].native);
    }

    #[test]
    fn a_file_handler_keeps_a_profile_id_and_drops_a_bad_one() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"fileHandlers":[
                {"extension":"pdf","url":"https://example.com/pdf","inputId":"pdf-dropzone-input","profile":"work-1"},
                {"extension":"png","url":"https://example.com/png","inputId":"","profile":"../nope"}
            ]}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.file_handlers[0].profile, "work-1");
        assert!(!loaded.file_handlers[0].native);
        assert_eq!(loaded.file_handlers[1].profile, "");
        assert!(!loaded.file_handlers[1].native);
    }

    #[test]
    fn a_file_from_before_the_new_tab_and_window_options_keeps_its_values() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"searchEngine":"bing","theme":"nord"}"#)
                .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.search_engine, "bing");
        assert_eq!(loaded.theme, "nord");
        assert_eq!(loaded.ui_font, "system");
        assert_eq!(loaded.agent_font, "atkinson");
        assert_eq!(loaded.tab_cycle_order, "strip");
        assert!(loaded.tab_switcher);
        assert_eq!(loaded.window_backdrop, "none");
        assert!(loaded.auto_update);
        assert_eq!(loaded.last_seen_version, "");
        assert_eq!(loaded.toast_position, "bottom-right");
    }

    #[test]
    fn a_missing_ui_font_stays_on_system_and_an_unknown_one_falls_back() {
        let missing: super::BrowserSettings =
            serde_json::from_str(r#"{"theme":"nord"}"#).expect("settings parse");
        let missing = missing.normalize();
        assert_eq!(missing.theme, "nord");
        assert_eq!(missing.ui_font, "system");
        let unknown: super::BrowserSettings =
            serde_json::from_str(r#"{"uiFont":"comic-sans"}"#).expect("settings parse");
        assert_eq!(unknown.normalize().ui_font, "system");
        let saved: super::BrowserSettings =
            serde_json::from_str(r#"{"uiFont":"inter"}"#).expect("settings parse");
        assert_eq!(saved.normalize().ui_font, "inter");
        let distinctive: super::BrowserSettings =
            serde_json::from_str(r#"{"uiFont":"fraunces"}"#).expect("settings parse");
        assert_eq!(distinctive.normalize().ui_font, "fraunces");
        let coding: super::BrowserSettings =
            serde_json::from_str(r#"{"uiFont":"martian-mono"}"#).expect("settings parse");
        assert_eq!(coding.normalize().ui_font, "martian-mono");
    }

    #[test]
    fn a_missing_agent_font_defaults_to_atkinson_and_an_unknown_one_falls_back() {
        let missing: super::BrowserSettings =
            serde_json::from_str(r#"{"theme":"nord"}"#).expect("settings parse");
        assert_eq!(missing.normalize().agent_font, "atkinson");
        let unknown: super::BrowserSettings =
            serde_json::from_str(r#"{"agentFont":"comic-sans"}"#).expect("settings parse");
        assert_eq!(unknown.normalize().agent_font, "atkinson");
        let saved: super::BrowserSettings =
            serde_json::from_str(r#"{"agentFont":"inter"}"#).expect("settings parse");
        assert_eq!(saved.normalize().agent_font, "inter");
    }

    #[test]
    fn toast_position_keeps_a_saved_corner_and_drops_an_unknown_one() {
        let saved: super::BrowserSettings =
            serde_json::from_str(r#"{"toastPosition":"top-left"}"#).expect("settings parse");
        assert_eq!(saved.normalize().toast_position, "top-left");
        let unknown: super::BrowserSettings =
            serde_json::from_str(r#"{"toastPosition":"middle"}"#).expect("settings parse");
        assert_eq!(unknown.normalize().toast_position, "bottom-right");
    }

    #[test]
    fn unknown_tab_order_and_backdrop_values_fall_back() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"tabCycleOrder":"random","windowBackdrop":"glass"}"#)
                .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.tab_cycle_order, "strip");
        assert_eq!(loaded.window_backdrop, "none");
        let current = super::BrowserSettings::default().normalize();
        assert_eq!(current.clone().normalize(), current);
    }

    #[test]
    fn gateway_and_local_are_the_only_active_ai_providers() {
        for old in ["openai", "claude", "custom"] {
            let mut settings = super::BrowserSettings::default();
            settings.ai_provider = old.into();
            settings.legacy_assistant_key = Some("example".into());
            assert_eq!(settings.take_legacy_ai_key().unwrap().0, old);
            assert_eq!(settings.normalize().ai_provider, "local");
        }
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"aiProvider":"vercel","aiProviders":{"vercel":{"endpoint":"https://example.org","model":"google/test"},"local":{"model":"mine"}}}"#,
        ).unwrap();
        let loaded = loaded.normalize();
        assert_eq!(loaded.ai_provider, "vercel");
        assert_eq!(loaded.ai_providers.vercel.endpoint, crate::ai::GATEWAY_ENDPOINT);
        assert_eq!(loaded.ai_providers.vercel.model, "google/test");
        assert!(loaded.disabled_gateway_models.is_empty());
        assert_eq!(loaded.ai_providers.local.model, "mine");
        assert_eq!(loaded.clone().normalize(), loaded);
    }

    #[test]
    fn a_plaintext_assistant_key_migrates_and_is_not_written_back() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"assistantEndpoint":"https://openrouter.ai/api/v1","assistantModel":"openai/gpt-4o-mini","assistantKey":"sk-secret-value","theme":"zinc"}"#,
        )
        .expect("settings parse");
        assert_eq!(
            loaded.legacy_assistant_key.as_deref(),
            Some("sk-secret-value")
        );
        let mut loaded = loaded.normalize();
        assert_eq!(loaded.ai_provider, "local");
        assert_eq!(
            loaded.ai_providers.custom.endpoint,
            "https://openrouter.ai/api/v1"
        );
        assert_eq!(loaded.ai_providers.custom.model, "openai/gpt-4o-mini");
        assert_eq!(
            loaded.ai_providers.local.endpoint,
            "http://127.0.0.1:11434/v1"
        );
        loaded.legacy_assistant_key = None;
        let saved = serde_json::to_string(&loaded).expect("settings json");
        assert!(!saved.contains("sk-secret-value"));
        assert!(!saved.contains("assistantKey"));
        assert!(!saved.contains("assistantEndpoint"));
        assert!(!saved.contains("assistantModel"));
        let again: super::BrowserSettings = serde_json::from_str(&saved).expect("round trip");
        let again = again.normalize();
        assert_eq!(again.ai_provider, "local");
        assert_eq!(
            again.ai_providers.custom.endpoint,
            loaded.ai_providers.custom.endpoint
        );
        assert!(again.legacy_assistant_key.is_none());
    }

    #[test]
    fn a_localhost_assistant_endpoint_becomes_the_local_provider() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"assistantEndpoint":"http://127.0.0.1:11434/v1","assistantModel":"llama3.2"}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.ai_provider, "local");
        assert_eq!(loaded.ai_providers.local.model, "llama3.2");
        assert_eq!(loaded.ai_providers.custom.endpoint, "");
    }

    #[test]
    fn an_older_ai_slot_without_thinking_still_loads() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"aiProvider":"openai","aiProviders":{"openai":{"endpoint":"https://api.openai.com/v1","model":"gpt-4o-mini","thinking":"max"}}}"#,
        )
        .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.ai_providers.openai.model, "gpt-4o-mini");
        assert_eq!(loaded.ai_providers.openai.thinking, "");
        assert_eq!(loaded.ai_providers.claude.thinking, "");
        let saved = serde_json::to_string(&loaded).expect("settings save");
        assert!(saved.contains("\"thinking\":\"\""));
    }

    #[test]
    fn an_unknown_provider_falls_back_to_local() {
        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"aiProvider":"retired"}"#).expect("settings parse");
        assert_eq!(loaded.normalize().ai_provider, "local");
    }

    #[test]
    fn ai_token_limits_default_when_missing_and_clamp() {
        let missing: super::BrowserSettings = serde_json::from_str("{}").expect("settings parse");
        let missing = missing.normalize();
        assert_eq!(missing.ai_max_input_tokens, 128_000);
        assert_eq!(missing.ai_max_output_tokens, 16_384);
        let previous: super::BrowserSettings =
            serde_json::from_str(r#"{"aiMaxInputTokens":32768,"aiMaxOutputTokens":4096}"#).unwrap();
        let previous = previous.normalize();
        assert_eq!(previous.ai_max_input_tokens, 32_768);
        assert_eq!(previous.ai_max_output_tokens, 4_096);


        let zero: super::BrowserSettings =
            serde_json::from_str(r#"{"aiMaxInputTokens":0,"aiMaxOutputTokens":0}"#)
                .expect("settings parse");
        let zero = zero.normalize();
        assert_eq!(zero.ai_max_input_tokens, super::AI_INPUT_TOKENS_DEFAULT);
        assert_eq!(zero.ai_max_output_tokens, super::AI_OUTPUT_TOKENS_DEFAULT);

        let loaded: super::BrowserSettings =
            serde_json::from_str(r#"{"aiMaxInputTokens":12,"aiMaxOutputTokens":9000000}"#)
                .expect("settings parse");
        let loaded = loaded.normalize();
        assert_eq!(loaded.ai_max_input_tokens, super::AI_INPUT_TOKENS_MIN);
        assert_eq!(loaded.ai_max_output_tokens, super::AI_OUTPUT_TOKENS_MAX);

        let custom: super::BrowserSettings =
            serde_json::from_str(r#"{"aiMaxInputTokens":8192,"aiMaxOutputTokens":1024}"#)
                .expect("settings parse");
        let custom = custom.normalize();
        assert_eq!(custom.ai_max_input_tokens, 8192);
        assert_eq!(custom.ai_max_output_tokens, 1024);
        let again = custom.clone().normalize();
        assert_eq!(again.ai_max_input_tokens, custom.ai_max_input_tokens);
        assert_eq!(again.ai_max_output_tokens, custom.ai_max_output_tokens);
    }

    #[test]
    fn builtin_toolbar_pins_are_recorded_for_this_profile() {
        let mut settings = super::BrowserSettings::default();
        settings.hidden_toolbar_extensions = vec!["page-controls".into()];
        settings.toolbar_order = vec!["agent".into()];
        settings.toolbar_placements.insert(
            "agent".into(),
            super::ToolbarPlacement {
                primary: true,
                secondary: true,
                ab: false,
            },
        );
        let seeds = [
            super::BuiltinToolbarSeed {
                id: "page-controls".into(),
                address: false,
            },
            super::BuiltinToolbarSeed {
                id: "network".into(),
                address: true,
            },
            super::BuiltinToolbarSeed {
                id: "agent".into(),
                address: false,
            },
            super::BuiltinToolbarSeed {
                id: " ".into(),
                address: true,
            },
        ];
        assert!(super::fill_builtin_toolbar(&mut settings, &seeds));
        assert_eq!(
            settings.toolbar_placements["page-controls"].clone(),
            super::ToolbarPlacement::default()
        );
        assert!(
            settings
                .hidden_toolbar_extensions
                .iter()
                .any(|id| id == "page-controls")
        );
        assert!(settings.toolbar_placements["network"].primary);
        assert!(!settings.toolbar_placements["network"].secondary);
        assert!(settings.toolbar_placements["agent"].primary);
        assert!(settings.toolbar_placements["agent"].secondary);
        assert_eq!(
            settings.toolbar_order,
            vec![
                "agent".to_string(),
                "page-controls".to_string(),
                "network".to_string()
            ]
        );
        assert!(!super::fill_builtin_toolbar(&mut settings, &seeds));
    }

    #[test]
    fn a_saved_pin_leaves_the_hidden_list() {
        let mut settings = super::BrowserSettings::default();
        settings.hidden_toolbar_extensions = vec!["network".into()];
        settings.toolbar_placements.insert(
            "network".into(),
            super::ToolbarPlacement {
                primary: true,
                secondary: false,
                ab: true,
            },
        );
        assert!(super::fill_builtin_toolbar(
            &mut settings,
            &[super::BuiltinToolbarSeed {
                id: "network".into(),
                address: false,
            }],
        ));
        assert!(settings.hidden_toolbar_extensions.is_empty());
        assert!(settings.toolbar_placements["network"].primary);
        assert!(settings.toolbar_placements["network"].ab);
        assert_eq!(settings.toolbar_order, vec!["network".to_string()]);
    }

    #[test]
    fn only_builtin_ids_survive_normalization() {
        let loaded: super::BrowserSettings = serde_json::from_str(
            r#"{"workspacesEnabled":true,"toolbarOrder":["agent","ext:x","shopping","agent","extract"],"disabledBuiltinTools":["print-pdf","network"],"toolbarPlacements":{"price":{"primary":true}}}"#,
        ).unwrap();
        let saved = loaded.normalize();
        assert_eq!(saved.toolbar_order, ["agent", "extract"]);
        assert_eq!(saved.disabled_builtin_tools, ["network"]);
        assert!(saved.toolbar_placements.is_empty());
        assert_eq!(super::BUILTIN_TOOLS.len(), 14);
    }

    #[test]
    fn automation_domain_profiles_uses_camel_case_and_defaults() {
        let mut auto = super::AutomationSettings::default();
        assert!(auto.domain_profiles.is_empty());
        auto.domain_profiles
            .insert("github.com".into(), "work".into());
        let json = serde_json::to_value(&auto).unwrap();
        assert_eq!(json["domainProfiles"]["github.com"], "work");
        let parsed: super::AutomationSettings = serde_json::from_value(json).unwrap();
        assert_eq!(
            parsed.domain_profiles.get("github.com").map(String::as_str),
            Some("work")
        );
        let legacy: super::AutomationSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.domain_profiles.is_empty());
    }
}
