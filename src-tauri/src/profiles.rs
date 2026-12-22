use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Variant::{VT_EMPTY, VT_LPWSTR};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, FOLDERID_UserPinned, IShellLinkW, KNOWN_FOLDER_FLAG, SHCNE_UPDATEITEM,
    SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, SetCurrentProcessExplicitAppUserModelID,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;
use windows::core::{GUID, HSTRING, Interface, PWSTR};

use crate::{files, paths};

pub const DEFAULT_ID: &str = "default";
pub const DEFAULT_FOLDER: &str = "Default";
/// Name and sync folder of the default profile before it was called Default.
const LEGACY_DEFAULT_NAME: &str = "ce-automator";

const APP_MODEL_FMT: u128 = 0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3;

static REQUESTED: Mutex<String> = Mutex::new(String::new());
static ACTIVE: OnceLock<String> = OnceLock::new();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attrs: *mut core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut core::ffi::c_void;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> *mut core::ffi::c_void;
    fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ProfileRecord {
    id: String,
    name: String,
    shortcut: String,
    /// `default`, a preset id, `custom`, or empty for the app icon.
    #[serde(default)]
    icon: String,
    /// File name of the generated `.ico` inside the profile folder.
    #[serde(default)]
    icon_file: String,
    /// Retired. Older profiles drew the name on the icon. Still read so those files load.
    #[serde(default, skip_serializing_if = "is_false")]
    icon_text: bool,
    /// Background color id. Empty keeps the icon's own color.
    #[serde(default)]
    icon_color: String,
    /// Directory name in the sync folder. Empty until the profile name is used.
    #[serde(default)]
    folder: String,
}

impl Default for ProfileRecord {
    fn default() -> Self {
        Self {
            id: DEFAULT_ID.into(),
            name: DEFAULT_FOLDER.into(),
            shortcut: String::new(),
            icon: String::new(),
            icon_file: String::new(),
            icon_text: false,
            icon_color: String::new(),
            folder: String::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ProfilesFile {
    profiles: Vec<ProfileRecord>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub current: bool,
    pub start_menu: bool,
    pub taskbar: bool,
    /// `default`, a preset id, or `custom`.
    pub icon_id: String,
    /// PNG data URL of the icon used for this profile.
    pub icon: String,
    /// Background color id. Empty keeps the icon's own color.
    pub icon_color: String,
    /// Guest is a temporary window. It is not stored with the other profiles.
    pub ephemeral: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileIconChoice {
    pub id: String,
    pub label: String,
    pub icon: String,
    /// Background colors apply. Browser marks keep their own colors.
    pub colorable: bool,
}

pub fn read_args() {
    let mut args = std::env::args().skip(1);
    let mut requested = String::new();
    while let Some(arg) = args.next() {
        if arg == "--guest" {
            crate::guest::request();
            continue;
        }
        if arg == "--profile" {
            if let Some(id) = args.next() {
                requested = id;
            }
        } else if let Some(id) = arg.strip_prefix("--profile=") {
            requested = id.to_string();
        }
    }
    if requested == crate::guest::ID {
        crate::guest::request();
        requested.clear();
    }
    *REQUESTED.lock().expect("profile args") = requested;
}

pub fn active_id() -> String {
    ACTIVE
        .get()
        .cloned()
        .unwrap_or_else(|| DEFAULT_ID.to_string())
}

pub fn init(app: &AppHandle) {
    if crate::guest::requested() {
        let _ = ACTIVE.set(crate::guest::ID.to_string());
        crate::guest::activate();
        // Take the lock before creating folders, so a second guest focuses this window
        // instead of deleting the session that is already open.
        if !hold_profile_mutex(crate::guest::ID) {
            focus_profile_window(crate::guest::ID);
            std::process::exit(0);
        }
        if let Err(error) = crate::guest::prepare() {
            eprintln!("guest: {error}");
            std::process::exit(1);
        }
        return;
    }
    crate::sync_conflicts::note(app, &registry_path(app));
    let file = {
        let _registry = registry_lock();
        let mut file = load(app);
        if ensure_default(&mut file) {
            let _ = save(app, &file);
        }
        file
    };
    let requested = REQUESTED.lock().expect("profile args").clone();
    let explicit =
        !requested.is_empty() && file.profiles.iter().any(|profile| profile.id == requested);
    let mut id = if explicit {
        requested
    } else {
        DEFAULT_ID.to_string()
    };
    if !explicit
        && let Some(routed) = crate::system::launch_profile(app)
        && file.profiles.iter().any(|profile| profile.id == routed)
    {
        id = routed;
    }
    let _ = ACTIVE.set(id.clone());
    if !hold_profile_mutex(&id) {
        crate::system::write_handoff(app, &id);
        focus_profile_window(&id);
        std::process::exit(0);
    }
}

pub fn window_title(app: &AppHandle) -> String {
    dev_window_title(profile_window_title(app))
}

fn profile_window_title(app: &AppHandle) -> String {
    let id = active_id();
    if id == crate::guest::ID {
        return "Guest — ce-automator".into();
    }
    if id == DEFAULT_ID {
        return "ce-automator".into();
    }
    load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .map(|profile| format!("{} — ce-automator", profile.name))
        .unwrap_or_else(|| "ce-automator".into())
}

/// Debug windows carry `(dev)` so they are not the installed app's window.
pub fn dev_window_title(title: impl AsRef<str>) -> String {
    let title = title.as_ref();
    if cfg!(all(windows, debug_assertions)) && !title.ends_with(" (dev)") {
        format!("{title} (dev)")
    } else {
        title.to_string()
    }
}

pub fn set_process_identity() -> Result<(), String> {
    com_init();
    let model = HSTRING::from(runtime_model_id(&active_id()));
    unsafe { SetCurrentProcessExplicitAppUserModelID(&model) }.map_err(win_err)
}

pub fn mark_window(window: &tauri::Window) -> Result<(), String> {
    let id = active_id();
    mark_model(
        window,
        &runtime_model_id(&id),
        &relaunch_command(&id),
        &relaunch_name(window.app_handle(), &id),
        &relaunch_icon(window.app_handle(), &id),
    )
}

/// Windows ignores the relaunch command unless the display name is set with it.
pub fn mark_model(
    window: &tauri::Window,
    model: &str,
    relaunch: &str,
    name: &str,
    icon: &str,
) -> Result<(), String> {
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    com_init();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).map_err(win_err)?;
        set_text(&store, app_model_key(5), model)?;
        set_text(&store, app_model_key(2), relaunch)?;
        set_text(&store, app_model_key(4), name)?;
        if !icon.is_empty() {
            set_text(&store, app_model_key(3), icon)?;
        }
        store.Commit().map_err(win_err)?;
    }
    Ok(())
}

pub fn list(app: &AppHandle) -> Vec<ProfileInfo> {
    let guest = ProfileInfo {
        id: crate::guest::ID.into(),
        name: "Guest".into(),
        current: crate::guest::active(),
        start_menu: false,
        taskbar: false,
        icon_id: crate::guest::ID.into(),
        icon: String::new(),
        icon_color: String::new(),
        ephemeral: true,
    };
    if guest.current {
        return vec![guest];
    }
    let current = active_id();
    let pinned = taskbar_ids();
    let mut profiles: Vec<ProfileInfo> = load(app)
        .profiles
        .into_iter()
        .map(|profile| {
            let (icon_id, icon) = profile_icon(app, &profile);
            ProfileInfo {
                taskbar: pinned.iter().any(|pinned_id| pinned_id == &profile.id),
                current: profile.id == current,
                start_menu: Path::new(&profile.shortcut).is_file(),
                icon_id,
                icon,
                icon_color: profile.icon_color,
                id: profile.id,
                name: profile.name,
                ephemeral: false,
            }
        })
        .collect();
    profiles.push(guest);
    profiles
}

pub fn icon_choices() -> Vec<ProfileIconChoice> {
    map_icon_choices(crate::profile_icons::choices())
}

pub fn icon_color_choices() -> Vec<ProfileIconChoice> {
    map_icon_choices(crate::profile_icons::color_choices())
}

fn map_icon_choices(choices: Vec<crate::profile_icons::IconChoice>) -> Vec<ProfileIconChoice> {
    choices
        .into_iter()
        .map(|choice| ProfileIconChoice {
            id: choice.id.to_string(),
            label: choice.label.to_string(),
            icon: choice.preview,
            colorable: choice.colorable,
        })
        .collect()
}

pub fn set_icon(
    app: &AppHandle,
    id: &str,
    icon_id: &str,
    path: Option<&str>,
) -> Result<Vec<ProfileInfo>, String> {
    let _registry = registry_lock();
    let mut file = load(app);
    let Some(index) = file.profiles.iter().position(|profile| profile.id == id) else {
        return Err("That profile no longer exists.".into());
    };
    let dir = paths::profile_data_dir(app, id);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    if icon_id == "custom" {
        let source = path
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("Choose an image file.")?;
        let image = crate::profile_icons::from_file(Path::new(source))?;
        store_base(&dir, &image)?;
        file.profiles[index].icon = "custom".into();
    } else if icon_id == "default" || icon_id.is_empty() {
        let _ = fs::remove_file(dir.join(ICON_BASE));
        file.profiles[index].icon.clear();
    } else if crate::profile_icons::is_glyph(icon_id) {
        let _ = fs::remove_file(dir.join(ICON_BASE));
        file.profiles[index].icon = icon_id.to_string();
    } else {
        return Err("That icon is not available.".into());
    }
    rebuild_icon(&mut file.profiles[index], &dir)?;
    save(app, &file)?;
    refresh_shell_icons(app, &file.profiles[index])?;
    Ok(list(app))
}

pub fn set_icon_color(
    app: &AppHandle,
    id: &str,
    color_id: &str,
) -> Result<Vec<ProfileInfo>, String> {
    if !color_id.is_empty() && color_id != "default" && !crate::profile_icons::is_color(color_id) {
        return Err("That color is not available.".into());
    }
    let _registry = registry_lock();
    let mut file = load(app);
    let Some(index) = file.profiles.iter().position(|profile| profile.id == id) else {
        return Err("That profile no longer exists.".into());
    };
    if file.profiles[index].icon == "custom" {
        return Err("An uploaded image keeps its own background.".into());
    }
    if !crate::profile_icons::is_tinted(&file.profiles[index].icon) {
        return Err("That icon keeps its own colors.".into());
    }
    file.profiles[index].icon_color = if color_id == "default" {
        String::new()
    } else {
        color_id.to_string()
    };
    let dir = paths::profile_data_dir(app, id);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    rebuild_icon(&mut file.profiles[index], &dir)?;
    save(app, &file)?;
    refresh_shell_icons(app, &file.profiles[index])?;
    Ok(list(app))
}

const ICON_BASE: &str = "window-icon-base.png";

fn rebuild_icon(profile: &mut ProfileRecord, dir: &Path) -> Result<(), String> {
    match composed_icon(profile, dir)? {
        None => {
            clear_icon_files(dir, &profile.icon_file);
            profile.icon_file.clear();
        }
        Some(image) => {
            profile.icon_file = store_icon(dir, &profile.icon_file, &image)?;
        }
    }
    Ok(())
}

fn composed_icon(profile: &ProfileRecord, dir: &Path) -> Result<Option<image::RgbaImage>, String> {
    if profile.icon == "custom" {
        return Ok(Some(base_image(profile, dir)?));
    }
    let icon_id = if profile.icon.is_empty() {
        "default"
    } else {
        profile.icon.as_str()
    };
    let image = crate::profile_icons::render_icon(icon_id, &profile.icon_color)?;
    if (profile.icon.is_empty() || profile.icon == "default")
        && !crate::profile_icons::is_color(&profile.icon_color)
    {
        return Ok(None);
    }
    Ok(Some(image))
}

fn base_image(profile: &ProfileRecord, dir: &Path) -> Result<image::RgbaImage, String> {
    if profile.icon == "custom" {
        let base = dir.join(ICON_BASE);
        let path = if base.is_file() {
            base
        } else {
            let displayed = dir.join("window-icon.png");
            if displayed.is_file() {
                let bytes = fs::read(&displayed).map_err(|error| error.to_string())?;
                fs::write(dir.join(ICON_BASE), &bytes).map_err(|error| error.to_string())?;
            }
            dir.join(ICON_BASE)
        };
        return crate::profile_icons::read_png(&path);
    }
    let id = if profile.icon.is_empty() {
        "default"
    } else {
        profile.icon.as_str()
    };
    crate::profile_icons::render_icon(id, &profile.icon_color)
}

fn store_base(dir: &Path, image: &image::RgbaImage) -> Result<(), String> {
    let png = crate::profile_icons::encode_png(image)?;
    fs::write(dir.join(ICON_BASE), png).map_err(|error| error.to_string())
}

fn store_icon(dir: &Path, previous: &str, image: &image::RgbaImage) -> Result<String, String> {
    let png = crate::profile_icons::encode_png(image)?;
    let ico = crate::profile_icons::encode_ico(image)?;
    let ico_name = format!("window-icon-{}.ico", icon_stamp());
    let ico_path = dir.join(&ico_name);
    fs::write(&ico_path, ico).map_err(|error| error.to_string())?;
    if let Err(error) = fs::write(dir.join("window-icon.png"), png) {
        let _ = fs::remove_file(&ico_path);
        return Err(error.to_string());
    }
    if is_owned_icon_name(previous) && previous != ico_name {
        let _ = fs::remove_file(dir.join(previous));
    }
    Ok(ico_name)
}

pub fn pin_taskbar(app: &AppHandle, id: &str) -> Result<Vec<ProfileInfo>, String> {
    let _registry = registry_lock();
    let mut file = load(app);
    let Some(index) = file.profiles.iter().position(|profile| profile.id == id) else {
        return Err("That profile no longer exists.".into());
    };
    if !Path::new(&file.profiles[index].shortcut).is_file() {
        let icon = owned_icon(
            app,
            &file.profiles[index].id,
            &file.profiles[index].icon_file,
        );
        let path = install_shortcut(
            &file.profiles[index].id,
            &file.profiles[index].name,
            icon.as_deref(),
        )?;
        file.profiles[index].shortcut = path.to_string_lossy().into_owned();
        save(app, &file)?;
    } else {
        refresh_shell_icons(app, &file.profiles[index])?;
    }
    let shortcut =
        shortcut_path(&file.profiles[index]).ok_or("The Start menu item could not be created.")?;
    let dir = known_folder(&FOLDERID_UserPinned)
        .map(|path| path.join("TaskBar"))
        .map_err(|_| "The taskbar folder is unavailable.".to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    // The taskbar opens its pin through one of these files, so an existing one is never replaced.
    if !matching_shortcuts(&dir, id).is_empty() {
        return Ok(list(app));
    }
    let name = shortcut
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The Start menu item could not be created.")?;
    let dest = files::unique_path(&dir, name);
    fs::copy(&shortcut, &dest).map_err(|error| format!("Could not pin that profile ({error})."))?;
    notify_item(&dest);
    if taskbar_ids().iter().all(|pinned| pinned != id) {
        return Err("Windows did not add the taskbar button. Right-click this window's taskbar button and choose Pin to taskbar.".into());
    }
    Ok(list(app))
}

pub fn unpin_taskbar(app: &AppHandle, id: &str) -> Result<Vec<ProfileInfo>, String> {
    if !load(app).profiles.iter().any(|profile| profile.id == id) {
        return Err("That profile no longer exists.".into());
    }
    let Some(dir) = taskbar_dir() else {
        return Ok(list(app));
    };
    for path in matching_shortcuts(&dir, id) {
        fs::remove_file(&path)
            .map_err(|error| format!("The taskbar button is still pinned ({error})."))?;
        notify_item(&path);
    }
    Ok(list(app))
}

pub fn apply_window_icon(app: &AppHandle, window: &tauri::Window) {
    let bytes = crate::profile_icons::taskbar_png(&window_icon_bytes(app));
    let icon = tauri::image::Image::from_bytes(&bytes)
        .or_else(|_| tauri::image::Image::from_bytes(crate::profile_icons::default_png()));
    match icon {
        Ok(icon) => {
            if let Err(error) = window.set_icon(icon) {
                eprintln!("window icon: {error}");
            }
        }
        Err(error) => eprintln!("window icon: {error}"),
    }
    if let Err(error) = mark_window(window) {
        eprintln!("profile identity: {error}");
    }
}

pub fn create(app: &AppHandle, name: &str) -> Result<Vec<ProfileInfo>, String> {
    let id = create_closed(app, name)?;
    let _ = open(&id);
    Ok(list(app))
}

/// Creates the profile folder, its open shortcut, and the Start menu item without opening a window.
pub fn create_closed(app: &AppHandle, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A profile needs a name.".into());
    }
    if name.chars().count() > 64 {
        return Err("That profile name is too long.".into());
    }
    let _registry = registry_lock();
    let mut file = load(app);
    let id = unique_id(&file, name);
    let folder = unique_directory_name(name, &id, &taken_folders(&file));
    let data_dir = paths::data_root(app).join(&folder);
    fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
    fs::create_dir_all(paths::profile_webview_dir(app, &id)).map_err(|error| error.to_string())?;
    let shortcut = match install_shortcut(&id, name, None) {
        Ok(path) => path,
        Err(error) => {
            let _ = fs::remove_dir_all(&data_dir);
            let _ = fs::remove_dir_all(paths::profile_webview_dir(app, &id));
            return Err(error);
        }
    };
    if let Err(error) = install_profile_link(&data_dir, &id, name, None) {
        let _ = fs::remove_dir_all(&data_dir);
        let _ = fs::remove_dir_all(paths::profile_webview_dir(app, &id));
        let _ = fs::remove_file(&shortcut);
        return Err(error);
    }
    file.profiles.push(ProfileRecord {
        id: id.clone(),
        name: name.to_string(),
        shortcut: shortcut.to_string_lossy().into_owned(),
        folder,
        ..ProfileRecord::default()
    });
    if let Err(error) = save(app, &file) {
        let _ = fs::remove_dir_all(&data_dir);
        let _ = fs::remove_dir_all(paths::profile_webview_dir(app, &id));
        let _ = fs::remove_file(&shortcut);
        return Err(error);
    }
    Ok(id)
}

/// One switch in the copy dialog. Ids match `ProfileCopyPart` in `types/browser.ts`.
struct PartSpec {
    id: &'static str,
    files: &'static [&'static str],
    dirs: &'static [&'static str],
    settings: &'static [&'static str],
    /// `(new key, old key)`. The old key fills the new one when the file still uses it.
    aliases: &'static [(&'static str, &'static str)],
    /// Retired keys copied through so the next load can map them.
    extra: &'static [&'static str],
    cookies: bool,
    logins: bool,
    site_data: bool,
    icon: bool,
    secrets: bool,
}

