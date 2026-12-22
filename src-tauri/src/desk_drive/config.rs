use deskdrive::models::{
    ModelBundle,
    routing::{self, RoutingConfig, synthesis},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tauri::AppHandle;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub routes: String,
    pub credentials: BTreeMap<String, String>,
    pub microphone: String,
    pub text_only: bool,
    pub synthesis: String,
    pub voice: String,
    pub speech_model: String,
    pub speech_endpoint: String,
    pub scale: u32,
    pub offset: u32,
    pub bottom: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            routes: include_str!("routes.toml").into(),
            credentials: Default::default(),
            microphone: String::new(),
            text_only: false,
            synthesis: String::new(),
            voice: "alloy".into(),
            speech_model: "gpt-4o-mini-tts".into(),
            speech_endpoint: "http://127.0.0.1:8880/v1".into(),
            scale: 100,
            offset: 24,
            bottom: false,
        }
    }
}
pub fn read_config<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Config, D::Error> {
    let data = serde_json::Value::deserialize(d)?;
    let mut cfg = Config::default();
    if let Some(map) = data.as_object() {
        let mut value = serde_json::to_value(&cfg).unwrap();
        for (key, item) in map {
            if let Some(slot) = value.get_mut(key) {
                let old = slot.clone();
                *slot = item.clone();
                if let Ok(next) = serde_json::from_value(value.clone()) {
                    cfg = next
                } else {
                    value[key] = old
                }
            }
        }
    }
    cfg.scale = cfg.scale.clamp(75, 150);
    cfg.offset = cfg.offset.min(500);
    if !matches!(
        cfg.synthesis.as_str(),
        "" | "disabled" | "local-tts" | "openai-tts"
    ) {
        cfg.synthesis.clear()
    }
    Ok(cfg)
}
impl Config {
    pub fn validate_storage(&self) -> Result<(), String> {
        let routes = RoutingConfig::from_toml_str(&self.routes).map_err(|e|e.to_string())?;
        for endpoint in routes.profiles.values().filter_map(|p| p.endpoint.as_ref()).chain([&self.speech_endpoint]) {
            let url = tauri::Url::parse(endpoint).map_err(|_| "Invalid DeskDrive endpoint")?;
            if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
                return Err("Use a base endpoint without credentials or query parameters. Select credentials from the vault.".into());
            }
        }
        Ok(())
    }
    pub fn models(&self, _app: &AppHandle) -> Result<(RoutingConfig, ModelBundle), String> {
        self.validate_storage()?;
        let mut routes = RoutingConfig::from_toml_str(&self.routes).map_err(|e| e.to_string())?;
        if self.text_only {
            routes.routing.speech = "disabled".into()
        }
        if crate::guest::active() { return Err("DeskDrive is unavailable in guest mode.".into()); }
        let vault = routing::vault::BrowserVault::new(&crate::profiles::active_id())?;
        let mut bundle = routing::browser_models(&routes, &vault, &self.credentials).map_err(|e| e.to_string())?;
        if !self.text_only && !bundle.capabilities.speech_input {
            return Err("Select a speech route or enable text only.".into());
        }
        let speech = synthesis::Preferences {
            provider: self.synthesis.clone(),
            model: self.speech_model.clone(),
            voice: self.voice.clone(),
            endpoint: self.speech_endpoint.clone(),
            local_model: self.speech_model.clone(),
            local_voice: self.voice.clone(),
        };
        vault.apply_speech(&speech, &mut bundle, self.text_only)?;
        Ok((routes, bundle))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_parse() {
        RoutingConfig::from_toml_str(&Config::default().routes).unwrap();
    }
    #[test]
    fn legacy_names_are_preserved_but_do_not_authorize_keys() {
        let data = serde_json::json!({"credentials":{"live":"deskdrive.gemini"}, "scale":111});
        let config = read_config(data).unwrap();
        assert_eq!(config.scale, 111);
        let routes = RoutingConfig::from_toml_str(&config.routes).unwrap();
        let vault = routing::vault::BrowserVault::new("test").unwrap();
        assert!(routing::browser_models(&routes, &vault, &config.credentials).is_err());
    }
    #[test]
    fn older_profile() {
        let settings: crate::settings::BrowserSettings =
            serde_json::from_str(r#"{"homePage":"https://example.org"}"#).unwrap();
        assert_eq!(settings.desk_drive, Config::default());
        let settings: crate::settings::BrowserSettings = serde_json::from_str(
            r#"{"deskDive":{"scale":"bad","offset":31,"synthesis":"retired"}}"#,
        )
        .unwrap();
        assert_eq!(settings.desk_drive.offset, 31);
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["deskDrive"]["offset"], 31);
        assert!(saved.get("deskDive").is_none());
        assert_eq!(settings.desk_drive.scale, 100);
        assert_eq!(settings.desk_drive.synthesis, "");
    }
}
