//! Per-user, non-roaming generic credentials. Only routing receives raw values.
use super::{ProfileConfig, Secret, Url, env_secret, file_secret};
use windows_sys::Win32::{
    Foundation::{ERROR_NOT_FOUND, GetLastError},
    Security::Credentials::{
        CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
        CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW,
    },
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Gemini,
    OpenAi,
    DeepSeek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Windows,
    Environment,
    File,
    Missing,
    Unavailable,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Gemini, Self::OpenAi, Self::DeepSeek];

    pub fn variable(self) -> &'static str {
        match self {
            Self::Gemini => "GEMINI_API_KEY",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
        }
    }

    pub fn from_variable(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.variable() == name)
    }

    // A custom TOML profile may name a standard environment variable. That
    // alone does not authorize sending a Windows credential to a new origin.
    pub(super) fn accepts(self, profile: &ProfileConfig) -> bool {
        let default = ProfileConfig::new(&profile.adapter);
        if default.credential_env() != Some(self.variable()) {
            return false;
        }
        match (
            profile.endpoint_url().ok().and_then(|s| Url::parse(s).ok()),
            default.endpoint_url().ok().and_then(|s| Url::parse(s).ok()),
        ) {
            (Some(actual), Some(expected)) => {
                actual.origin() == expected.origin()
                    && actual.username().is_empty()
                    && actual.password().is_none()
            }
            _ => false,
        }
    }

    fn target(self) -> Vec<u16> {
        format!("DeskDive/{}", self.variable())
            .encode_utf16()
            .chain([0])
            .collect()
    }

    pub(super) fn resolve(self) -> (Source, Option<Secret>) {
        let stored = read(&self.target());
        if let Ok(Some(key)) = stored {
            return (Source::Windows, Some(key));
        }
        if let Some(key) = env_secret(self.variable()) {
            return (Source::Environment, Some(key));
        }
        if let Some(key) = file_secret(self.variable()) {
            return (Source::File, Some(key));
        }
        (
            if stored.is_err() {
                Source::Unavailable
            } else {
                Source::Missing
            },
            None,
        )
    }

    pub fn source(self) -> Source {
        self.resolve().0
    }

    pub fn save(self, value: &str) -> Result<(), &'static str> {
        write(&mut self.target(), value)
    }

    pub fn remove(self) -> Result<(), &'static str> {
        delete(&self.target())
    }
}

fn validate(value: &str) -> Result<&str, &'static str> {
    let key = value.trim();
    if key.is_empty() || !key.bytes().all(|c| c.is_ascii_graphic()) {
        return Err("Enter one API key without spaces or line breaks.");
    }
    if key.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize / 2 {
        return Err("This key exceeds the Windows credential size limit.");
    }
    Ok(key)
}

fn write(target: &mut [u16], value: &str) -> Result<(), &'static str> {
    write_named(target, value, "DeskDrive")
}

fn write_named(target: &mut [u16], value: &str, label: &str) -> Result<(), &'static str> {
    let mut blob = Zeroizing::new(validate(value)?.encode_utf16().collect::<Vec<_>>());
    let mut user: Vec<_> = label.encode_utf16().chain([0]).collect();
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        TargetName: target.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: (blob.len() * 2) as u32,
        CredentialBlob: blob.as_mut_ptr().cast(),
        ..Default::default()
    };
    // The NUL-terminated names and counted UTF-16 blob live through the call.
    if unsafe { CredWriteW(&entry, 0) } == 0 {
        return Err("Windows Credential Manager could not save this key.");
    }
    Ok(())
}

fn read(target: &[u16]) -> Result<Option<Secret>, ()> {
    let mut entry = std::ptr::null_mut();
    // CredReadW returns one allocation owned by the caller until CredFree.
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut entry) } == 0 {
        return if unsafe { GetLastError() } == ERROR_NOT_FOUND {
            Ok(None)
        } else {
            Err(())
        };
    }
    let result = unsafe {
        let size = (*entry).CredentialBlobSize as usize;
        let data = (*entry).CredentialBlob;
        if data.is_null() || size == 0 || size > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            Err(())
        } else {
            let bytes = std::slice::from_raw_parts_mut(data, size);
            let decoded = decode(bytes);
            bytes.zeroize();
            decoded.map(Some)
        }
    };
    unsafe { CredFree(entry.cast()) };
    result
}

fn decode(bytes: &[u8]) -> Result<Secret, ()> {
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty()
        || !pairs
            .iter()
            .all(|[lo, hi]| *hi == 0 && lo.is_ascii_graphic())
    {
        return Err(());
    }
    Ok(Secret(pairs.iter().map(|p| char::from(p[0])).collect()))
}

fn delete(target: &[u16]) -> Result<(), &'static str> {
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && unsafe { GetLastError() } != ERROR_NOT_FOUND
    {
        return Err("Windows Credential Manager could not remove this key.");
    }
    Ok(())
}

mod browser;
pub use browser::{BrowserVault, destination, secure_origin};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_matching_provider_origins_receive_windows_keys() {
        for (provider, adapter) in [
            (Provider::OpenAi, "openai-compat"),
            (Provider::OpenAi, "openai-transcribe"),
            (Provider::Gemini, "gemini-live"),
            (Provider::DeepSeek, "deepseek-chat"),
        ] {
            let mut p = ProfileConfig::new(adapter);
            assert!(provider.accepts(&p));
            for url in [
                "http://api.openai.com/v1",
                "https://api.openai.com:444/v1",
                "https://api.openai.com.example.org",
                "http://localhost:9000",
                "https://user@api.openai.com",
            ] {
                p.endpoint = Some(url.into());
                assert!(!provider.accepts(&p));
            }
        }
        assert!(!Provider::Gemini.accepts(&ProfileConfig::new("openai-compat")));
        assert!(!Provider::OpenAi.accepts(&ProfileConfig::new("ollama")));
    }

    #[test]
    fn validation_errors_do_not_contain_input() {
        for invalid in [
            "",
            "  ",
            "fake key",
            "fake\nsecond",
            "bad\0value",
            &"a".repeat(1300),
        ] {
            assert!(validate(invalid).is_err());
        }
        assert_eq!(validate("  sample-123\r\n").unwrap(), "sample-123");
        assert!(decode(&[65, 0, 3]).is_err());
        assert!(decode(&[65, 1]).is_err());
    }

    #[test]
    #[ignore = "writes only to a disposable Windows credential target"]
    fn credential_round_trip() {
        let mut target: Vec<_> = format!("DeskDrive-Test/{}", uuid::Uuid::new_v4())
            .encode_utf16()
            .chain([0])
            .collect();
        assert!(read(&target).unwrap().is_none());
        for value in ["demo-first", "demo-second"] {
            write(&mut target, value).unwrap();
            let stored = read(&target).unwrap().unwrap();
            assert!(stored.0 == value);
            assert_eq!(format!("{stored:?}"), "[REDACTED]");
        }
        delete(&target).unwrap();
        assert!(read(&target).unwrap().is_none());
    }
}