const fn bare(id: &'static str) -> PartSpec {
    PartSpec {
        id,
        files: &[],
        dirs: &[],
        settings: &[],
        aliases: &[],
        extra: &[],
        cookies: false,
        logins: false,
        site_data: false,
        icon: false,
        secrets: false,
    }
}

const COPY_PARTS: &[PartSpec] = &[
    PartSpec {
        files: &["keywords.json"],
        settings: &["searchEngine", "customSearchUrl"],
        aliases: &[("searchEngine", "searchProvider")],
        ..bare("search")
    },
    PartSpec {
        files: &["history.json", "history-text.json"],
        ..bare("history")
    },
    PartSpec {
        files: &["styles.css"],
        settings: &[
            "theme",
            "colorMode",
            "uiFont",
            "uiZoom",
            "pageZoom",
            "siteAccent",
            "windowBackdrop",
            "toastPosition",
            "showStatusBar",
            "statusStats",
            "verticalToolbar",
            "toolbarSide",
            "verticalToolbarLabels",
            "showToolsToolbar",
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
        ],
        ..bare("appearance")
    },
    PartSpec {
        files: &["downloads.json"],
        settings: &[
            "downloadDir",
            "askWhereToSave",
            "accelerateDownloads",
            "downloadNameTemplate",
        ],
        ..bare("downloads")
    },
    PartSpec {
        files: &["bookmarks.json"],
        settings: &[
            "showBookmarksBar",
            "bookmarksBarFolderIcons",
            "bookmarksBarAlign",
            "bookmarksBarTextSize",
            "bookmarksBarPadding",
            "bookmarkFolderTextSize",
            "bookmarkFolderPadding",
            "bookmarksBarMenuTextSize",
            "bookmarksBarMenuPadding",
            "bookmarksBarIconSize",
            "bookmarksBarHeight",
            "bookmarkFolderIconSize",
            "bookmarksBarMenuIconSize",
            "bookmarksBarMenuWidth",
            "bookmarkEditorTextSize",
            "bookmarkEditorPadding",
            "bookmarkEditorRowPadding",
            "bookmarkEditorIconSize",
            "bookmarkEditorListHeight",
            "bookmarkEditorWidth",
            "bookmarkEditorLastPlace",
        ],
        extra: &["bookmarkSize"],
        ..bare("bookmarks")
    },
    PartSpec {
        cookies: true,
        ..bare("cookies")
    },
    PartSpec {
        logins: true,
        ..bare("logins")
    },
    PartSpec {
        site_data: true,
        ..bare("siteData")
    },
    PartSpec {
        settings: &[
            "tabLayout",
            "verticalTabsCollapsed",
            "verticalTabsWidth",
            "muteBackgroundTabs",
            "peekOnShiftClick",
            "tabSleep",
            "tabCycleOrder",
            "tabSwitcher",
            "tabHoverPreview",
            "tabConsoleErrors",
            "pinTabBorder",
            "tabWidth",
            "tabItemTextSize",
            "tabItemPadding",
            "tabItemHeight",
            "tabIconSize",
            "tabMenuTextSize",
            "tabMenuPadding",
            "tabMenuIconSize",
            "tabMenuHeight",
            "tabMenuWidth",
        ],
        ..bare("tabs")
    },
    PartSpec {
        settings: &["homePage", "startup", "pinnedTabs"],
        ..bare("startup")
    },
    PartSpec {
        files: &["session.json"],
        ..bare("openTabs")
    },
    PartSpec {
        files: &["permissions.json", "site-controls.json", "containers.json"],
        settings: &[
            "stripTracking",
            "fingerprintShield",
            "httpsOnly",
            "httpsExceptions",
            "indexPageText",
        ],
        ..bare("privacy")
    },
    PartSpec {
        settings: &["adblock"],
        ..bare("adblock")
    },
    PartSpec {
        settings: &[
            "aiProvider",
            "aiProviders",
            "agentSuggestions",
            "aiMaxInputTokens",
            "aiMaxOutputTokens",
        ],
        extra: &["assistantEndpoint", "assistantModel", "assistantKey"],
        secrets: true,
        ..bare("ai")
    },
    PartSpec {
        settings: &["summonHotkey", "batterySaver", "autoUpdate", "fileHandlers"],
        ..bare("system")
    },
    PartSpec {
        files: &["shortcuts.json"],
        ..bare("shortcuts")
    },
    PartSpec {
        files: &["automations.json"],
        dirs: &["datasets"],
        settings: &["automation", "agentPanelWidth", "agentPanelEdge"],
        ..bare("automation")
    },
    PartSpec {
        files: &["window.json"],
        ..bare("window")
    },
    PartSpec {
        files: &["window-icon.png", "window-icon-base.png"],
        icon: true,
        ..bare("icon")
    },
];

