//! Tools that use the browser's data: extraction, flows, history, bookmarks, downloads,
//! files, the clipboard and notifications.

use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};
use tauri::AppHandle;

use crate::automation::flows::{self, FlowStep};
use crate::automation::{clip, extract, scrub};
use crate::bookmarks::{self, BookmarkNode};
use crate::settings::{self, AutomationSettings};
use crate::{downloads, files, history_index, ocr, system, tabs};

use super::super::runs::AgentArtifact;
use super::{
    Ctx, Done, Kind, Tool, arg_bool, arg_list, arg_str, arg_u32, halt, object, step, tool,
};

const FLOW_TIMEOUT: Duration = Duration::from_secs(900);

pub fn tools(_auto: &AutomationSettings) -> Vec<Tool> {
    vec![
        tool(
            "extract",
            "Pull structured rows from the current page, such as products, results or a table, and save them as a dataset the user can export.",
            object(
                json!({
                    "instruction": { "type": "string", "description": "What rows and columns to pull, such as `each product's name, price and rating`." },
                    "name": { "type": "string", "description": "Dataset name." },
                    "save": { "type": "boolean", "description": "Save as a dataset. Defaults to true." }
                }),
                &["instruction"],
            ),
            Kind::Read,
            true,
            extract_rows,
        ),
        tool(
            "crawl",
            "Visit several addresses in the background and pull the same kind of rows from each into one dataset.",
            object(
                json!({
                    "urls": { "type": "array", "items": { "type": "string" } },
                    "instruction": { "type": "string" },
                    "name": { "type": "string" }
                }),
                &["urls", "instruction"],
            ),
            Kind::Meta,
            false,
            crawl,
        ),
        tool(
            "read_console_network",
            "Read recent console errors/warnings, failed network requests, API endpoints for the current page.",
            object(json!({}), &[]),
            Kind::Read,
            true,
            read_console_network,
        ),
        tool(
            "list_flows",
            "List the user's saved automation flows.",
            object(json!({}), &[]),
            Kind::Read,
            false,
            list_flows,
        ),
        tool(
            "run_flow",
            "Run one of the user's saved flows in the current tab and wait for it to finish.",
            object(
                json!({
                    "flowId": { "type": "string" },
                    "vars": { "type": "object", "description": "Values for the flow's {{variables}}.", "additionalProperties": { "type": "string" } }
                }),
                &["flowId"],
            ),
            Kind::Page,
            false,
            run_flow,
        ),
        tool(
            "search_history",
            "Search the user's browsing history by words in page titles, addresses and text.",
            object(
                json!({ "query": { "type": "string" }, "limit": { "type": "integer" } }),
                &["query"],
            ),
            Kind::Read,
            false,
            search_history,
        ),
        tool(
            "bookmark_find",
            "Search the user's bookmarks by title or address.",
            object(json!({ "query": { "type": "string" } }), &["query"]),
            Kind::Read,
            false,
            bookmark_find,
        ),
        tool(
            "bookmark_add",
            "Bookmark a page. Without url, bookmarks the current tab.",
            object(
                json!({
                    "url": { "type": "string" },
                    "title": { "type": "string" },
                    "bar": { "type": "boolean", "description": "Put it on the bookmarks bar instead of Other bookmarks." }
                }),
                &[],
            ),
            Kind::Meta,
            false,
            bookmark_add,
        ),
        tool(
            "list_downloads",
            "List recent downloads with their file paths and states.",
            object(json!({ "limit": { "type": "integer" } }), &[]),
            Kind::Read,
            false,
            list_downloads,
        ),
        super::download::spec(),
        tool(
            "save_file",
            "Save text, such as a report, CSV or JSON, as a file in the user's Downloads\\ce-agent folder. It shows in the downloads list.",
            object(
                json!({
                    "name": { "type": "string", "description": "File name with extension, such as `report.md`." },
                    "content": { "type": "string" }
                }),
                &["name", "content"],
            ),
            Kind::Meta,
            false,
            save_file,
        ),
        tool(
            "copy_to_clipboard",
            "Put text on the clipboard.",
            object(json!({ "text": { "type": "string" } }), &["text"]),
            Kind::Meta,
            false,
            copy_to_clipboard,
        ),
        tool(
            "notify",
            "Show the user a Windows notification.",
            object(
                json!({ "title": { "type": "string" }, "body": { "type": "string" } }),
                &["body"],
            ),
            Kind::Meta,
            false,
            notify,
        ),
    ]
}

