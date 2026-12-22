//! Browser credentials have no file, environment or standalone DeskDrive fallback.
use super::*;
use crate::models::{ModelBundle, routing::synthesis};

pub const PROVIDERS: [&str; 5] = ["Gemini", "OpenAI", "DeepSeek", "Anthropic", "Cerebras"];
const UNAVAILABLE: &str = "Windows Credential Manager is unavailable or the entry is unreadable.";

pub fn secure_origin(raw: &str) -> Result<String, &'static str> {
    let url = crate::models::brain::transport::parse_endpoint(raw)
        .map_err(|_| "Use a base URL without credentials, query or fragment.")?;
    if !matches!(url.scheme(), "https" | "wss") || !url.has_host() {
        return Err("Credentials require HTTPS or WSS.");
    }
    Ok(url.origin().ascii_serialization())
}

// The first value is the only eligible official key. Empty means custom only.
pub fn destination(p: &ProfileConfig) -> Result<(&'static str, String), &'static str> {
    let endpoint = p.endpoint_url().map_err(|_| "Configure the model endpoint first.")?;
    let mut origin = secure_origin(endpoint)?;
    let (provider, expected) = match p.adapter.as_str() {
        "gemini-live" => ("Gemini", "wss://generativelanguage.googleapis.com"),
        "deepseek-chat" => ("DeepSeek", "https://api.deepseek.com"),
        "anthropic" => ("Anthropic", "https://api.anthropic.com"),
        "cerebras" => ("Cerebras", "https://api.cerebras.ai"),
        "openai-transcription" | "openai-transcribe" | "openai-stt"
            if matches!(p.model.as_deref(), Some("gpt-live-transcribe" | "gpt-realtime-whisper")) => {
                // Realtime converts its HTTPS base to WSS before opening the socket.
                if !origin.starts_with("https://") { return Err("Realtime requires an HTTPS base."); }
                origin = origin.replacen("https:", "wss:", 1);
                ("OpenAI", "wss://api.openai.com")
            }
        "openai-transcription" | "openai-transcribe" | "openai-stt" |
        "openai-compat" | "openai-responses" => ("OpenAI", "https://api.openai.com"),
        _ => ("", ""),
    };
    Ok((if origin == expected { provider } else { "" }, origin))
}

pub struct BrowserVault(String);

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

fn valid_slot(slot: &str) -> bool {
    PROVIDERS.contains(&slot) || slot.strip_prefix("custom:").is_some_and(|origin|
        origin.len() <= 512 && secure_origin(origin).as_deref() == Ok(origin))
}

impl BrowserVault {
    pub fn new(profile: &str) -> Result<Self, &'static str> {
        if profile.is_empty() || !profile.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Invalid browser profile.");
        }
        let env = if cfg!(debug_assertions) { "dev" } else { "release" };
        // Windows compares target names case-insensitively.
        let id: String = profile.bytes().map(|b| format!("{b:02x}")).collect();
        Ok(Self(format!("CE-Automator/{env}/{id}/DeskDrive/")))
    }

    fn target(&self, slot: &str) -> Result<Vec<u16>, &'static str> {
        if !valid_slot(slot) { return Err("Invalid provider or custom origin."); }
        Ok(wide(&format!("{}{slot}", self.0)))
    }

    pub fn save(&self, slot: &str, label: &str, value: String) -> Result<(), &'static str> {
        let key = Zeroizing::new(value);
        if label.trim().is_empty() || label.len() > 80 || label.chars().any(char::is_control) {
            return Err("Enter a short display name.");
        }
        write_named(&mut self.target(slot)?, &key, label.trim())
    }

    pub fn remove(&self, slot: &str) -> Result<(), &'static str> {
        delete(&self.target(slot)?)
    }

    pub fn entries(&self) -> Result<Vec<(String, String)>, &'static str> {
        let filter = wide(&format!("{}*", self.0));
        let mut count = 0;
        let mut list = std::ptr::null_mut();
        // Windows owns this array, its strings and blobs until the single CredFree.
        unsafe {
            if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut list) == 0 {
                return if GetLastError() == ERROR_NOT_FOUND { Ok(vec![]) } else { Err(UNAVAILABLE) };
            }
            let mut entries = vec![];
            for &ptr in std::slice::from_raw_parts(list, count as usize) {
                let entry = &*ptr;
                if !entry.CredentialBlob.is_null() {
                    std::slice::from_raw_parts_mut(entry.CredentialBlob, entry.CredentialBlobSize as usize).zeroize();
                }
                if entry.Type != CRED_TYPE_GENERIC { continue; }
                let string = |p: *const u16| {
                    if p.is_null() { return String::new(); }
                    let mut len = 0;
                    while *p.add(len) != 0 { len += 1; }
                    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
                };
                if let Some(slot) = string(entry.TargetName).strip_prefix(&self.0)
                    && valid_slot(slot) {
                    entries.push((slot.to_owned(), string(entry.UserName)));
                }
            }
            CredFree(list.cast());
            Ok(entries)
        }
    }

    fn required(&self, slot: &str) -> Result<Secret, &'static str> {
        read(&self.target(slot)?).map_err(|_| UNAVAILABLE)?
            .ok_or("Save the matching key in DeskDrive Credentials.")
    }

    pub(in crate::models::routing) fn resolve(&self, p: &ProfileConfig, binding: &str) -> Result<Option<Secret>, &'static str> {
        if matches!(p.adapter.as_str(), "disabled" | "direct" | "os" | "passthrough") {
            return Ok(None);
        }
        let slot = select(p, binding)?;
        slot.map(|s| self.required(&s)).transpose()
    }

    pub fn apply_speech(&self, prefs: &synthesis::Preferences, bundle: &mut ModelBundle, text_only: bool) -> Result<(), &'static str> {
        let key = if !text_only && prefs.provider == "openai-tts" {
            Some(std::mem::take(&mut self.required("OpenAI")?.0))
        } else { None };
        prefs.apply_with_key(bundle, text_only, key)
    }
}