fn selected_parts(ids: &[String]) -> Result<Vec<&'static PartSpec>, String> {
    if ids.is_empty() {
        return Err("Choose at least one thing to copy.".into());
    }
    let mut chosen = Vec::new();
    for id in ids {
        let Some(spec) = COPY_PARTS.iter().find(|part| part.id == id) else {
            return Err(format!("{id} can't be copied."));
        };
        if chosen.iter().any(|part: &&PartSpec| part.id == spec.id) {
            continue;
        }
        chosen.push(spec);
    }
    Ok(chosen)
}

/// Creates a profile named `name` and fills it from `id`. The new window stays closed.
pub fn copy(
    app: &AppHandle,
    id: &str,
    name: &str,
    parts: &[String],
) -> Result<Vec<ProfileInfo>, String> {
    let chosen = selected_parts(parts)?;
    let cookies = chosen.iter().any(|part| part.cookies);
    let logins = chosen.iter().any(|part| part.logins);
    let site_data = chosen.iter().any(|part| part.site_data);
    let source = load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or("That profile no longer exists.")?;
    if (cookies || logins || site_data) && profile_is_open(id) {
        return Err(
            "Close that profile before copying its cookies, site data, or saved logins.".into(),
        );
    }
    let new_id = create_closed(app, name)?;
    let copied = (|| {
        copy_part_files(
            &paths::profile_data_dir(app, id),
            &paths::profile_data_dir(app, &new_id),
            &chosen,
        )?;
        if chosen.iter().any(|part| part.icon) {
            apply_copied_icon(app, &source, &new_id)?;
        }
        if cookies || logins || site_data {
            copy_webview_selection(
                &paths::profile_webview_dir(app, id),
                &paths::profile_webview_dir(app, &new_id),
                cookies,
                logins,
                site_data,
            )?;
        }
        if chosen.iter().any(|part| part.secrets) {
            crate::secrets::copy_keys(app, id, &new_id)?;
        }
        Ok(())
    })();
    if let Err(error) = copied {
        if let Err(cleanup) = delete(app, &new_id) {
            return Err(format!(
                "{error} The new profile could not be removed ({cleanup})."
            ));
        }
        return Err(error);
    }
    Ok(list(app))
}

/// Copies the selected files, folders, and settings keys. The sync folder stays on this computer.
fn copy_part_files(from: &Path, to: &Path, parts: &[&PartSpec]) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| error.to_string())?;
    write_settings_slice(from, to, parts)?;
    for part in parts {
        for name in part.files {
            let source = from.join(name);
            if source.is_file() {
                copy_file(&source, &to.join(name))?;
            }
        }
        for name in part.dirs {
            let source = from.join(name);
            if source.is_dir() {
                files::copy_dir(&source, &to.join(name))?;
            }
        }
        if part.icon {
            copy_icon_files(from, to)?;
        }
    }
    Ok(())
}

fn write_settings_slice(from: &Path, to: &Path, parts: &[&PartSpec]) -> Result<(), String> {
    let mut keys = Vec::new();
    let mut extras = Vec::new();
    let mut aliases = Vec::new();
    for part in parts {
        for key in part.settings {
            if !keys.contains(key) {
                keys.push(*key);
            }
        }
        for key in part.extra {
            if !extras.contains(key) {
                extras.push(*key);
            }
        }
        for alias in part.aliases {
            if !aliases.contains(alias) {
                aliases.push(*alias);
            }
        }
    }
    if keys.is_empty() && extras.is_empty() {
        return Ok(());
    }
    let source = read_settings_object(&from.join("settings.json"))?;
    let mut dest_obj = serde_json::Map::new();
    for key in keys {
        if let Some(value) = source.get(key).cloned().or_else(|| {
            aliases
                .iter()
                .find(|(name, _)| *name == key)
                .and_then(|(_, alias)| source.get(*alias).cloned())
        }) {
            dest_obj.insert(key.to_string(), value);
        }
    }
    for key in extras {
        if let Some(value) = source.get(key) {
            dest_obj.insert(key.to_string(), value.clone());
        }
    }
    for key in [
        "syncFolder",
        "syncFile",
        "syncRevision",
        "syncBookmarksRevision",
        "syncSettingsRevision",
        "syncHistoryRevision",
        "lastSeenVersion",
    ] {
        dest_obj.remove(key);
    }
    files::write_json(&to.join("settings.json"), &dest_obj)
}

fn read_settings_object(path: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    if !path.is_file() {
        return Ok(serde_json::Map::new());
    }
    let text = fs::read_to_string(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| "That profile's settings could not be read.".to_string())?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| "That profile's settings could not be read.".into())
}

/// Copies cookie, login, or site-data files out of a WebView2 folder. Cache stays behind.
/// `Local State` comes along so the copied files can still be decrypted.
fn copy_webview_selection(
    from: &Path,
    to: &Path,
    cookies: bool,
    logins: bool,
    site_data: bool,
) -> Result<(), String> {
    if !from.is_dir() || !(cookies || logins || site_data) {
        return Ok(());
    }
    copy_webview_tree(from, to, from, cookies, logins, site_data)
}

fn copy_webview_tree(
    root_from: &Path,
    root_to: &Path,
    dir: &Path,
    cookies: bool,
    logins: bool,
    site_data: bool,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|error| format!("Could not read {}: {error}", dir.display()))?;
    for entry in entries.flatten() {
        let source = entry.path();
        let name = entry.file_name();
        let text = name.to_string_lossy();
        let relative = source.strip_prefix(root_from).unwrap_or(&source);
        let target = root_to.join(relative);
        if source.is_dir() {
            if site_data && site_data_dir(&text) {
                files::copy_dir(&source, &target)?;
            } else {
                copy_webview_tree(root_from, root_to, &source, cookies, logins, site_data)?;
            }
        } else if webview_file(&text, cookies, logins, site_data) {
            copy_file(&source, &target)?;
        }
    }
    Ok(())
}

fn site_data_dir(name: &str) -> bool {
    matches!(
        name,
        "Local Storage" | "IndexedDB" | "Session Storage" | "Service Worker" | "File System"
    )
}

fn webview_file(name: &str, cookies: bool, logins: bool, site_data: bool) -> bool {
    if (cookies || logins || site_data) && name.eq_ignore_ascii_case("Local State") {
        return true;
    }
    if cookies
        && (name.eq_ignore_ascii_case("Cookies") || name.eq_ignore_ascii_case("Cookies-journal"))
    {
        return true;
    }
    if logins
        && (name.eq_ignore_ascii_case("Login Data")
            || name.eq_ignore_ascii_case("Login Data-journal")
            || name.eq_ignore_ascii_case("Login Data For Account")
            || name.eq_ignore_ascii_case("Login Data For Account-journal"))
    {
        return true;
    }
    if site_data
        && (name.eq_ignore_ascii_case("Web Data") || name.eq_ignore_ascii_case("Web Data-journal"))
    {
        return true;
    }
    false
}

fn apply_copied_icon(app: &AppHandle, source: &ProfileRecord, new_id: &str) -> Result<(), String> {
    if source.icon.is_empty() && source.icon_file.is_empty() && source.icon_color.is_empty() {
        return Ok(());
    }
    let _registry = registry_lock();
    let mut file = load(app);
    let record = file
        .profiles
        .iter_mut()
        .find(|profile| profile.id == new_id)
        .ok_or("That profile no longer exists.")?;
    record.icon.clone_from(&source.icon);
    record.icon_file.clone_from(&source.icon_file);
    record.icon_color.clone_from(&source.icon_color);
    let updated = record.clone();
    save(app, &file)?;
    refresh_shell_icons(app, &updated)
}

fn copy_icon_files(from: &Path, to: &Path) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(from) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with("window-icon") && text.ends_with(".ico") {
            copy_file(&entry.path(), &to.join(name))?;
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::copy(from, to).map_err(|error| format!("Could not copy {}: {error}", from.display()))?;
    Ok(())
}

/// Writes a shortcut that opens `id` to `path`.
pub fn save_shortcut(app: &AppHandle, id: &str, path: &Path) -> Result<(), String> {
    let profile = load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or("That profile no longer exists.")?;
    let mut path = path.to_path_buf();
    if path.as_os_str().is_empty() {
        return Err("Choose where to save the shortcut.".into());
    }
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("lnk"))
    {
        path.set_extension("lnk");
    }
    let icon = owned_icon(app, &profile.id, &profile.icon_file);
    write_shell_link(
        &path,
        &profile_arguments(&profile.id),
        &profile.name,
        icon.as_deref(),
        &app_model_id(&profile.id),
    )?;
    notify_item(&path);
    Ok(())
}

