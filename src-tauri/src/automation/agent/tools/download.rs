//! Direct public file links. Authenticated exports stay in the page's download flow.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use serde_json::{Value, json};
use tauri::Manager;
use url::Url;

use super::{
    Ctx, Done, Kind, Tool, arg_str, gate, halt, object, page_gate, runs, site_gate, step, tool,
};
use crate::automation::policy;
use crate::{downloads, files, settings};

const LIMIT: u64 = 512 * 1024 * 1024;

pub(super) fn spec() -> Tool {
    tool(
        "download_file",
        "Download a public HTTP(S) file to Windows Downloads and show it in this run's Downloads dropdown. Use a direct link, not a webpage. For signed-in exports click the site's download button instead. Limit 512 MiB.",
        object(
            json!({
                "url": { "type": "string", "description": "Direct file URL from the user or a permitted page." },
                "name": { "type": "string", "description": "Optional filename with extension, without a folder." }
            }),
            &["url"],
        ),
        Kind::Meta,
        false,
        download_file,
    )
}

fn public_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && ip.octets()[0] != 0
                && ip.octets()[0] < 224
                && !matches!(ip.octets(), [100, 64..=127, ..] | [198, 18..=19, ..])
        }
        IpAddr::V6(ip) => ip.segments()[0] & 0xe000 == 0x2000,
    }
}

fn check_url(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || matches!(url.host(), Some(url::Host::Ipv4(ip)) if !public_address(ip.into()))
        || matches!(url.host(), Some(url::Host::Ipv6(ip)) if !public_address(ip.into()))
    {
        return Err("Use a public HTTP or HTTPS file link without login details.".into());
    }
    Ok(())
}

fn fetch(ctx: &Ctx, mut url: Url) -> Result<(Url, ureq::Response), String> {
    // Filter the addresses used by the actual connection, including every redirect.
    let client = ureq::AgentBuilder::new()
        .resolver(|addr: &str| -> io::Result<Vec<SocketAddr>> {
            let addresses: Vec<_> = addr
                .to_socket_addrs()?
                .filter(|a| public_address(a.ip()))
                .collect();
            if addresses.is_empty() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(addresses)
        })
        .redirects(0)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .build();
    for _ in 0..=5 {
        check_url(&url)?;
        if settings::get(ctx.app).ai_blocked(url.as_str()) {
            return Err(settings::AI_SITE_BLOCKED.into());
        }
        site_gate(ctx, url.as_str())?;
        page_gate(ctx, url.as_str())?;
        gate(ctx, policy::open(ctx.auto, url.as_str()))?;
        check_access(ctx)?;
        let response = client.get(url.as_str()).set("Accept-Encoding", "identity").call()
            .map_err(|error| match error {
                ureq::Error::Status(code, _) => format!("Download failed (HTTP {code})."),
                _ => "Couldn't reach the public file. Check the link or use the page's download button.".into(),
            })?;
        match response.status() {
            200 => return Ok((url, response)),
            301 | 302 | 303 | 307 | 308 => {
                let next = response
                    .header("Location")
                    .and_then(|value| url.join(value).ok())
                    .ok_or("Invalid download redirect.")?;
                if url.scheme() == "https" && next.scheme() != "https" {
                    return Err("The download redirected away from HTTPS.".into());
                }
                url = next;
            }
            code => return Err(format!("Expected a complete file (HTTP {code}).")),
        }
    }
    Err("Too many download redirects.".into())
}

fn check_access(ctx: &Ctx) -> Result<(), String> {
    halt(ctx)?;
    if !runs::with_run(ctx.id, |state| {
        super::permitted("download_file", &state.run.access)
    })
    .unwrap_or(false)
    {
        return Err("Downloading requires Filesystem access.".into());
    }
    Ok(())
}

fn file_name(requested: &str, disposition: &str, url: &Url) -> Result<String, String> {
    let suggested = disposition
        .split(';')
        .find_map(|part| {
            let (key, value) = part.trim().split_once('=')?;
            key.eq_ignore_ascii_case("filename")
                .then(|| value.trim().trim_matches('"'))
        })
        .filter(|name| !name.is_empty());
    let name = if requested.trim().is_empty() {
        let last = url
            .path_segments()
            .and_then(|mut parts| parts.next_back())
            .filter(|s| !s.is_empty());
        files::sanitize_file_name(suggested.or(last).unwrap_or("download"))
    } else {
        requested.trim().to_string()
    };
    downloads::allowed_file_name(&name)?;
    Ok(name)
}