fn select(p: &ProfileConfig, binding: &str) -> Result<Option<String>, &'static str> {
    let required = p.credential_env().is_some() || p.adapter == "aggregate";
    let (provider, origin) = match destination(p) {
        Ok(dest) => dest,
        Err(_) if binding.is_empty() && !required => return Ok(None),
        Err(e) => return Err(e),
    };
    if !binding.is_empty() {
        if !provider.is_empty() || binding.strip_prefix("custom:") != Some(origin.as_str()) {
            return Err("Reconfigure this credential for the current endpoint in DeskDrive Credentials.");
        }
        return Ok(Some(binding.into()));
    }
    if !provider.is_empty() { return Ok(Some(provider.into())); }
    if required { return Err("Authorize a custom key for this origin in DeskDrive Credentials."); }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "uses disposable profile-scoped Windows credentials"]
    fn scoped_lifecycle() {
        let vault = BrowserVault::new(&uuid::Uuid::new_v4().to_string()).unwrap();
        let other = BrowserVault::new(&uuid::Uuid::new_v4().to_string()).unwrap();
        assert!(vault.entries().unwrap().is_empty());
        for slot in PROVIDERS.into_iter().chain(["custom:https://example.invalid"]) {
            assert!(vault.required(slot).is_err());
            for dummy in ["dummy-A", "dummy-B"] {
                vault.save(slot, "Test", dummy.into()).unwrap();
                assert!(vault.required(slot).unwrap().0 == dummy);
                assert!(other.required(slot).is_err());
                assert_eq!(vault.entries().unwrap(), [(slot.into(), "Test".into())]);
            }
            vault.remove(slot).unwrap();
            assert!(vault.entries().unwrap().is_empty());
        }
    }
    #[test]
    fn browser_origin_policy() {
        for (adapter, name) in [("gemini-live","Gemini"),("openai-compat","OpenAI"),("deepseek-chat","DeepSeek"),("anthropic","Anthropic"),("cerebras","Cerebras")] {
            let mut p = ProfileConfig::new(adapter);
            assert_eq!(select(&p, "").unwrap().as_deref(), Some(name));
            assert!(select(&p, "deskdrive.gemini").is_err());
            for url in ["https://api.openai.com.evil.test", "https://api.openai.com:8443", "http://localhost", "ws://localhost"] {
                p.endpoint = Some(url.into());
                assert!(select(&p, "").is_err() || select(&p, "").unwrap().is_none());
                assert!(select(&p, "custom:https://example.test").is_err());
            }
        }
        let mut p = ProfileConfig::new("aggregate");
        for origin in ["https://example.test", "wss://example.test:8443"] {
            p.endpoint = Some(format!("{origin}/v1"));
            assert!(select(&p, &format!("custom:{origin}")).is_ok());
            assert!(select(&p, "custom:https://other.test").is_err());
        }
        for url in ["https://user@example.test", "https://example.test/?key=x", "https://example.test/#x", "http://localhost", "ws://localhost"] {
            assert!(secure_origin(url).is_err());
        }
        assert_ne!(BrowserVault::new("A").unwrap().0, BrowserVault::new("a").unwrap().0);
        assert!(BrowserVault::new("../").is_err());
    }
}