pub fn install_shortcut_for(app: &AppHandle, id: &str) -> Result<Vec<ProfileInfo>, String> {
    let _registry = registry_lock();
    let mut file = load(app);
    let profile = file
        .profiles
        .iter_mut()
        .find(|profile| profile.id == id)
        .ok_or("That profile no longer exists.")?;
    if Path::new(&profile.shortcut).is_file() {
        return Ok(list(app));
    }
    let icon = owned_icon(app, &profile.id, &profile.icon_file);
    let path = install_shortcut(&profile.id, &profile.name, icon.as_deref())?;
    profile.shortcut = path.to_string_lossy().into_owned();
    save(app, &file)?;
    Ok(list(app))
}

pub fn open(id: &str) -> Result<(), String> {
    launch(id, &[])
}

/// Starts `id` and passes `extra` after `--profile`, such as a file path.
pub fn launch(id: &str, extra: &[String]) -> Result<(), String> {
    if id == crate::guest::ID {
        return crate::guest::launch();
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = Command::new(exe);
    command.arg("--profile").arg(id);
    for arg in extra {
        command.arg(arg);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not open that profile: {error}"))?;
    Ok(())
}

pub fn delete(app: &AppHandle, id: &str) -> Result<Vec<ProfileInfo>, String> {
    if id == crate::guest::ID {
        return Err("Guest is discarded when its window closes.".into());
    }
    if id == DEFAULT_ID {
        return Err("The first profile stays on this computer.".into());
    }
    if !safe_profile_id(id) {
        return Err("That profile no longer exists.".into());
    }
    if id == active_id() || profile_is_open(id) {
        return Err("Close that profile before removing it.".into());
    }
    let _registry = registry_lock();
    let mut file = load(app);
    let Some(index) = file.profiles.iter().position(|profile| profile.id == id) else {
        return Err("That profile no longer exists.".into());
    };
    let profile = file.profiles[index].clone();
    // The profile stays in the list until its own files are gone, so a locked folder can be retried.
    crate::desk_drive::credentials::delete_profile(id)?;
    purge_profile_storage(
        &paths::data_root(app),
        &paths::profile_data_dir(app, id),
        &paths::profile_webview_dir(app, id),
        id,
    )?;
    if let Some(path) = shortcut_path(&profile) {
        let _ = fs::remove_file(path);
    }
    if let Some(dir) = taskbar_dir() {
        for path in matching_shortcuts(&dir, id) {
            let _ = fs::remove_file(path);
        }
    }
    file.profiles.remove(index);
    save(app, &file)?;
    Ok(list(app))
}

/// Settings, history, bookmarks, downloads, the session, and styles live in `data_dir`.
/// Cookies and site storage live in `webview_dir`.
fn purge_profile_storage(
    data_root: &Path,
    data_dir: &Path,
    webview_dir: &Path,
    id: &str,
) -> Result<(), String> {
    remove_profile_dir(data_dir, id, data_root)?;
    remove_profile_dir(webview_dir, id, data_root)?;
    Ok(())
}

fn remove_profile_dir(path: &Path, id: &str, data_root: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !profile_child_dir(&canonical, id, data_root) || canonical.join("profiles.json").is_file() {
        return Err("Refusing to delete a folder outside that profile.".into());
    }
    let mut last = String::new();
    for attempt in 0..8 {
        if !canonical.exists() {
            return Ok(());
        }
        match fs::remove_dir_all(&canonical) {
            Ok(()) => return Ok(()),
            Err(error) => last = error.to_string(),
        }
        if attempt + 1 < 8 {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    Err(format!(
        "Could not delete {} ({last}). Close that profile and try again.",
        canonical.display()
    ))
}

/// WebView2 keeps `profiles/<id>`. The data root keeps `<profile name>` directly inside it.
fn profile_child_dir(path: &Path, id: &str, data_root: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let Some(parent) = path.parent() else {
        return false;
    };
    if parent
        .file_name()
        .is_some_and(|parent_name| parent_name == "profiles")
        && name == id
    {
        return true;
    }
    let root = data_root
        .canonicalize()
        .unwrap_or_else(|_| data_root.to_path_buf());
    parent == root
}

pub fn ids(app: &AppHandle) -> Vec<String> {
    load(app)
        .profiles
        .into_iter()
        .map(|profile| profile.id)
        .collect()
}

pub fn is_open(id: &str) -> bool {
    profile_is_open(id)
}

pub fn focus(id: &str) {
    focus_profile_window(id);
}

/// Folder of a profile inside the data root.
pub fn folder_name(app: &AppHandle, id: &str) -> String {
    folder_of(&load(app), id)
}

/// Folder of the default profile inside `root`.
pub fn default_dir(root: &Path) -> PathBuf {
    root.join(folder_of(
        &read_profiles_file(&root.join("profiles.json")),
        DEFAULT_ID,
    ))
}

pub fn sync_has_profile_settings(folder: &Path) -> bool {
    if folder
        .join("profiles")
        .join(DEFAULT_ID)
        .join("settings.json")
        .is_file()
    {
        return true;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry.path().join("settings.json").is_file()
    })
}

fn safe_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id != DEFAULT_ID
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

const ERROR_ALREADY_EXISTS: u32 = 183;

/// Returns false when this profile is already open. The caller should focus that window and exit
/// before WebView2 tries to open the same profile folder.
fn hold_profile_mutex(id: &str) -> bool {
    let name = wide(profile_mutex_name(id));
    unsafe { SetLastError(0) };
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    let error = unsafe { GetLastError() };
    if handle.is_null() {
        eprintln!("profile lock: {}", std::io::Error::last_os_error());
        return true;
    }
    if error == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return false;
    }
    let _ = PROFILE_MUTEX.set(handle as usize);
    true
}

struct WindowSeek {
    model: String,
    found: HWND,
}

unsafe extern "system" fn seek_profile_window(hwnd: HWND, param: LPARAM) -> BOOL {
    let seek = unsafe { &mut *(param.0 as *mut WindowSeek) };
    if window_model_id(hwnd).as_deref() == Some(seek.model.as_str()) {
        seek.found = hwnd;
        return BOOL(0);
    }
    BOOL(1)
}

fn window_model_id(hwnd: HWND) -> Option<String> {
    com_init();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let value = store.GetValue(&app_model_key(5)).ok()?;
        prop_text(&value)
    }
}

fn prop_text(value: &PROPVARIANT) -> Option<String> {
    unsafe {
        if (*value.Anonymous.Anonymous).vt != VT_LPWSTR {
            return None;
        }
        let raw = (*value.Anonymous.Anonymous).Anonymous.pwszVal;
        if raw.is_null() {
            return None;
        }
        let mut length = 0;
        while *raw.0.add(length) != 0 {
            length += 1;
        }
        let slice = std::slice::from_raw_parts(raw.0, length);
        Some(String::from_utf16_lossy(slice))
    }
}

fn profile_id_from_model(model: &str) -> Option<String> {
    if model == "com.ce.automator" {
        return Some(DEFAULT_ID.to_string());
    }
    model
        .strip_prefix("com.ce.automator.")
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

fn focus_profile_window(id: &str) {
    let mut seek = WindowSeek {
        model: runtime_model_id(id),
        found: HWND(std::ptr::null_mut()),
    };
    unsafe {
        let _ = EnumWindows(
            Some(seek_profile_window),
            LPARAM(&mut seek as *mut WindowSeek as isize),
        );
        if seek.found.0.is_null() {
            return;
        }
        if IsIconic(seek.found).as_bool() {
            let _ = ShowWindow(seek.found, SW_RESTORE);
        }
        let _ = SetForegroundWindow(seek.found);
    }
}

fn profile_is_open(id: &str) -> bool {
    let name = wide(profile_mutex_name(id));
    let handle = unsafe { OpenMutexW(0x0010_0000, 0, name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
    true
}

static PROFILE_MUTEX: OnceLock<usize> = OnceLock::new();

thread_local! {
    static LOADING_PROFILES: Cell<bool> = const { Cell::new(false) };
}

struct ProfileLoadGuard;

impl Drop for ProfileLoadGuard {
    fn drop(&mut self) {
        LOADING_PROFILES.with(|flag| flag.set(false));
    }
}

fn load(app: &AppHandle) -> ProfilesFile {
    // Icon redraw looks up the profile folder, and that lookup loads profiles. A nested load
    // only reads the file, or the redraw recurses until the stack overflows.
    let nested = LOADING_PROFILES.with(|flag| flag.replace(true));
    if nested {
        return read_profiles_file(&registry_path(app));
    }
    let _guard = ProfileLoadGuard;
    let mut file: ProfilesFile = crate::sync_conflicts::read_json(app, &registry_path(app));
    ensure_default(&mut file);
    migrate_default(&mut file);
    migrate_icon_colors(&mut file);
    assign_folders(&mut file);
    let mut changed = drop_icon_text(app, &mut file);
    changed |= redraw_browser_marks(app, &mut file);
    if changed {
        let _ = save(app, &file);
    }
    file
}

fn profile_folder(app: &AppHandle, file: &ProfilesFile, id: &str) -> PathBuf {
    paths::data_root(app).join(folder_of(file, id))
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Replaces a saved browser mark when it is not the current logo.
fn redraw_browser_marks(app: &AppHandle, file: &mut ProfilesFile) -> bool {
    let dirs: Vec<PathBuf> = file
        .profiles
        .iter()
        .map(|profile| profile_folder(app, file, &profile.id))
        .collect();
    let mut changed = false;
    for (profile, dir) in file.profiles.iter_mut().zip(dirs) {
        if !crate::profile_icons::is_mark(&profile.icon) {
            continue;
        }
        let Ok(Some(fresh)) = composed_icon(profile, &dir) else {
            continue;
        };
        if crate::profile_icons::read_png(&dir.join("window-icon.png"))
            .ok()
            .as_ref()
            == Some(&fresh)
        {
            continue;
        }
        let _ = fs::create_dir_all(&dir);
        if let Err(error) = rebuild_icon(profile, &dir) {
            eprintln!("profile icon: {error}");
            continue;
        }
        if let Err(error) = refresh_shell_icons(app, profile) {
            eprintln!("profile icon: {error}");
        }
        changed = true;
    }
    changed
}

/// Clears the retired name-on-icon flag and redraws any icon that still has the name.
fn drop_icon_text(app: &AppHandle, file: &mut ProfilesFile) -> bool {
    let dirs: Vec<PathBuf> = file
        .profiles
        .iter()
        .map(|profile| profile_folder(app, file, &profile.id))
        .collect();
    let mut changed = false;
    for (profile, dir) in file.profiles.iter_mut().zip(dirs) {
        if !profile.icon_text {
            continue;
        }
        profile.icon_text = false;
        changed = true;
        let _ = fs::create_dir_all(&dir);
        if let Err(error) = rebuild_icon(profile, &dir) {
            eprintln!("profile icon: {error}");
        }
        if let Err(error) = refresh_shell_icons(app, profile) {
            eprintln!("profile icon: {error}");
        }
    }
    changed
}

/// The default profile used to be named `ce-automator` and kept that folder in a sync folder.
fn migrate_default(file: &mut ProfilesFile) {
    let other_owns_default = file.profiles.iter().any(|profile| {
        profile.id != DEFAULT_ID && profile.folder.eq_ignore_ascii_case(DEFAULT_FOLDER)
    });
    let Some(record) = file
        .profiles
        .iter_mut()
        .find(|profile| profile.id == DEFAULT_ID)
    else {
        return;
    };
    if record.name == LEGACY_DEFAULT_NAME || record.name.trim().is_empty() {
        record.name = DEFAULT_FOLDER.into();
    }
    if record.folder == LEGACY_DEFAULT_NAME && !other_owns_default {
        record.folder = DEFAULT_FOLDER.into();
    }
}

/// A colored logo used to be stored as the icon id (`amber`, `rose`, …).
fn migrate_icon_colors(file: &mut ProfilesFile) {
    for profile in &mut file.profiles {
        if profile.icon_color.is_empty() && crate::profile_icons::is_color(&profile.icon) {
            profile.icon_color.clone_from(&profile.icon);
            profile.icon.clear();
        }
    }
}

/// Held from `load` to `save` while a profile is changed, so two profile processes cannot each
/// edit `profiles.json` from the same copy and drop the other's change. Never taken while the
/// sync gate is held.
fn registry_lock() -> Option<crate::file_lock::FileLock> {
    crate::file_lock::named("profiles-registry")
        .inspect_err(|error| eprintln!("profiles: {error}"))
        .ok()
}

fn save(app: &AppHandle, file: &ProfilesFile) -> Result<(), String> {
    crate::sync_conflicts::store(app, &registry_path(app), file).map(|_| ())
}

fn registry_path(app: &AppHandle) -> PathBuf {
    paths::profiles_registry(app)
}

fn ensure_default(file: &mut ProfilesFile) -> bool {
    if file.profiles.iter().any(|profile| profile.id == DEFAULT_ID) {
        return false;
    }
    file.profiles.insert(0, ProfileRecord::default());
    true
}

fn unique_id(file: &ProfilesFile, name: &str) -> String {
    let mut base = String::new();
    for character in name.chars().flat_map(|character| character.to_lowercase()) {
        if character.is_ascii_alphanumeric() {
            base.push(character);
        } else if (character.is_whitespace() || character == '-')
            && !base.ends_with('-')
            && !base.is_empty()
        {
            base.push('-');
        }
        if base.len() >= 24 {
            break;
        }
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() || base == DEFAULT_ID {
        "profile".to_string()
    } else {
        base
    };
    let mut id = base.clone();
    let mut index = 2;
    while file.profiles.iter().any(|profile| profile.id == id) {
        id = format!("{base}-{index}");
        index += 1;
    }
    id
}

/// Shortcut written beside a profile's json files. Opens that profile.
const PROFILE_LINK: &str = "ce-automator.lnk";

fn install_shortcut(id: &str, name: &str, icon: Option<&Path>) -> Result<PathBuf, String> {
    let label = if id == DEFAULT_ID {
        "ce-automator.lnk".to_string()
    } else {
        format!("ce-automator {name}.lnk")
    };
    let arguments = profile_arguments(id);
    install_link(&label, &arguments, name, icon, &app_model_id(id))
}

/// Writes `ce-automator.lnk` into the profile folder, next to its json files.
fn install_profile_link(
    dir: &Path,
    id: &str,
    name: &str,
    icon: Option<&Path>,
) -> Result<(), String> {
    write_shell_link(
        &dir.join(PROFILE_LINK),
        &profile_arguments(id),
        name,
        icon,
        &app_model_id(id),
    )?;
    notify_item(&dir.join(PROFILE_LINK));
    Ok(())
}

fn profile_arguments(id: &str) -> String {
    if id == DEFAULT_ID {
        String::new()
    } else {
        format!("--profile {id}")
    }
}

pub fn install_link(
    file_name: &str,
    arguments: &str,
    description: &str,
    icon: Option<&Path>,
    model: &str,
) -> Result<PathBuf, String> {
    let programs = programs_dir()?;
    let path = files::unique_path(&programs, file_name);
    write_shell_link(&path, arguments, description, icon, model)?;
    Ok(path)
}

fn write_shell_link(
    path: &Path,
    arguments: &str,
    description: &str,
    icon: Option<&Path>,
    model: &str,
) -> Result<(), String> {
    com_init();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let exe = paths::launch_exe().map_err(|error| error.to_string())?;
    let exe_text = exe.display().to_string();
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(win_err)?;
        link.SetPath(&HSTRING::from(&exe_text)).map_err(win_err)?;
        link.SetArguments(&HSTRING::from(arguments))
            .map_err(win_err)?;
        link.SetDescription(&HSTRING::from(description))
            .map_err(win_err)?;
        let icon_path = icon
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| exe_text.clone());
        link.SetIconLocation(&HSTRING::from(&icon_path), 0)
            .map_err(win_err)?;
        if let Some(directory) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(directory.as_os_str()))
                .map_err(win_err)?;
        }
        let store: IPropertyStore = link.cast().map_err(win_err)?;
        set_text(&store, app_model_key(5), model)?;
        store.Commit().map_err(win_err)?;
        let file: IPersistFile = link.cast().map_err(win_err)?;
        file.Save(&HSTRING::from(path.as_os_str()), true)
            .map_err(win_err)?;
    }
    Ok(())
}

fn programs_dir() -> Result<PathBuf, String> {
    let path = known_folder(&FOLDERID_Programs)?;
    if path.as_os_str().is_empty() {
        return Err("The Start menu folder is unavailable.".into());
    }
    Ok(path)
}

fn known_folder(id: &GUID) -> Result<PathBuf, String> {
    com_init();
    unsafe {
        let raw = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).map_err(win_err)?;
        let path = pwstr_path(raw);
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        Ok(path)
    }
}

fn window_icon_bytes(app: &AppHandle) -> Vec<u8> {
    let id = active_id();
    if id == crate::guest::ID {
        return crate::guest::window_png();
    }
    let custom = load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .is_some_and(|profile| {
            (uses_saved_icon(&profile))
                && paths::profile_data_dir(app, &id)
                    .join("window-icon.png")
                    .is_file()
        });
    if custom {
        if let Ok(bytes) = fs::read(paths::profile_data_dir(app, &id).join("window-icon.png")) {
            if !bytes.is_empty() {
                return bytes;
            }
        }
    }
    crate::profile_icons::default_png().to_vec()
}

fn relaunch_name(app: &AppHandle, id: &str) -> String {
    if id == crate::guest::ID {
        return "ce-automator Guest".into();
    }
    if id == DEFAULT_ID {
        return "ce-automator".into();
    }
    load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .map(|profile| format!("ce-automator {}", profile.name))
        .unwrap_or_else(|| "ce-automator".into())
}

fn relaunch_icon(app: &AppHandle, id: &str) -> String {
    if id == crate::guest::ID
        && let Some(path) = crate::guest::icon_file()
    {
        return format!("{},0", path.display());
    }
    let record = load(app)
        .profiles
        .into_iter()
        .find(|profile| profile.id == id);
    if let Some(path) = record
        .as_ref()
        .and_then(|profile| owned_icon(app, &profile.id, &profile.icon_file))
    {
        return format!("{},0", path.display());
    }
    paths::launch_exe()
        .map(|exe| format!("{},0", exe.display()))
        .unwrap_or_default()
}

fn uses_saved_icon(profile: &ProfileRecord) -> bool {
    profile.icon == "custom"
        || crate::profile_icons::is_color(&profile.icon_color)
        || (!profile.icon.is_empty() && profile.icon != "default")
}

fn profile_icon(app: &AppHandle, profile: &ProfileRecord) -> (String, String) {
    let fallback = crate::profile_icons::preview("default").unwrap_or_default();
    if uses_saved_icon(profile) {
        let png = paths::profile_data_dir(app, &profile.id).join("window-icon.png");
        if let Some(preview) = crate::profile_icons::preview_file(&png) {
            let id = if profile.icon.is_empty() || profile.icon == "default" {
                "default"
            } else {
                profile.icon.as_str()
            };
            return (id.into(), preview);
        }
    }
    if profile.icon == "custom" {
        let png = paths::profile_data_dir(app, &profile.id).join("window-icon.png");
        if let Some(preview) = crate::profile_icons::preview_file(&png) {
            return ("custom".into(), preview);
        }
        return ("default".into(), fallback);
    }
    if profile.icon.is_empty() || profile.icon == "default" {
        return ("default".into(), fallback);
    }
    match crate::profile_icons::preview(&profile.icon) {
        Some(preview) => (profile.icon.clone(), preview),
        None => ("default".into(), fallback),
    }
}

fn refresh_shell_icons(app: &AppHandle, profile: &ProfileRecord) -> Result<(), String> {
    let icon = owned_icon(app, &profile.id, &profile.icon_file);
    if let Some(path) = shortcut_path(profile) {
        if path.is_file() {
            update_link_icon(&path, icon.as_deref())?;
        }
    }
    let folder_link = paths::profile_data_dir(app, &profile.id).join(PROFILE_LINK);
    if folder_link.is_file() {
        update_link_icon(&folder_link, icon.as_deref())?;
    }
    if let Some(dir) = taskbar_dir() {
        for path in matching_shortcuts(&dir, &profile.id) {
            update_link_icon(&path, icon.as_deref())?;
        }
    }
    Ok(())
}

fn update_link_icon(link_path: &Path, icon: Option<&Path>) -> Result<(), String> {
    let icon_path = match icon {
        Some(path) => path.display().to_string(),
        None => paths::launch_exe()
            .map_err(|error| error.to_string())?
            .display()
            .to_string(),
    };
    com_init();
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(win_err)?;
        let file: IPersistFile = link.cast().map_err(win_err)?;
        file.Load(&HSTRING::from(link_path.as_os_str()), STGM_READWRITE)
            .map_err(win_err)?;
        link.SetIconLocation(&HSTRING::from(&icon_path), 0)
            .map_err(win_err)?;
        file.Save(&HSTRING::from(link_path.as_os_str()), true)
            .map_err(win_err)?;
    }
    notify_item(link_path);
    Ok(())
}