fn rows_text(rows: &[Map<String, Value>]) -> String {
    clip(
        &serde_json::to_string_pretty(rows).unwrap_or_default(),
        12_000,
    )
}

fn page_url(ctx: &Ctx) -> String {
    tabs::tab_info(ctx.app, ctx.tab)
        .map(|info| info.url)
        .unwrap_or_default()
}

fn dataset_artifact(app: &AppHandle, info: &extract::DatasetInfo) -> AgentArtifact {
    let rows_preview: Vec<Map<String, Value>> = extract::get(app, &info.id)
        .map(|dataset| {
            dataset
                .data
                .into_iter()
                .take(25)
                .map(|row| {
                    row.into_iter()
                        .map(|(k, v)| (k, Value::String(v)))
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default();
    AgentArtifact {
        kind: "dataset".into(),
        title: info.name.clone(),
        dataset_id: info.id.clone(),
        columns: info.columns.clone(),
        rows_preview,
        total_rows: info.rows,
        ..AgentArtifact::default()
    }
}

fn extract_rows(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let instruction = arg_str(args, "instruction");
    if instruction.trim().is_empty() {
        return Err("Describe what to extract.".into());
    }
    let rows = extract::ai_rows(ctx.app, ctx.tab, &instruction)?;
    ctx.flow.push(FlowStep {
        kind: "extract".into(),
        prompt: instruction.clone(),
        ..flows::new_step()
    });
    let count = rows.len();
    let mut detail = format!("{count} rows:\n{}", rows_text(&rows));
    if arg_bool(args, "save", true) && count > 0 {
        let name = match arg_str(args, "name") {
            name if name.trim().is_empty() => clip(&instruction, 60),
            name => clip(name.trim(), 80),
        };
        let info = extract::save_rows(ctx.app, &name, &page_url(ctx), rows)?;
        ctx.artifact = Some(dataset_artifact(ctx.app, &info));
        detail.push_str(&format!(
            "\n\nSaved as dataset \"{}\" ({}).",
            info.name, info.id
        ));
    } else if count > 0 {
        let mut columns = Vec::new();
        for row in rows.iter().take(25) {
            for key in row.keys() {
                if !columns.contains(key) {
                    columns.push(key.clone());
                }
            }
        }
        ctx.artifact = Some(AgentArtifact {
            kind: "table".into(),
            title: clip(&instruction, 80),
            columns,
            rows_preview: rows.into_iter().take(25).collect(),
            total_rows: count,
            ..AgentArtifact::default()
        });
    }
    step(format!("Extract {count} rows"), detail)
}

fn crawl(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let urls: Vec<String> = arg_list(args, "urls")
        .into_iter()
        .map(|url| tabs::resolve(ctx.app, &url).to_string())
        .take(50)
        .collect();
    if urls.is_empty() {
        return Err("List the addresses to visit.".into());
    }
    let instruction = arg_str(args, "instruction");
    let name = match arg_str(args, "name") {
        name if name.trim().is_empty() => clip(&instruction, 60),
        name => name,
    };
    halt(ctx)?;
    let info = extract::crawl(ctx.app, &urls, None, &instruction, &name)?;
    ctx.artifact = Some(dataset_artifact(ctx.app, &info));
    let rows = extract::get(ctx.app, &info.id)
        .map(|dataset| {
            clip(
                &serde_json::to_string_pretty(&dataset.data).unwrap_or_default(),
                12_000,
            )
        })
        .unwrap_or_default();
    step(
        format!(
            "Crawl {} pages into \"{}\"",
            urls.len(),
            clip(&info.name, 40)
        ),
        format!(
            "{} rows saved as dataset \"{}\" ({}).\n{rows}",
            info.rows, info.name, info.id
        ),
    )
}

fn list_flows(ctx: &mut Ctx, _args: &Value) -> Result<Done, String> {
    let list = flows::summaries(ctx.app);
    step(
        "List saved flows",
        if list.is_empty() {
            "The user has no saved flows.".into()
        } else {
            clip(
                &serde_json::to_string_pretty(&list).unwrap_or_default(),
                8000,
            )
        },
    )
}

pub(super) fn run_flow(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let flow_id = arg_str(args, "flowId");
    let vars: BTreeMap<String, String> = args
        .get("vars")
        .and_then(Value::as_object)
        .map(|vars| {
            vars.iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        value
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| value.to_string()),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    halt(ctx)?;
    let run = flows::run_here(ctx.app, &flow_id, ctx.tab, "agent", vars)?;
    let finished = flows::wait_run(run, FLOW_TIMEOUT);
    tabs::set_automated(ctx.app, ctx.tab, true);
    let finished = finished.ok_or("The flow is still running after 15 minutes.")?;
    let summary = json!({
        "status": finished.status,
        "output": finished.output,
        "datasetId": finished.dataset_id,
        "steps": finished.steps.iter().map(|step| format!("{}: {}", step.status, step.label)).collect::<Vec<_>>(),
    });
    step(
        format!("Run flow \"{}\"", clip(&finished.flow_name, 60)),
        clip(
            &serde_json::to_string_pretty(&summary).unwrap_or_default(),
            8000,
        ),
    )
}

fn search_history(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let query = arg_str(args, "query");
    let limit = arg_u32(args, "limit").unwrap_or(15).clamp(1, 50) as usize;
    let hits = history_index::search(ctx.app, &query);
    let lines: Vec<String> = hits
        .into_iter()
        .take(limit)
        .map(|hit| {
            let mut line = format!("- {} <{}>", clip(&hit.title, 80), clip(&hit.url, 160));
            if !hit.snippet.trim().is_empty() {
                line.push_str(&format!(" — {}", clip(hit.snippet.trim(), 160)));
            }
            line
        })
        .collect();
    step(
        format!("Search history for \"{}\"", clip(&query, 40)),
        if lines.is_empty() {
            "Nothing in the history matches.".into()
        } else {
            lines.join("\n")
        },
    )
}

fn collect_links(node: &BookmarkNode, path: &str, out: &mut Vec<(String, String, String)>) {
    if let Some(url) = &node.url {
        out.push((node.title.clone(), url.clone(), path.to_string()));
    }
    for child in node.children.iter().flatten() {
        let inner = if child.url.is_none() && !child.separator {
            format!("{path}/{}", child.title)
        } else {
            path.to_string()
        };
        collect_links(child, &inner, out);
    }
}

fn bookmark_find(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let query = arg_str(args, "query").to_lowercase();
    let tree = bookmarks::tree(ctx.app);
    let mut links = Vec::new();
    collect_links(&tree.bar, "Bookmarks bar", &mut links);
    collect_links(&tree.other, "Other bookmarks", &mut links);
    let lines: Vec<String> = links
        .into_iter()
        .filter(|(title, url, _)| {
            query.trim().is_empty()
                || title.to_lowercase().contains(query.trim())
                || url.to_lowercase().contains(query.trim())
        })
        .take(40)
        .map(|(title, url, path)| format!("- {} <{}> in {path}", clip(&title, 80), clip(&url, 160)))
        .collect();
    step(
        format!("Search bookmarks for \"{}\"", clip(&query, 40)),
        if lines.is_empty() {
            "No bookmarks match.".into()
        } else {
            lines.join("\n")
        },
    )
}

fn bookmark_add(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let info = tabs::tab_info(ctx.app, ctx.tab);
    let url = match arg_str(args, "url") {
        url if url.trim().is_empty() => info
            .as_ref()
            .map(|info| info.url.clone())
            .unwrap_or_default(),
        url => tabs::resolve(ctx.app, &url).to_string(),
    };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Only web pages can be bookmarked.".into());
    }
    let title = match arg_str(args, "title") {
        title if title.trim().is_empty() => info
            .filter(|info| info.url == url)
            .map(|info| info.title)
            .unwrap_or_else(|| url.clone()),
        title => clip(title.trim(), 200),
    };
    if bookmarks::find_by_url(ctx.app, &url).is_some() {
        return step(
            format!("Bookmark \"{}\"", clip(&title, 60)),
            "It was already bookmarked.",
        );
    }
    let parent = if arg_bool(args, "bar", false) {
        bookmarks::BAR
    } else {
        bookmarks::OTHER
    };
    bookmarks::add(ctx.app, parent, &title, Some(url.clone()), None, false)?;
    step(format!("Bookmark \"{}\"", clip(&title, 60)), "Bookmarked.")
}

fn list_downloads(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let limit = arg_u32(args, "limit").unwrap_or(15).clamp(1, 100) as usize;
    let mut items = downloads::list(ctx.app);
    items.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    let lines: Vec<String> = items
        .into_iter()
        .take(limit)
        .map(|item| {
            format!(
                "- {} ({}) {} from <{}>",
                item.file_name,
                item.state,
                item.path,
                clip(&item.url, 120)
            )
        })
        .collect();
    step(
        "List downloads",
        if lines.is_empty() {
            "There are no downloads.".into()
        } else {
            lines.join("\n")
        },
    )
}


fn mime_of(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "xml" => "application/xml",
        _ => "text/plain",
    }
}

fn save_file(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let name = files::sanitize_file_name(arg_str(args, "name").trim());
    if name.is_empty() {
        return Err("Name the file.".into());
    }
    let name = if name.contains('.') {
        name
    } else {
        format!("{name}.txt")
    };
    let content = arg_str(args, "content");
    if content.len() > 5_000_000 {
        return Err("That file is too large.".into());
    }
    let dir = settings::get(ctx.app)
        .download_dir(ctx.app)
        .join("ce-agent");
    fs::create_dir_all(&dir).map_err(|error| format!("Couldn't make the folder. {error}"))?;
    let path = files::unique_path(&dir, &name);
    files::write_text_file(&path, &content)?;
    let url = url::Url::from_file_path(&path)
        .map(|url| url.to_string())
        .unwrap_or_default();
    let saved_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or(name);
    let mime = mime_of(&saved_name);
    downloads::record_saved_file(ctx.app, &url, &path, mime, super::super::download_owner(ctx.id));
    ctx.artifact = Some(AgentArtifact {
        kind: "file".into(),
        title: saved_name.clone(),
        path: path.display().to_string(),
        name: saved_name.clone(),
        mime: mime.into(),
        preview: clip(&content, 2000),
        ..AgentArtifact::default()
    });
    step(
        format!("Save {saved_name}"),
        format!("Saved to {}.", path.display()),
    )
}

fn copy_to_clipboard(_ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let text = arg_str(args, "text");
    ocr::copy_text(&text)?;
    step(
        format!("Copy \"{}\"", clip(&text, 60)),
        "Copied to the clipboard.",
    )
}

fn notify(_ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    let title = match arg_str(args, "title") {
        title if title.trim().is_empty() => "Agent".to_string(),
        title => clip(title.trim(), 80),
    };
    let body = clip(arg_str(args, "body").trim(), 300);
    system::toast(&title, &body, "");
    step(format!("Notify: {}", clip(&body, 60)), "Sent.")
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDiagnostics {
    pub tab_id: u32,
    pub url: String,
    pub console_errors: Vec<crate::page_console::ConsoleDiagnostic>,
    pub failed_requests: Vec<crate::privacy::NetworkEntry>,
    pub endpoints: Vec<crate::automation::extract::SniffedEndpoint>,
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "www-authenticate"
            | "proxy-authenticate"
            | "authentication-info"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "x-auth-token"
            | "x-access-token"
            | "x-csrf-token"
            | "x-xsrf-token"
    )
}

fn scrub_headers(
    app: &AppHandle,
    headers: Vec<crate::privacy::NetworkHeader>,
) -> Vec<crate::privacy::NetworkHeader> {
    headers
        .into_iter()
        .map(|mut header| {
            if is_sensitive_header(&header.name) {
                header.value = "[REDACTED]".into();
            } else {
                header.value = scrub::scrub_with_app(app, &header.value).0;
            }
            header
        })
        .collect()
}

fn is_failed_network_entry(entry: &crate::privacy::NetworkEntry) -> bool {
    entry.status.is_none() || entry.status.is_some_and(|status| status >= 400)
}

pub fn capture_diagnostics(app: &AppHandle, tab: u32) -> AgentDiagnostics {
    let raw_url = tabs::tab_info(app, tab)
        .map(|info| info.url)
        .unwrap_or_default();
    let url = scrub::scrub_with_app(app, &raw_url).0;

    let console_errors = crate::page_console::recent_diagnostics(tab)
        .into_iter()
        .map(|mut diag| {
            diag.text = scrub::scrub_with_app(app, &diag.text).0;
            diag.url = scrub::scrub_with_app(app, &diag.url).0;
            diag
        })
        .collect();

    let failed_requests = crate::privacy::network_log(app, tab)
        .into_iter()
        .filter(is_failed_network_entry)
        .rev()
        .take(40)
        .map(|mut entry| {
            entry.url = scrub::scrub_with_app(app, &entry.url).0;
            entry.request_headers = scrub_headers(app, entry.request_headers);
            entry.response_headers = scrub_headers(app, entry.response_headers);
            entry
        })
        .collect();

    let endpoints = extract::sniff(app, tab)
        .unwrap_or_default()
        .into_iter()
        .take(40)
        .map(|mut ep| {
            ep.url = scrub::scrub_with_app(app, &ep.url).0;
            ep
        })
        .collect();


    AgentDiagnostics {
        tab_id: tab,
        url,
        console_errors,
        failed_requests,
        endpoints,
    }
}

fn read_console_network(ctx: &mut Ctx, _args: &Value) -> Result<Done, String> {
    let diag = capture_diagnostics(ctx.app, ctx.tab);
    let mut sections = Vec::new();
    sections.push(format!("URL: {}", diag.url));

    if diag.console_errors.is_empty() {
        sections.push("Console errors/warnings: none recorded.".into());
    } else {
        let lines = diag
            .console_errors
            .iter()
            .map(|item| {
                if item.url.is_empty() {
                    format!("- [{}] {}", item.level, item.text)
                } else {
                    format!(
                        "- [{}] {} ({}:{})",
                        item.level, item.text, item.url, item.line
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!(
            "Console errors/warnings ({}):\n{lines}",
            diag.console_errors.len()
        ));
    }

    if diag.failed_requests.is_empty() {
        sections.push("Failed network requests: none recorded.".into());
    } else {
        let lines = diag
            .failed_requests
            .iter()
            .map(|req| {
                let status = req
                    .status
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "failed".into());
                format!("- {} {} [{}] ({})", req.method, status, req.kind, req.url)
            })
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!(
            "Failed network requests ({}):\n{lines}",
            diag.failed_requests.len()
        ));
    }

    if !diag.endpoints.is_empty() {
        let lines = diag
            .endpoints
            .iter()
            .map(|ep| format!("- [{}] {}", ep.kind, ep.url))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!(
            "API endpoints ({}):\n{lines}",
            diag.endpoints.len()
        ));
    }


    let raw_summary = sections.join("\n\n");
    let (scrubbed, _) = scrub::scrub_with_app(ctx.app, &raw_summary);
    step(
        format!(
            "Read console & network ({} errors, {} failed)",
            diag.console_errors.len(),
            diag.failed_requests.len()
        ),
        clip(&scrubbed, 12_000),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privacy::NetworkEntry;

    #[test]
    fn failed_network_filter_catches_errors_and_missing_status() {
        let ok = NetworkEntry {
            id: 1,
            method: "GET".into(),
            url: "https://example.test/ok".into(),
            kind: "fetch".into(),
            status: Some(200),
            time: 1,
            duration_ms: Some(10),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
        };
        let err_404 = NetworkEntry {
            status: Some(404),
            ..ok.clone()
        };
        let net_fail = NetworkEntry {
            status: None,
            ..ok.clone()
        };
        assert!(!is_failed_network_entry(&ok));
        assert!(is_failed_network_entry(&err_404));
        assert!(is_failed_network_entry(&net_fail));
    }

    #[test]
    fn sensitive_header_check_matches_cookies_and_auth() {
        assert!(is_sensitive_header("Cookie"));
        assert!(is_sensitive_header("set-cookie"));
        assert!(is_sensitive_header("Authorization"));
        assert!(is_sensitive_header("X-API-Key"));
        assert!(!is_sensitive_header("Content-Type"));
    }
}
