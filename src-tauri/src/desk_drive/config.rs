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
    pub targeting: deskdrive::resolver::Settings,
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
    pub focus_border: bool,
    pub focus_border_width: u32,
    pub focus_border_color: String,
    pub bottom: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            targeting: Default::default(),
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
            focus_border: true,
            focus_border_width: 3,
            focus_border_color: "#8250e7".into(),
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
    cfg.targeting.automation_ms = cfg.targeting.automation_ms.clamp(50, 1500);
    cfg.scale = cfg.scale.clamp(75, 150);
    cfg.offset = cfg.offset.min(500);
    cfg.focus_border_width = cfg.focus_border_width.clamp(1, 12);
    let color = &cfg.focus_border_color;
    if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|c| c.is_ascii_hexdigit()) {
        cfg.focus_border_color = Config::default().focus_border_color;
    }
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
        self.targeting.validate()?;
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
    fn targeting_defaults_preserve_routes_and_current_preferences() {
        let old = read_config(serde_json::json!({"routes":"custom","offset":31})).unwrap();
        assert_eq!(old.routes, "custom");
        assert_eq!(old.targeting, deskdrive::resolver::Settings::default());
        let custom = read_config(serde_json::json!({"routes":"custom","targeting":{
            "automationMs":700,"ocr":false,"model":"fixture","endpoint":"http://127.0.0.1:8080/v1"
        }})).unwrap();
        assert!(!custom.targeting.ocr);
        assert!(!custom.targeting.allow_remote);
        assert_eq!(custom.targeting.automation_ms,700);
        assert_eq!(custom, read_config(serde_json::to_value(&custom).unwrap()).unwrap());
    }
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
    fn focus_border_settings() {
        let old = read_config(serde_json::json!({"offset": 31})).unwrap();
        assert_eq!(old.offset, 31);
        assert!(old.focus_border);
        assert_eq!(old.focus_border_color, "#8250e7");
        assert_eq!(old.focus_border_width, 3);
        let custom = read_config(serde_json::json!({
            "focusBorder": false, "focusBorderColor": "#ABC123", "focusBorderWidth": 7
        })).unwrap();
        assert!(!custom.focus_border);
        assert_eq!(custom.focus_border_color, "#ABC123");
        assert_eq!(custom.focus_border_width, 7);
        assert_eq!(read_config(serde_json::to_value(&custom).unwrap()).unwrap(), custom);
        let invalid = read_config(serde_json::json!({
            "focusBorderColor": "invalid", "focusBorderWidth": 99, "scale": 115
        })).unwrap();
        assert_eq!(invalid.focus_border_color, "#8250e7");
        assert_eq!(invalid.focus_border_width, 12);
        assert_eq!(invalid.scale, 115);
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