/// Points Start menu, taskbar, and profile-folder shortcuts made by a dev build, an exe that no
/// longer exists, or the exe that ran before `moved_from` was replaced by this one, at this exe.
/// Taskbar files are never deleted: the pin opens through whichever file Windows chose, and
/// nothing here can tell which one that is.
pub fn repair_shortcuts(moved_from: Option<PathBuf>, data_root: &Path) {
    let Ok(exe) = paths::launch_exe() else {
        return;
    };
    let dirs = [programs_dir().ok(), taskbar_dir()];
    let mut links: Vec<PathBuf> = dirs
        .iter()
        .flatten()
        .flat_map(|dir| link_files(dir))
        .collect();
    if let Ok(entries) = fs::read_dir(data_root) {
        for entry in entries.flatten() {
            let link = entry.path().join(PROFILE_LINK);
            if link.is_file() {
                links.push(link);
            }
        }
    }
    for path in links {
        if let Err(error) = retarget_link(&path, &exe, moved_from.as_deref()) {
            eprintln!("shortcut repair: {error}");
        }
    }
}

fn link_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        })
        .collect()
}

/// A ce-automator exe other than `exe` that is gone, sits in a `debug` build folder, or is the
/// exe this one replaced.
fn stale_exe(target: &Path, exe: &Path, moved_from: Option<&Path>) -> bool {
    if target == exe {
        return false;
    }
    if moved_from.is_some_and(|previous| previous == target) {
        return true;
    }
    let same_name = target
        .file_name()
        .zip(exe.file_name())
        .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right));
    if !same_name {
        return false;
    }
    let debug_build = target
        .parent()
        .and_then(|dir| dir.file_name())
        .is_some_and(|name| name.eq_ignore_ascii_case("debug"));
    debug_build || !target.is_file()
}

