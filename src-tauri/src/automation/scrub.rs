//! Secret and PII scrubbing for text leaving the browser toward models, logs, or exports.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

const MIN_VAULT_SECRET_LEN: usize = 4;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScrubReport {
    pub redactions: usize,
    pub categories: Vec<String>,
}

impl ScrubReport {
    fn record(&mut self, category: &str, count: usize) {
        if count == 0 {
            return;
        }
        self.redactions += count;
        if !self.categories.iter().any(|item| item == category) {
            self.categories.push(category.to_string());
        }
    }
}

/// Scrubs vault secrets, auth headers, JWTs, API keys, sensitive URL params,
/// basic-auth URLs, and local user home paths from `input`.
pub fn scrub_text(input: &str, vault_values: &[String]) -> (String, ScrubReport) {
    let mut report = ScrubReport::default();
    let mut current = input.to_string();

    let (next, count) = redact_vault_values(&current, vault_values);
    report.record("vault_secret", count);
    current = next;

    let (next, count) = redact_basic_auth(&current);
    report.record("basic_auth", count);
    current = next;

    let (next, count) = redact_headers(&current);
    report.record("header", count);
    current = next;

    let (next, count) = redact_jwts(&current);
    report.record("jwt", count);
    current = next;

    let (next, count) = redact_api_keys(&current);
    report.record("api_key", count);
    current = next;

    let (next, count) = redact_url_params(&current);
    report.record("url_param", count);
    current = next;

    let (next, count) = redact_local_paths(&current);
    report.record("local_path", count);
    current = next;

    (current, report)
}

/// Resolves all stored vault secrets for `app` (without logging them) and scrubs `input`.
pub fn scrub_with_app(app: &AppHandle, input: &str) -> (String, ScrubReport) {
    let mut vault_values = Vec::new();
    for name in crate::secrets::vault_names(app) {
        if let Ok(Some(value)) = crate::secrets::vault_resolve(app, &name)
            && !value.is_empty()
        {
            vault_values.push(value);
        }
    }
    scrub_text(input, &vault_values)
}

/// Verifies that none of the provided vault secrets (with length >= 4) remain in `text`.
pub fn assert_clean(text: &str, vault_values: &[String]) -> Result<(), String> {
    for secret in vault_values {
        if secret.len() >= MIN_VAULT_SECRET_LEN && text.contains(secret.as_str()) {
            return Err("Text still contains a vault secret after scrubbing.".to_string());
        }
    }
    Ok(())
}

/// Builds a `{{secret:<host>-password}}` placeholder from `url`, falling back to
/// `{{secret:site-password}}` when no HTTP(S) host is available.
pub fn password_secret_placeholder(url: &str) -> String {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let raw_host = if lower.starts_with("http://") || lower.starts_with("https://") {
        crate::settings::sleep_site_key(trimmed)
    } else {
        String::new()
    };
    let clean: String = raw_host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    // `clean_secret_name` caps secret names at 64 chars; reserve 9 chars for `-password`.
    let max_host = 64 - "-password".len();
    let host: String = clean.chars().take(max_host).collect();
    let host = host.trim_matches(|c| c == '.' || c == '-');
    if host.is_empty() {
        "{{secret:site-password}}".to_string()
    } else {
        format!("{{{{secret:{host}-password}}}}")
    }
}

fn redact_vault_values(input: &str, vault_values: &[String]) -> (String, usize) {
    let mut secrets: Vec<&str> = vault_values
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty() && s.len() >= MIN_VAULT_SECRET_LEN)
        .collect();
    if secrets.is_empty() {
        return (input.to_string(), 0);
    }
    secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    secrets.dedup();

    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if let Some(matched) = secrets.iter().find(|s| rest.starts_with(*s)) {
            out.push_str("[REDACTED_SECRET]");
            i += matched.len();
            count += 1;
        } else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    (out, count)
}

fn is_scheme_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
}