fn transfer(
    mut reader: impl Read,
    mut writer: impl Write,
    expected: Option<u64>,
    check: impl Fn() -> Result<(), String>,
) -> Result<u64, String> {
    let mut buf = [0; 64 * 1024];
    let mut received = 0;
    loop {
        check()?;
        let count = reader
            .read(&mut buf)
            .map_err(|_| "The download was interrupted.")?;
        if count == 0 {
            break;
        }
        received += count as u64;
        if received > LIMIT {
            return Err("File exceeds the 512 MiB download limit.".into());
        }
        writer
            .write_all(&buf[..count])
            .map_err(|e| format!("Couldn't save the download. {e}"))?;
    }
    if expected.is_some_and(|size| size != received) {
        return Err("The download was incomplete.".into());
    }
    writer
        .flush()
        .map_err(|e| format!("Couldn't finish the download. {e}"))?;
    Ok(received)
}

fn download_file(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    check_access(ctx)?;
    let owner = super::super::download_owner(ctx.id).ok_or("No active agent run.")?;
    let url = Url::parse(arg_str(args, "url").trim()).map_err(|_| "Provide a direct file URL.")?;
    let (mut url, response) = fetch(ctx, url)?;
    let mime = response.content_type().to_string();
    if mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
    {
        return Err(
            "The link returned a webpage. Find the direct file link or click the download button."
                .into(),
        );
    }
    let expected = response
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    if expected.is_some_and(|size| size > LIMIT) {
        return Err("File exceeds the 512 MiB download limit.".into());
    }
    let name = file_name(
        &arg_str(args, "name"),
        response.header("Content-Disposition").unwrap_or(""),
        &url,
    )?;
    let dir = ctx
        .app
        .path()
        .download_dir()
        .map_err(|_| "Couldn't locate Windows Downloads.")?;
    check_access(ctx)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create Downloads. {e}"))?;
    let path = files::unique_path(&dir, &name);
    let file = File::create_new(&path).map_err(|e| format!("Couldn't create the download. {e}"))?;
    let result = (|| {
        // Preserve Windows' Internet zone protections for files saved outside WebView2.
        let mut zone = path.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n")
            .map_err(|_| "Couldn't mark the download as an Internet file.")?;
        transfer(response.into_reader(), file, expected, || check_access(ctx))
    })();
    let bytes = result.inspect_err(|_| {
        let _ = fs::remove_file(&path);
    })?;
    // Signed URLs can contain temporary access tokens.
    url.set_query(None);
    url.set_fragment(None);
    downloads::record_saved_file(ctx.app, url.as_str(), &path, &mime, Some(owner));
    let saved = path.file_name().unwrap_or_default().to_string_lossy();
    step(
        format!("Download {saved}"),
        format!(
            "Downloaded {bytes} bytes to {}. Listed in this run's Downloads.",
            path.display()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_require_public_web_links() {
        for address in [
            "file:///C:/test",
            "data:text/plain,hello",
            "https://a:b@example.com/f",
            "http://127.0.0.1/",
            "http://[::1]/",
        ] {
            assert!(check_url(&Url::parse(address).unwrap()).is_err());
        }
        for ip in [
            "127.0.0.1",
            "169.254.169.254",
            "192.168.1.1",
            "::1",
            "::ffff:127.0.0.1",
            "fd00::1",
        ] {
            assert!(!public_address(ip.parse().unwrap()));
        }
        assert!(public_address("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn downloads_use_single_filenames() {
        let url = Url::parse("https://example.com/report.pdf?token=abc").unwrap();
        assert_eq!(file_name("", "", &url).unwrap(), "report.pdf");
        assert_eq!(
            file_name("", "attachment; filename=\"Sales 1.pdf\"", &url).unwrap(),
            "Sales 1.pdf"
        );
        assert_eq!(file_name("mine.pdf", "", &url).unwrap(), "mine.pdf");
        for name in ["../a", "C:\\a", "NUL.txt", "x:stream"] {
            assert!(file_name(name, "", &url).is_err());
        }
    }

    #[test]
    fn downloads_check_length_and_cancellation() {
        let mut output = Vec::new();
        assert_eq!(
            transfer(&b"\0abc"[..], &mut output, Some(4), || Ok(())).unwrap(),
            4
        );
        assert_eq!(output, b"\0abc");
        assert!(transfer(&b"x"[..], io::sink(), Some(2), || Ok(())).is_err());
        assert!(transfer(&b"x"[..], io::sink(), None, || Err("Stopped.".into())).is_err());
    }
}