fn retarget_link(path: &Path, exe: &Path, moved_from: Option<&Path>) -> Result<(), String> {
    com_init();
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(win_err)?;
        let file: IPersistFile = link.cast().map_err(win_err)?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READWRITE)
            .map_err(win_err)?;
        let mut buffer = [0u16; 1024];
        link.GetPath(&mut buffer, std::ptr::null_mut(), 0)
            .map_err(win_err)?;
        let target = PathBuf::from(wide_string(&buffer));
        if !stale_exe(&target, exe, moved_from) {
            return Ok(());
        }
        link.SetPath(&HSTRING::from(exe.as_os_str()))
            .map_err(win_err)?;
        if let Some(directory) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(directory.as_os_str()))
                .map_err(win_err)?;
        }
        let mut icon = [0u16; 1024];
        let mut index = 0;
        link.GetIconLocation(&mut icon, &mut index)
            .map_err(win_err)?;
        let icon = wide_string(&icon);
        if icon.is_empty() || Path::new(&icon) == target {
            link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)
                .map_err(win_err)?;
        }
        let mut arguments = [0u16; 1024];
        link.GetArguments(&mut arguments).map_err(win_err)?;
        if profile_id_from_args(&wide_string(&arguments)).as_deref() == Some(DEFAULT_ID) {
            link.SetArguments(&HSTRING::new()).map_err(win_err)?;
        }
        file.Save(&HSTRING::from(path.as_os_str()), true)
            .map_err(win_err)?;
    }
    notify_item(path);
    Ok(())
}

fn owned_icon(app: &AppHandle, id: &str, icon_file: &str) -> Option<PathBuf> {
    if !is_owned_icon_name(icon_file) {
        return None;
    }
    let path = paths::profile_data_dir(app, id).join(icon_file);
    path.is_file().then_some(path)
}

fn clear_icon_files(dir: &Path, icon_file: &str) {
    let _ = fs::remove_file(dir.join("window-icon.png"));
    let _ = fs::remove_file(dir.join(ICON_BASE));
    if is_owned_icon_name(icon_file) {
        let _ = fs::remove_file(dir.join(icon_file));
    }
}

fn is_owned_icon_name(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name).file_name().is_some_and(|file| file == name)
        && name.starts_with("window-icon-")
        && name.ends_with(".ico")
        && !name.contains(['/', '\\'])
}

fn icon_stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn taskbar_ids() -> Vec<String> {
    let Some(dir) = taskbar_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| shortcut_profile_id(&entry.path()))
        .collect()
}

fn matching_shortcuts(dir: &Path, id: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| shortcut_profile_id(path).as_deref() == Some(id))
        .collect()
}

fn shortcut_profile_id(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    if !extension.eq_ignore_ascii_case("lnk") {
        return None;
    }
    com_init();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        let mut buffer = [0u16; 1024];
        link.GetArguments(&mut buffer).ok()?;
        if let Some(id) = profile_id_from_args(&wide_string(&buffer)) {
            return Some(id);
        }
        let store: IPropertyStore = link.cast().ok()?;
        let value = store.GetValue(&app_model_key(5)).ok()?;
        prop_text(&value).and_then(|model| profile_id_from_model(&model))
    }
}

fn profile_id_from_args(args: &str) -> Option<String> {
    let mut parts = args.split_whitespace();
    while let Some(part) = parts.next() {
        if let Some(id) = part.strip_prefix("--profile=") {
            return Some(id.to_string());
        }
        if part == "--profile" {
            return parts.next().map(str::to_string);
        }
    }
    None
}

fn taskbar_dir() -> Option<PathBuf> {
    let pinned = known_folder(&FOLDERID_UserPinned).ok()?;
    let dir = pinned.join("TaskBar");
    dir.is_dir().then_some(dir)
}

fn notify_item(path: &Path) {
    let wide = wide(path.as_os_str());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW,
            Some(wide.as_ptr() as *const _),
            None,
        );
    }
}

fn wide_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|unit| *unit == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn relaunch_command(id: &str) -> String {
    let Ok(exe) = paths::launch_exe() else {
        return String::new();
    };
    if id == crate::guest::ID {
        format!("\"{}\" --guest", exe.display())
    } else if id == DEFAULT_ID {
        format!("\"{}\"", exe.display())
    } else {
        format!("\"{}\" --profile {id}", exe.display())
    }
}

pub fn current_model_id() -> String {
    app_model_id(&active_id())
}

fn app_model_id(id: &str) -> String {
    if id == DEFAULT_ID {
        "com.ce.automator".into()
    } else {
        format!("com.ce.automator.{id}")
    }
}

/// Shortcuts keep `app_model_id`. This process uses a `.dev` id so a second debug build
/// focuses its own window and does not activate the installed app.
fn runtime_model_id(id: &str) -> String {
    let model = app_model_id(id);
    if cfg!(all(windows, debug_assertions)) {
        format!("{model}.dev")
    } else {
        model
    }
}

/// The installed app holds `Local\ce-automator-profile-{id}`. A debug build takes the `.dev` name.
fn profile_mutex_name(id: &str) -> String {
    if cfg!(all(windows, debug_assertions)) {
        format!("Local\\ce-automator-profile-{id}.dev")
    } else {
        format!("Local\\ce-automator-profile-{id}")
    }
}

fn app_model_key(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY {
        fmtid: GUID::from_u128(APP_MODEL_FMT),
        pid,
    }
}

fn set_text(store: &IPropertyStore, key: PROPERTYKEY, text: &str) -> Result<(), String> {
    let wide = HSTRING::from(text);
    unsafe {
        let mut value = PROPVARIANT::default();
        (*value.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*value.Anonymous.Anonymous).Anonymous.pwszVal = PWSTR(wide.as_ptr() as *mut u16);
        let result = store.SetValue(&key, &value);
        // SetValue copies the text. Drop would free this pointer with CoTaskMemFree,
        // but it belongs to `wide`, and that frees the wrong heap.
        (*value.Anonymous.Anonymous).vt = VT_EMPTY;
        (*value.Anonymous.Anonymous).Anonymous.pwszVal = PWSTR::null();
        result.map_err(win_err)?;
    }
    Ok(())
}