fn redact_basic_auth(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] == b"://" {
            // Verify there is a valid URL scheme immediately before `://`.
            let mut s = i;
            while s > last && is_scheme_char(bytes[s - 1]) {
                s -= 1;
            }
            if s < i && bytes[s].is_ascii_alphabetic() {
                let auth_start = i + 3;
                let mut j = auth_start;
                let mut at_pos = None;
                let mut has_colon = false;
                while j < bytes.len() {
                    let b = bytes[j];
                    if matches!(
                        b,
                        b'/' | b'?'
                            | b'#'
                            | b' '
                            | b'\t'
                            | b'\r'
                            | b'\n'
                            | b'"'
                            | b'\''
                            | b'<'
                            | b'>'
                            | b')'
                            | b']'
                            | b'`'
                    ) {
                        break;
                    }
                    if b == b'@' {
                        at_pos = Some(j);
                        break;
                    }
                    if b == b':' {
                        has_colon = true;
                    }
                    j += 1;
                }
                if let Some(at) = at_pos
                    && has_colon
                    && at > auth_start
                    && &input[auth_start..at] != "[REDACTED]"
                {
                    out.push_str(&input[last..auth_start]);
                    out.push_str("[REDACTED]");
                    last = at;
                    i = at + 1;
                    count += 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

fn is_header_boundary(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && !matches!(bytes[pos - 1], b'-' | b'_'))
}

fn eq_ignore_ascii_case_at(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    bytes
        .get(pos..pos + needle.len())
        .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
}

fn skip_hspace(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    pos
}

fn redact_headers(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i < bytes.len() {
        if !is_header_boundary(bytes, i) {
            i += 1;
            continue;
        }

        if eq_ignore_ascii_case_at(bytes, i, b"authorization:") {
            let after_colon = skip_hspace(bytes, i + "authorization:".len());
            if eq_ignore_ascii_case_at(bytes, after_colon, b"bearer") {
                let after_bearer = after_colon + "bearer".len();
                if after_bearer < bytes.len() && matches!(bytes[after_bearer], b' ' | b'\t') {
                    let val_start = skip_hspace(bytes, after_bearer);
                    let mut val_end = val_start;
                    while val_end < bytes.len()
                        && !matches!(
                            bytes[val_end],
                            b'\r' | b'\n' | b' ' | b'\t' | b'"' | b'\'' | b'`' | b',' | b';'
                        )
                    {
                        val_end += 1;
                    }
                    if val_end > val_start && !input[val_start..val_end].starts_with("[REDACTED") {
                        out.push_str(&input[last..val_start]);
                        out.push_str("[REDACTED]");
                        last = val_end;
                        i = val_end;
                        count += 1;
                        continue;
                    }
                }
            }
        } else {
            let header_len = if eq_ignore_ascii_case_at(bytes, i, b"set-cookie:") {
                Some(("set-cookie:".len(), false))
            } else if eq_ignore_ascii_case_at(bytes, i, b"cookie:") {
                Some(("cookie:".len(), false))
            } else if eq_ignore_ascii_case_at(bytes, i, b"x-api-key:") {
                Some(("x-api-key:".len(), true))
            } else {
                None
            };

            if let Some((len, single_token)) = header_len {
                let opening_quote =
                    (i > 0 && matches!(bytes[i - 1], b'"' | b'\'')).then(|| bytes[i - 1]);
                let val_start = skip_hspace(bytes, i + len);
                let mut val_end = val_start;
                while val_end < bytes.len() {
                    let b = bytes[val_end];
                    if matches!(b, b'\r' | b'\n') {
                        break;
                    }
                    if single_token && matches!(b, b' ' | b'\t' | b'"' | b'\'' | b'`' | b',' | b';')
                    {
                        break;
                    }
                    if let Some(q) = opening_quote
                        && b == q
                        && (val_end == val_start || bytes[val_end - 1] != b'\\')
                    {
                        break;
                    }
                    val_end += 1;
                }
                while val_end > val_start && matches!(bytes[val_end - 1], b' ' | b'\t') {
                    val_end -= 1;
                }
                if val_end > val_start && !input[val_start..val_end].starts_with("[REDACTED") {
                    out.push_str(&input[last..val_start]);
                    out.push_str("[REDACTED]");
                    last = val_end;
                    i = val_end;
                    count += 1;
                    continue;
                }
            }
        }

        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

fn is_jwt_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn redact_jwts(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] == b"eyJ" && (i == 0 || !is_jwt_char(bytes[i - 1])) {
            let mut p = i + 3;
            let s1_start = p;
            while p < bytes.len() && is_jwt_char(bytes[p]) {
                p += 1;
            }
            if p > s1_start && p < bytes.len() && bytes[p] == b'.' {
                p += 1;
                let s2_start = p;
                while p < bytes.len() && is_jwt_char(bytes[p]) {
                    p += 1;
                }
                if p > s2_start && p < bytes.len() && bytes[p] == b'.' {
                    p += 1;
                    let s3_start = p;
                    while p < bytes.len() && is_jwt_char(bytes[p]) {
                        p += 1;
                    }
                    if p > s3_start && (p == bytes.len() || !is_jwt_char(bytes[p])) {
                        out.push_str(&input[last..i]);
                        out.push_str("[REDACTED_JWT]");
                        last = p;
                        i = p;
                        count += 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

const API_KEY_PREFIXES: &[&[u8]] = &[
    b"github_pat_",
    b"sk-ant-",
    b"xoxb_",
    b"xoxb-",
    b"ghp_",
    b"AIza",
    b"AKIA",
    b"sk-",
];

fn redact_api_keys(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i < bytes.len() {
        if i == 0 || !is_jwt_char(bytes[i - 1]) {
            if let Some(prefix) = API_KEY_PREFIXES
                .iter()
                .find(|p| bytes.get(i..i + p.len()) == Some(*p))
            {
                let mut end = i + prefix.len();
                while end < bytes.len() && is_jwt_char(bytes[end]) {
                    end += 1;
                }
                if end - (i + prefix.len()) >= 4 {
                    out.push_str(&input[last..i]);
                    out.push_str("[REDACTED_API_KEY]");
                    last = end;
                    i = end;
                    count += 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

const SENSITIVE_QUERY_PARAMS: &[&[u8]] = &[
    b"api_key=",
    b"password=",
    b"session=",
    b"apikey=",
    b"secret=",
    b"token=",
    b"auth=",
    b"sig=",
    b"jwt=",
];

fn redact_url_params(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i < bytes.len() {
        if matches!(bytes[i], b'?' | b'&') {
            let key_start = i + 1;
            if let Some(param) = SENSITIVE_QUERY_PARAMS
                .iter()
                .find(|p| eq_ignore_ascii_case_at(bytes, key_start, p))
            {
                let val_start = key_start + param.len();
                let mut val_end = val_start;
                while val_end < bytes.len()
                    && !matches!(
                        bytes[val_end],
                        b'&' | b'#'
                            | b' '
                            | b'\t'
                            | b'\r'
                            | b'\n'
                            | b'"'
                            | b'\''
                            | b'<'
                            | b'>'
                            | b')'
                            | b']'
                            | b'`'
                    )
                {
                    val_end += 1;
                }
                if val_end > val_start && !input[val_start..val_end].starts_with("[REDACTED") {
                    out.push_str(&input[last..val_start]);
                    out.push_str("[REDACTED]");
                    last = val_end;
                    i = val_end;
                    count += 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

fn is_path_user_char(b: u8) -> bool {
    !matches!(
        b,
        b'/' | b'\\'
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
            | b'"'
            | b'\''
            | b'<'
            | b'>'
            | b'|'
            | b':'
            | b'*'
            | b'?'
    )
}

fn redact_local_paths(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;
    let mut last = 0;

    while i < bytes.len() {
        // Windows: `<Drive>:\Users\<name>\` (or forward-slash variant `<Drive>:/Users/<name>/`).
        if i + 9 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && matches!(bytes[i + 2], b'\\' | b'/')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let sep = bytes[i + 2];
            if eq_ignore_ascii_case_at(bytes, i + 3, b"users") && bytes.get(i + 8) == Some(&sep) {
                let user_start = i + 9;
                let mut user_end = user_start;
                while user_end < bytes.len() && is_path_user_char(bytes[user_end]) {
                    user_end += 1;
                }
                if user_end > user_start
                    && bytes.get(user_end) == Some(&sep)
                    && &input[user_start..user_end] != "[USER]"
                {
                    out.push_str(&input[last..user_start]);
                    out.push_str("[USER]");
                    last = user_end;
                    i = user_end + 1;
                    count += 1;
                    continue;
                }
            }
        }

        // macOS / Unix: `/Users/<name>/`.
        if bytes[i] == b'/'
            && eq_ignore_ascii_case_at(bytes, i, b"/users/")
            && (i == 0
                || !bytes[i - 1].is_ascii_alphanumeric()
                || (i >= 7 && &bytes[i - 7..i] == b"file://"))
        {
            let user_start = i + "/Users/".len();
            let mut user_end = user_start;
            while user_end < bytes.len() && is_path_user_char(bytes[user_end]) {
                user_end += 1;
            }
            if user_end > user_start
                && bytes.get(user_end) == Some(&b'/')
                && &input[user_start..user_end] != "[USER]"
            {
                out.push_str(&input[last..user_start]);
                out.push_str("[USER]");
                last = user_end;
                i = user_end + 1;
                count += 1;
                continue;
            }
        }

        i += 1;
    }

    out.push_str(&input[last..]);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_vault_plaintext_and_short_values_are_ignored() {
        let vault = vec![
            "super-secret-pass-42".to_string(),
            "abc".to_string(), // len < 4, ignored
        ];
        let (out, report) = scrub_text(
            "password=super-secret-pass-42 and short=abc and again super-secret-pass-42",
            &vault,
        );
        assert_eq!(
            out,
            "password=[REDACTED_SECRET] and short=abc and again [REDACTED_SECRET]"
        );
        assert_eq!(report.redactions, 2);
        assert_eq!(report.categories, vec!["vault_secret"]);
    }

    #[test]
    fn redacts_jwt_tokens() {
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let input = format!("token is {jwt}.");
        let (out, report) = scrub_text(&input, &[]);
        assert_eq!(out, "token is [REDACTED_JWT].");
        assert_eq!(report.redactions, 1);
        assert_eq!(report.categories, vec!["jwt"]);
    }

    #[test]
    fn redacts_auth_cookie_and_api_key_headers() {
        let input = "Authorization: Bearer my-secret-token-123\nCookie: sid=abc; theme=dark\nSet-Cookie: sid=xyz; HttpOnly\nx-api-key: key_98765\n";
        let (out, report) = scrub_text(input, &[]);
        assert_eq!(
            out,
            "Authorization: Bearer [REDACTED]\nCookie: [REDACTED]\nSet-Cookie: [REDACTED]\nx-api-key: [REDACTED]\n"
        );
        assert_eq!(report.redactions, 4);
        assert_eq!(report.categories, vec!["header"]);
    }

    #[test]
    fn redacts_api_key_prefixes_without_false_positives() {
        let input = "openai=sk-proj12345 anthropic=sk-ant-api03-abcdef gh=ghp_abc12345 pat=github_pat_11AAbbCC slack=xoxb-12345-abc x2=xoxb_99999 goog=AIzaSyA123456 aws=AKIAIOSFODNN7EXAMPLE task-1234 disk-5678";
        let (out, report) = scrub_text(input, &[]);
        assert_eq!(
            out,
            "openai=[REDACTED_API_KEY] anthropic=[REDACTED_API_KEY] gh=[REDACTED_API_KEY] pat=[REDACTED_API_KEY] slack=[REDACTED_API_KEY] x2=[REDACTED_API_KEY] goog=[REDACTED_API_KEY] aws=[REDACTED_API_KEY] task-1234 disk-5678"
        );
        assert_eq!(report.redactions, 8);
        assert_eq!(report.categories, vec!["api_key"]);
    }

    #[test]
    fn redacts_sensitive_query_params() {
        let input = "https://example.com/cb?code=ok&token=tok_123&api_key=k1&apikey=k2&auth=a1&sig=s1&session=ses1&jwt=j1&password=pw1&secret=sec1#done";
        let (out, report) = scrub_text(input, &[]);
        assert_eq!(
            out,
            "https://example.com/cb?code=ok&token=[REDACTED]&api_key=[REDACTED]&apikey=[REDACTED]&auth=[REDACTED]&sig=[REDACTED]&session=[REDACTED]&jwt=[REDACTED]&password=[REDACTED]&secret=[REDACTED]#done"
        );
        assert_eq!(report.redactions, 9);
        assert_eq!(report.categories, vec!["url_param"]);
    }

    #[test]
    fn redacts_basic_auth_in_urls() {
        let input = "fetch https://alice:s3cr3t@api.example.com/v1/items?ok=1 and https://example.com/@alice";
        let (out, report) = scrub_text(input, &[]);
        assert_eq!(
            out,
            "fetch https://[REDACTED]@api.example.com/v1/items?ok=1 and https://example.com/@alice"
        );
        assert_eq!(report.redactions, 1);
        assert_eq!(report.categories, vec!["basic_auth"]);
    }

    #[test]
    fn redacts_windows_and_macos_home_paths() {
        let input = r#"win=C:\Users\Connor\Documents\key.txt mac=/Users/alice/.ssh/id_rsa"#;
        let (out, report) = scrub_text(input, &[]);
        assert_eq!(
            out,
            r#"win=C:\Users\[USER]\Documents\key.txt mac=/Users/[USER]/.ssh/id_rsa"#
        );
        assert_eq!(report.redactions, 2);
        assert_eq!(report.categories, vec!["local_path"]);
    }

    #[test]
    fn assert_clean_checks_vault_values() {
        let vault = vec!["my-vault-password".to_string(), "xy".to_string()];
        assert!(assert_clean("clean output with xy", &vault).is_ok());
        assert!(assert_clean("leaked my-vault-password here", &vault).is_err());
        let (scrubbed, _) = scrub_text("leaked my-vault-password here", &vault);
        assert!(assert_clean(&scrubbed, &vault).is_ok());
    }

    #[test]
    fn builds_password_secret_placeholder_from_url() {
        assert_eq!(
            password_secret_placeholder("https://www.github.com/login"),
            "{{secret:github.com-password}}"
        );
        assert_eq!(
            password_secret_placeholder("about:blank"),
            "{{secret:site-password}}"
        );
        assert_eq!(password_secret_placeholder(""), "{{secret:site-password}}");
    }
}
