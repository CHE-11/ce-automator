use deskdrive::models::routing::{RoutingConfig, vault::{BrowserVault, destination, secure_origin}};
use serde_json::{Value, json};
use tauri::{AppHandle, Webview};

fn authorized(app: &AppHandle, view: &Webview) -> Result<BrowserVault, String> {
    if crate::guest::active() || !view.label().starts_with("tab-")
        || view.url().ok() != Some(crate::paths::internal_url(app, "desk-drive")) {
        return Err("Open DeskDrive settings to manage keys.".into());
    }
    Ok(BrowserVault::new(&crate::profiles::active_id())?)
}

#[tauri::command]
pub async fn desk_drive_credentials(app: AppHandle, webview: Webview, routes: String) -> Result<Value,String> {
    let vault = authorized(&app, &webview)?;
    let entries = vault.entries()?;
    let profiles = RoutingConfig::from_toml_str(&routes).ok().map(|config|
        config.profiles.into_iter().map(|(role, p)| {
            let (provider, origin) = destination(&p).unwrap_or_default();
            json!({"role":role, "adapter":p.adapter, "provider":provider, "origin":origin,
                "required":p.credential_env().is_some() || p.adapter == "aggregate"})
        }).collect::<Vec<_>>()
    );
    Ok(json!({"entries":entries, "profiles":profiles}))
}

#[tauri::command]
pub async fn save_desk_drive_key(app: AppHandle, webview: Webview, slot: String, label: String, key: String, approved_origin: Option<String>) -> Result<(),String> {
    let vault = authorized(&app, &webview)?;
    if let Some(origin) = slot.strip_prefix("custom:") {
        if approved_origin.as_deref() != Some(origin) || secure_origin(origin)? != origin {
            return Err("Confirm the exact secure origin first.".into());
        }
    }
    vault.save(&slot, &label, key).map_err(String::from)
}

#[tauri::command]
pub async fn remove_desk_drive_key(app: AppHandle, webview: Webview, slot: String) -> Result<(),String> {
    authorized(&app, &webview)?.remove(&slot).map_err(String::from)
}

pub fn delete_profile(id: &str) -> Result<(),String> {
    let vault = BrowserVault::new(id)?;
    for (slot, _) in vault.entries()? {
        vault.remove(&slot)?;
    }
    Ok(())
}