fn shortcut_path(profile: &ProfileRecord) -> Option<PathBuf> {
    let path = PathBuf::from(&profile.shortcut);
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn pwstr_path(raw: PWSTR) -> PathBuf {
    if raw.0.is_null() {
        return PathBuf::new();
    }
    let mut length = 0;
    unsafe {
        while *raw.0.add(length) != 0 {
            length += 1;
        }
        let slice = std::slice::from_raw_parts(raw.0, length);
        PathBuf::from(OsString::from_wide(slice))
    }
}

fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn win_err(error: windows::core::Error) -> String {
    let message = error.message();
    if message.is_empty() {
        format!("{error}")
    } else {
        message.to_string()
    }
}

fn wide(value: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(crate) const PROFILE_FILES: &[&str] = &[
    "settings.json",
    "history.json",
    "bookmarks.json",
    "downloads.json",
    "session.json",
    "window.json",
    "styles.css",
    "site-controls.json",
    "scripting.json",
    "permissions.json",
    "containers.json",
    "keywords.json",
    "shortcuts.json",
    "stats.json",
    "window-icon.png",
    "window-icon-base.png",
    "history-text.json",
];

/// Folders inside a profile that move, export and import with `PROFILE_FILES`.
pub(crate) const PROFILE_DIRS: &[&str] = &[];

/// Moves profile stores between app data and a sync folder. Both keep `profiles.json` and one
/// folder per profile at the root.
/// `overwrite` replaces the destination. When it is false and the destination already has a file,
/// the source copy is removed so the profile is not kept in both places.
pub fn transfer_appdata_to_sync(appdata: &Path, sync_folder: &Path) -> Result<bool, String> {
    transfer_profiles(appdata, true, sync_folder, false, false)
}

pub fn transfer_sync_to_sync(from: &Path, to: &Path) -> Result<bool, String> {
    if from == to {
        return Ok(false);
    }
    transfer_profiles(from, false, to, false, false)
}

pub fn transfer_sync_to_appdata(sync_folder: &Path, appdata: &Path) -> Result<bool, String> {
    transfer_profiles(sync_folder, false, appdata, true, true)
}

/// Returns true when any profile folder moved, so shortcut icons need to point at the new place.
fn transfer_profiles(
    from: &Path,
    from_appdata: bool,
    to: &Path,
    to_appdata: bool,
    overwrite: bool,
) -> Result<bool, String> {
    let mut moved = migrate_layout(from, from_appdata)?;
    moved |= migrate_layout(to, to_appdata)?;
    let source = read_profiles_file(&from.join("profiles.json"));
    move_entry(
        &from.join("profiles.json"),
        &to.join("profiles.json"),
        overwrite,
    )?;
    let file = read_profiles_file(&to.join("profiles.json"));
    for profile in &file.profiles {
        let from_dir = from.join(folder_of(&source, &profile.id));
        if from_dir.exists() {
            move_profile_dir(&from_dir, &to.join(&profile.folder), overwrite)?;
            moved = true;
        }
    }
    Ok(moved)
}

/// Puts every profile in `<root>\<folder>`. Older builds kept the default profile's files loose
/// in app data (`loose_default`), other profiles in `profiles\<id>`, and the default profile of a
/// sync folder in `ce-automator`. A folder already in this layout is left unchanged.
/// Returns true when a profile folder or file moved.
pub fn migrate_layout(root: &Path, loose_default: bool) -> Result<bool, String> {
    let _registry = registry_lock();
    let registry = root.join("profiles.json");
    let stored_value = fs::read_to_string(&registry)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let mut file: ProfilesFile = if registry.is_file() {
        files::read_json(&registry)
    } else {
        ProfilesFile::default()
    };
    ensure_default(&mut file);
    let stored_folders: Vec<(String, String)> = file
        .profiles
        .iter()
        .map(|profile| (profile.id.clone(), profile.folder.clone()))
        .collect();
    migrate_default(&mut file);
    assign_folders(&mut file);

    let mut moved = false;
    if loose_default && has_loose_files(root) {
        move_loose_profile(root, &root.join(folder_of(&file, DEFAULT_ID)), false)?;
        moved = true;
    }
    for profile in &file.profiles {
        let dest = root.join(&profile.folder);
        let old = stored_folders
            .iter()
            .find(|(id, _)| id == &profile.id)
            .map(|(_, folder)| folder.as_str())
            .unwrap_or_default();
        if valid_folder_name(old) && !old.eq_ignore_ascii_case(&profile.folder) {
            let source = root.join(old);
            if source.is_dir() {
                move_profile_dir(&source, &dest, false)?;
                moved = true;
            }
        }
        let nested = root.join("profiles").join(&profile.id);
        if nested.is_dir() {
            move_profile_dir(&nested, &dest, false)?;
            moved = true;
        }
    }
    if let Ok(entries) = fs::read_dir(root.join("profiles")) {
        let leftover = entries
            .flatten()
            .any(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        if !leftover {
            let _ = fs::remove_dir_all(root.join("profiles"));
        }
    }

    let current = serde_json::to_value(&file).ok();
    let changed = stored_value.is_some() && stored_value != current;
    if moved || changed {
        files::write_json(&registry, &file)?;
    }
    Ok(moved)
}

fn has_loose_files(dir: &Path) -> bool {
    PROFILE_FILES.iter().any(|name| dir.join(name).is_file())
        || PROFILE_DIRS.iter().any(|name| dir.join(name).is_dir())
}

/// Points Start menu and taskbar shortcuts at each profile's icon after its folder moved.
pub fn refresh_icons(app: &AppHandle) {
    for profile in load(app).profiles {
        if let Err(error) = refresh_shell_icons(app, &profile) {
            eprintln!("profile icon: {error}");
        }
    }
}

pub fn discard_appdata_profiles(appdata: &Path) -> Result<(), String> {
    let file = read_profiles_file(&appdata.join("profiles.json"));
    for profile in &file.profiles {
        if valid_folder_name(&profile.folder) {
            remove_path(&appdata.join(&profile.folder))?;
        }
    }
    for name in PROFILE_FILES.iter().chain(PROFILE_DIRS) {
        remove_path(&appdata.join(name))?;
    }
    remove_path(&appdata.join("profiles.json"))?;
    remove_path(&appdata.join("profiles"))?;
    let Ok(entries) = fs::read_dir(appdata) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with("window-icon") && (text.ends_with(".ico") || text.ends_with(".png")) {
            remove_path(&entry.path())?;
        }
    }
    Ok(())
}

fn move_loose_profile(from_dir: &Path, to_dir: &Path, overwrite: bool) -> Result<(), String> {
    if !from_dir.is_dir() {
        return Ok(());
    }
    let _ = fs::create_dir_all(to_dir);
    for name in PROFILE_FILES.iter().chain(PROFILE_DIRS) {
        move_entry(&from_dir.join(name), &to_dir.join(name), overwrite)?;
    }
    move_entry(
        &from_dir.join(PROFILE_LINK),
        &to_dir.join(PROFILE_LINK),
        overwrite,
    )?;
    let Ok(entries) = fs::read_dir(from_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with("window-icon") && text.ends_with(".ico") {
            move_entry(&entry.path(), &to_dir.join(name), overwrite)?;
        }
    }
    Ok(())
}

fn move_profile_dir(from: &Path, to: &Path, overwrite: bool) -> Result<(), String> {
    if !from.exists() {
        return Ok(());
    }
    if to.join("settings.json").is_file() && !overwrite {
        remove_path(from)?;
        return Ok(());
    }
    if to.exists() && overwrite {
        remove_path(to)?;
    }
    if to.exists() {
        return move_loose_profile(from, to, overwrite);
    }
    move_entry(from, to, false)
}

fn move_entry(from: &Path, to: &Path, overwrite: bool) -> Result<(), String> {
    if !from.exists() {
        return Ok(());
    }
    if to.exists() {
        if overwrite {
            remove_path(to)?;
        } else {
            remove_path(from)?;
            return Ok(());
        }
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        files::copy_dir(from, to)?;
        fs::remove_dir_all(from).map_err(|error| error.to_string())?;
    } else {
        fs::copy(from, to)
            .map_err(|error| format!("Could not copy {}: {error}", from.display()))?;
        fs::remove_file(from).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn remove_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|error| error.to_string())
    } else {
        fs::remove_file(path).map_err(|error| error.to_string())
    }
}

fn read_profiles_file(path: &Path) -> ProfilesFile {
    let mut file: ProfilesFile = if path.is_file() {
        files::read_json(path)
    } else {
        ProfilesFile::default()
    };
    ensure_default(&mut file);
    migrate_default(&mut file);
    migrate_icon_colors(&mut file);
    assign_folders(&mut file);
    file
}

fn folder_of(file: &ProfilesFile, id: &str) -> String {
    file.profiles
        .iter()
        .find(|profile| profile.id == id)
        .map(|profile| profile.folder.clone())
        .filter(|folder| valid_folder_name(folder))
        .unwrap_or_else(|| fallback_folder(id))
}

fn taken_folders(file: &ProfilesFile) -> Vec<String> {
    file.profiles
        .iter()
        .map(|profile| profile.folder.clone())
        .filter(|folder| valid_folder_name(folder))
        .collect()
}

/// Gives every profile without a stored folder one that no other profile uses.
fn assign_folders(file: &mut ProfilesFile) {
    let mut used: Vec<String> = Vec::new();
    for profile in &mut file.profiles {
        if valid_folder_name(&profile.folder) && !folder_taken(&profile.folder, &used) {
            used.push(profile.folder.clone());
        } else {
            profile.folder.clear();
        }
    }
    for profile in &mut file.profiles {
        if profile.folder.is_empty() {
            profile.folder = unique_directory_name(&profile.name, &profile.id, &used);
            used.push(profile.folder.clone());
        }
    }
}

fn fallback_folder(id: &str) -> String {
    if id == DEFAULT_ID {
        DEFAULT_FOLDER.into()
    } else {
        let name = sanitize_directory_name(id);
        if valid_folder_name(&name) {
            name
        } else {
            "profile".into()
        }
    }
}

fn unique_directory_name(name: &str, id: &str, used: &[String]) -> String {
    let base = sanitize_directory_name(name);
    let base = if valid_folder_name(&base) {
        base
    } else {
        fallback_folder(id)
    };
    if !folder_taken(&base, used) {
        return base;
    }
    let with_id = format!("{base} ({id})");
    if !folder_taken(&with_id, used) {
        return with_id;
    }
    let mut index = 2;
    loop {
        let candidate = format!("{base} ({index})");
        if !folder_taken(&candidate, used) {
            return candidate;
        }
        index += 1;
    }
}

fn sanitize_directory_name(name: &str) -> String {
    let mut folder = String::new();
    for character in name.chars() {
        if matches!(
            character,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        ) || character.is_control()
        {
            folder.push('-');
        } else {
            folder.push(character);
        }
        if folder.chars().count() >= 80 {
            break;
        }
    }
    folder
        .trim()
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string()
}

fn valid_folder_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.eq_ignore_ascii_case("profiles")
        && !name.ends_with('.')
        && !name.ends_with(' ')
        && !name.chars().any(|character| {
            matches!(
                character,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            ) || character.is_control()
        })
}

fn folder_taken(name: &str, used: &[String]) -> bool {
    used.iter().any(|folder| folder.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        ProfilesFile, copy_part_files, copy_webview_selection, migrate_layout, profile_child_dir,
        purge_profile_storage, read_profiles_file, remove_profile_dir, safe_profile_id,
        selected_parts, stale_exe,
    };

    #[test]
    fn shortcuts_to_a_dev_build_are_stale() {
        let release = std::env::current_exe().unwrap();
        let name = release.file_name().unwrap();
        let debug = std::path::Path::new(r"C:\repo\target\debug").join(name);
        let missing = std::path::Path::new(r"C:\gone\nowhere").join(name);
        let other_app = std::path::Path::new(r"C:\repo\target\debug\ce-git.exe");
        assert!(stale_exe(&debug, &release, None));
        assert!(stale_exe(&missing, &release, None));
        assert!(!stale_exe(&release, &release, None));
        assert!(!stale_exe(other_app, &release, None));
    }

    #[test]
    fn shortcuts_to_the_exe_this_one_replaced_are_stale() {
        let installed = std::env::current_exe().unwrap();
        let copied = std::path::Path::new(r"C:\Users\someone\Downloads\ce-automator_0_1_1.exe");
        assert!(stale_exe(copied, &installed, Some(copied)));
        assert!(!stale_exe(copied, &installed, None));
    }

    fn registry(root: &std::path::Path) -> ProfilesFile {
        read_profiles_file(&root.join("profiles.json"))
    }

    #[test]
    fn copy_parts_select_the_right_files() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-profile-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let from = root.join("from");
        let web_from = root.join("webview-from").join("EBWebView");
        fs::create_dir_all(from.join("extensions")).unwrap();
        fs::create_dir_all(web_from.join("Default").join("Network")).unwrap();
        fs::create_dir_all(web_from.join("Default").join("Local Storage")).unwrap();
        fs::create_dir_all(web_from.join("Default").join("Cache")).unwrap();
        fs::write(
            from.join("settings.json"),
            r#"{"theme":"nord","searchProvider":"bing","showBookmarksBar":false,"syncFolder":"C:\\sync"}"#,
        )
        .unwrap();
        fs::write(from.join("bookmarks.json"), "[]").unwrap();
        fs::write(from.join("extensions").join("manifest.json"), "{}").unwrap();
        fs::write(from.join("window-icon-1.ico"), "ico").unwrap();
        fs::write(web_from.join("Local State"), "key").unwrap();
        fs::write(
            web_from.join("Default").join("Network").join("Cookies"),
            "secret",
        )
        .unwrap();
        fs::write(web_from.join("Default").join("Login Data"), "login").unwrap();
        fs::write(
            web_from.join("Default").join("Local Storage").join("level"),
            "store",
        )
        .unwrap();
        fs::write(web_from.join("Default").join("Cache").join("junk"), "cache").unwrap();

        let search = selected_parts(&["search".into()]).unwrap();
        let search_dir = root.join("search");
        copy_part_files(&from, &search_dir, &search).unwrap();
        let search_settings: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(search_dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(search_settings["searchEngine"], "bing");
        assert!(search_settings.get("theme").is_none());
        assert!(search_settings.get("syncFolder").is_none());
        assert!(!search_dir.join("bookmarks.json").exists());

        let data =
            selected_parts(&["bookmarks".into(), "icon".into()]).unwrap();
        let data_dir = root.join("data");
        copy_part_files(&from, &data_dir, &data).unwrap();
        assert!(data_dir.join("bookmarks.json").is_file());
        assert!(!data_dir.join("extensions").join("manifest.json").is_file());
        assert!(data_dir.join("window-icon-1.ico").is_file());
        let bookmark_settings: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(data_dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(bookmark_settings["showBookmarksBar"], false);
        assert!(bookmark_settings.get("theme").is_none());

        let cookies_dir = root.join("cookies");
        copy_webview_selection(&web_from, &cookies_dir, true, false, false).unwrap();
        assert_eq!(
            fs::read_to_string(cookies_dir.join("Default").join("Network").join("Cookies"))
                .unwrap(),
            "secret"
        );
        assert_eq!(
            fs::read_to_string(cookies_dir.join("Local State")).unwrap(),
            "key"
        );
        assert!(!cookies_dir.join("Default").join("Login Data").exists());
        assert!(!cookies_dir.join("Default").join("Cache").exists());

        let logins_dir = root.join("logins");
        copy_webview_selection(&web_from, &logins_dir, false, true, false).unwrap();
        assert_eq!(
            fs::read_to_string(logins_dir.join("Default").join("Login Data")).unwrap(),
            "login"
        );
        assert!(
            !logins_dir
                .join("Default")
                .join("Network")
                .join("Cookies")
                .exists()
        );

        let site_dir = root.join("site");
        copy_webview_selection(&web_from, &site_dir, false, false, true).unwrap();
        assert_eq!(
            fs::read_to_string(site_dir.join("Default").join("Local Storage").join("level"))
                .unwrap(),
            "store"
        );
        assert!(!site_dir.join("Default").join("Cache").exists());
        assert!(!site_dir.join("Default").join("Network").exists());

        assert!(selected_parts(&[]).is_err());
        assert!(selected_parts(&["settings".into()]).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_a_profile_removes_its_stores() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-profile-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let id = "work";
        let roaming = root.join("roaming");
        let data = roaming.join("Work");
        let webview = root.join("local").join("profiles").join(id);
        fs::create_dir_all(data.join("extensions")).unwrap();
        fs::create_dir_all(&webview).unwrap();
        for name in [
            "settings.json",
            "history.json",
            "bookmarks.json",
            "extensions.json",
        ] {
            fs::write(data.join(name), "{}").unwrap();
        }
        fs::write(data.join("extensions").join("manifest.json"), "{}").unwrap();
        fs::write(webview.join("Cookies"), "x").unwrap();

        purge_profile_storage(&roaming, &data, &webview, id).unwrap();

        assert!(!data.exists());
        assert!(!webview.exists());
        assert!(roaming.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_app_data_moves_into_one_folder_per_profile() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-appdata-layout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles").join("work").join("extensions")).unwrap();
        fs::create_dir_all(root.join("extensions").join("ublock")).unwrap();
        fs::write(
            root.join("profiles.json"),
            r#"{"profiles":[{"id":"default","name":"ce-automator"},{"id":"work","name":"Work"}]}"#,
        )
        .unwrap();
        fs::write(root.join("sync-folder.json"), "{}").unwrap();
        for name in [
            "settings.json",
            "downloads.json",
            "session.json",
            "styles.css",
        ] {
            fs::write(root.join(name), "{}").unwrap();
        }
        fs::write(
            root.join("extensions").join("ublock").join("manifest.json"),
            "{}",
        )
        .unwrap();
        fs::write(
            root.join("profiles").join("work").join("settings.json"),
            "{}",
        )
        .unwrap();

        assert!(migrate_layout(&root, true).unwrap());

        for name in [
            "settings.json",
            "downloads.json",
            "session.json",
            "styles.css",
        ] {
            assert!(root.join("Default").join(name).is_file(), "{name}");
            assert!(!root.join(name).exists(), "{name}");
        }
        assert!(root.join("extensions/ublock/manifest.json").is_file());
        assert!(root.join("Work").join("settings.json").is_file());
        assert!(!root.join("profiles").exists());
        assert!(root.join("sync-folder.json").is_file());
        let file = registry(&root);
        assert_eq!(file.profiles[0].name, "Default");
        assert_eq!(file.profiles[0].folder, "Default");
        assert_eq!(file.profiles[1].folder, "Work");

        let written = fs::read_to_string(root.join("profiles.json")).unwrap();
        assert!(!migrate_layout(&root, true).unwrap());
        assert_eq!(
            fs::read_to_string(root.join("profiles.json")).unwrap(),
            written
        );
        assert!(root.join("Default").join("settings.json").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_old_sync_folder_renames_ce_automator_to_default() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-sync-layout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("ce-automator")).unwrap();
        fs::create_dir_all(root.join("Work")).unwrap();
        fs::write(
            root.join("profiles.json"),
            r#"{"profiles":[{"id":"default","name":"ce-automator","folder":"ce-automator"},{"id":"work","name":"Work","folder":"Work"}]}"#,
        )
        .unwrap();
        fs::write(root.join("ce-automator").join("settings.json"), "{}").unwrap();
        fs::write(root.join("Work").join("settings.json"), "{}").unwrap();

        assert!(migrate_layout(&root, false).unwrap());

        assert!(root.join("Default").join("settings.json").is_file());
        assert!(!root.join("ce-automator").exists());
        assert!(root.join("Work").join("settings.json").is_file());
        let file = registry(&root);
        assert_eq!(file.profiles[0].name, "Default");
        assert_eq!(file.profiles[0].folder, "Default");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_profile_already_named_default_keeps_its_folder() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-default-clash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("ce-automator")).unwrap();
        fs::create_dir_all(root.join("Default")).unwrap();
        fs::write(
            root.join("profiles.json"),
            r#"{"profiles":[{"id":"default","name":"ce-automator","folder":"ce-automator"},{"id":"default-2","name":"Default","folder":"Default"}]}"#,
        )
        .unwrap();
        fs::write(root.join("ce-automator").join("settings.json"), "{\"a\":1}").unwrap();
        fs::write(root.join("Default").join("settings.json"), "{\"b\":2}").unwrap();

        migrate_layout(&root, false).unwrap();

        assert_eq!(
            fs::read_to_string(root.join("ce-automator").join("settings.json")).unwrap(),
            "{\"a\":1}"
        );
        assert_eq!(
            fs::read_to_string(root.join("Default").join("settings.json")).unwrap(),
            "{\"b\":2}"
        );
        let file = registry(&root);
        assert_eq!(file.profiles[0].folder, "ce-automator");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_profile_delete_cannot_remove_the_registry() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-profile-guard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles")).unwrap();
        fs::write(root.join("profiles.json"), "{}").unwrap();

        let error =
            remove_profile_dir(&root.join("profiles").join(".."), "nope", &root).unwrap_err();
        assert!(error.contains("outside"));
        assert!(root.join("profiles.json").is_file());
        assert!(!profile_child_dir(&root, "default", &root));
        assert!(!safe_profile_id("default"));
        assert!(!safe_profile_id("../default"));
        assert!(safe_profile_id("work"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn profiles_move_into_the_sync_folder_and_leave_app_data() {
        let root =
            std::env::temp_dir().join(format!("ce-automator-sync-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let appdata = root.join("appdata");
        let sync = root.join("sync");
        fs::create_dir_all(appdata.join("profiles").join("work").join("extensions")).unwrap();
        fs::create_dir_all(appdata.join("extensions")).unwrap();
        fs::write(
            appdata.join("profiles.json"),
            r#"{"profiles":[{"id":"default","name":"ce-automator"},{"id":"work","name":"Work"}]}"#,
        )
        .unwrap();
        fs::write(appdata.join("sync-folder.json"), "{}").unwrap();
        for name in [
            "settings.json",
            "history.json",
            "bookmarks.json",
            "extensions.json",
        ] {
            fs::write(appdata.join(name), "{}").unwrap();
        }
        fs::write(appdata.join("extensions").join("manifest.json"), "{}").unwrap();
        fs::write(
            appdata.join("profiles").join("work").join("settings.json"),
            "{}",
        )
        .unwrap();

        super::transfer_appdata_to_sync(&appdata, &sync).unwrap();

        assert!(sync.join("profiles.json").is_file());
        assert!(sync.join("Default").join("settings.json").is_file());
        assert!(sync.join("Default").join("history.json").is_file());
        assert!(sync.join("Default").join("bookmarks.json").is_file());
        assert!(!sync.join("Default/extensions").exists());
        assert!(sync.join("Work").join("settings.json").is_file());
        assert!(!sync.join("profiles").exists());
        assert!(!appdata.join("settings.json").exists());
        assert!(!appdata.join("Default").exists());
        assert!(!appdata.join("Work").exists());
        assert!(!appdata.join("profiles.json").exists());
        assert!(!appdata.join("profiles").exists());
        assert!(appdata.join("sync-folder.json").is_file());

        super::transfer_sync_to_appdata(&sync, &appdata).unwrap();

        assert!(appdata.join("Default").join("settings.json").is_file());
        assert!(appdata.join("extensions/manifest.json").is_file());
        assert!(appdata.join("Work").join("settings.json").is_file());
        assert!(appdata.join("profiles.json").is_file());
        assert!(!sync.join("Default").exists());
        assert!(!sync.join("profiles.json").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
