//! Exports: one HTML file with the screenshots inside it, Markdown with an images folder, a ZIP of
//! both, or plain text. Redactions, highlights, and annotations are drawn on the exported copies;
//! the screenshots in the session folder are not changed.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::Deserialize;
use tauri::AppHandle;

use super::describe::{self, Summary};
use super::library::{self, Session, Step};
use super::shot::{self, Canvas};

const FORMATS: &[&str] = &[
    "html", "markdown", "text", "pdfView", "pdfPrint", "video", "zip",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportRequest {
    pub id: String,
    /// `html`, `markdown`, `text`, `pdfView`, `pdfPrint`, `video`, or `zip`.
    pub format: String,
    /// A full file path. Markdown writes its images to a folder beside it.
    pub path: String,
    /// Draw the click ring, the control box, and the step number.
    pub highlight: bool,
    pub notes: bool,
    pub system_info: bool,
}

impl Default for ExportRequest {
    fn default() -> Self {
        Self {
            id: String::new(),
            format: "html".into(),
            path: String::new(),
            highlight: true,
            notes: true,
            system_info: true,
        }
    }
}

struct Image {
    name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

pub fn export(app: &AppHandle, request: ExportRequest) -> Result<String, String> {
    if !FORMATS.contains(&request.format.as_str()) {
        return Err("Choose a web page, Markdown, text, PDF, video, or ZIP.".into());
    }
    let path = PathBuf::from(request.path.trim());
    if !path.is_absolute() {
        return Err("Choose a full file path.".into());
    }
    let view = library::view(&request.id)?;
    let mut session = view.session;
    if !request.system_info {
        session.system = None;
    }
    let summary = view.summary;
    let title = if session.title.is_empty() {
        summary.title.clone()
    } else {
        session.title.clone()
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Couldn't export the steps. {error}"))?;
    }
    match request.format.as_str() {
        "text" => {
            let text = describe::text_report(&session, &summary, request.notes);
            fs::write(&path, text)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
        }
        "html" => {
            let images = render_all(&session, &request)?;
            let html = html(
                &session,
                &summary,
                &title,
                &images,
                &request,
                Links::Inline,
                false,
            );
            fs::write(&path, html)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
        }
        "pdfView" | "pdfPrint" => {
            let images = render_all(&session, &request)?;
            let view = request.format == "pdfView";
            let page = html(
                &session,
                &summary,
                &title,
                &images,
                &request,
                Links::Inline,
                true,
            );
            let page = stamp_style(page, if view { VIEW_CSS } else { PRINT_CSS });
            let temp = std::env::temp_dir().join(format!("ce-steps-{}.html", session.id));
            fs::write(&temp, page)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
            let printed = super::pdf::print_html(app, &temp, &path, view);
            let _ = fs::remove_file(&temp);
            printed?;
        }
        "video" => {
            super::video::write(&path, &session, &summary, &title, &request)?;
        }
        "markdown" => {
            let images = render_all(&session, &request)?;
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| "steps".into());
            let folder_name = format!("{stem}_images");
            let folder = path.with_file_name(&folder_name);
            fs::create_dir_all(&folder)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
            for image in images.iter().flatten() {
                fs::write(folder.join(&image.name), &image.bytes)
                    .map_err(|error| format!("Couldn't export the steps. {error}"))?;
            }
            let markdown = markdown(&session, &summary, &title, &images, &request, &folder_name);
            fs::write(&path, markdown)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
        }
        _ => {
            let images = render_all(&session, &request)?;
            let mut zip = Zip::default();
            zip.add(
                "index.html",
                html(
                    &session,
                    &summary,
                    &title,
                    &images,
                    &request,
                    Links::Folder,
                    false,
                )
                .as_bytes(),
            );
            zip.add(
                "steps.md",
                markdown(&session, &summary, &title, &images, &request, "images").as_bytes(),
            );
            zip.add(
                "steps.txt",
                describe::text_report(&session, &summary, request.notes).as_bytes(),
            );
            for image in images.iter().flatten() {
                zip.add(&format!("images/{}", image.name), &image.bytes);
            }
            let bytes = zip.finish();
            fs::write(&path, bytes)
                .map_err(|error| format!("Couldn't export the steps. {error}"))?;
        }
    }
    Ok(path.to_string_lossy().into_owned())
}

fn render_all(session: &Session, request: &ExportRequest) -> Result<Vec<Option<Image>>, String> {
    let dir = library::session_dir(&session.id)?;
    let color = shot::color_of(&session.highlight_color, [249, 115, 22]);
    Ok(session
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            render(
                &dir,
                step,
                index + 1,
                color,
                request.highlight,
                &session.image_format,
            )
        })
        .collect())
}

/// The step's screenshot with its redactions, highlight, and annotations drawn in.
fn render(
    dir: &Path,
    step: &Step,
    number: usize,
    color: [u8; 3],
    highlight: bool,
    format: &str,
) -> Option<Image> {
    let painted = paint(dir, step, number, color, highlight)?;
    let (extension, mime) = if format == "jpeg" {
        ("jpg", "image/jpeg")
    } else {
        ("png", "image/png")
    };
    let bytes = shot::encode(&painted.rgb, painted.width, painted.height, format, 88).ok()?;
    Some(Image {
        name: format!("step-{number:03}.{extension}"),
        mime,
        bytes,
    })
}

pub(crate) struct Painted {
    pub rgb: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The step's screenshot with its redactions, highlight, and annotations drawn in.
pub(crate) fn paint(
    dir: &Path,
    step: &Step,
    number: usize,
    color: [u8; 3],
    highlight: bool,
) -> Option<Painted> {
    if step.image.is_empty() || !library::safe_file(&step.image) {
        return None;
    }
    let bytes = fs::read(dir.join(&step.image)).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.to_rgb8();
    let (width, height) = picture.dimensions();
    let mut canvas = Canvas::from_rgb(picture.as_raw(), width, height)?;
    let w = width as f32;
    let h = height as f32;
    let scale = canvas.scale();
    for note in step.annotations.iter().filter(|note| note.kind == "blur") {
        let (left, right) = (note.x1.min(note.x2) * w, note.x1.max(note.x2) * w);
        let (top, bottom) = (note.y1.min(note.y2) * h, note.y1.max(note.y2) * h);
        canvas.pixelate(
            left as i32,
            top as i32,
            right.ceil() as i32,
            bottom.ceil() as i32,
        );
    }
    if highlight {
        if let Some(target) = step.target.as_ref() {
            let thickness = (3.0 * scale).round() as i32;
            let pad = thickness;
            canvas.rect_outline(
                (target.x * w) as i32 - pad,
                (target.y * h) as i32 - pad,
                ((target.x + target.width) * w) as i32 + pad,
                ((target.y + target.height) * h) as i32 + pad,
                thickness,
                color,
            );
        }
        if let (Some(from), Some(to)) = (step.click.as_ref(), step.drag_to.as_ref()) {
            canvas.arrow(
                from.x * w,
                from.y * h,
                to.x * w,
                to.y * h,
                4.0 * scale,
                color,
            );
        }
        if let Some(click) = step.click.as_ref() {
            let (cx, cy) = (click.x * w, click.y * h);
            canvas.fill_circle(cx, cy, 22.0 * scale, color, 0.28);
            canvas.ring(cx, cy, 22.0 * scale, 18.0 * scale, color, 1.0);
            canvas.fill_circle(cx, cy, 3.5 * scale, color, 1.0);
            let radius = 15.0 * scale;
            let mut bx = cx + 26.0 * scale;
            let mut by = cy - 26.0 * scale;
            if bx + radius > w {
                bx = cx - 26.0 * scale;
            }
            if by - radius < 0.0 {
                by = cy + 26.0 * scale;
            }
            canvas.badge(bx, by, radius, number, color);
        } else {
            let radius = 16.0 * scale;
            canvas.badge(
                radius + 12.0 * scale,
                radius + 12.0 * scale,
                radius,
                number,
                color,
            );
        }
    }
    for note in &step.annotations {
        let rgb = shot::color_of(&note.color, [239, 68, 68]);
        let (x1, y1, x2, y2) = (note.x1 * w, note.y1 * h, note.x2 * w, note.y2 * h);
        match note.kind.as_str() {
            "arrow" => canvas.arrow(x1, y1, x2, y2, 4.0 * scale, rgb),
            "box" => canvas.rect_outline(
                x1.min(x2) as i32,
                y1.min(y2) as i32,
                x1.max(x2) as i32,
                y1.max(y2) as i32,
                (3.0 * scale).round() as i32,
                rgb,
            ),
            "text" => canvas.label(x1 as i32, y1 as i32, &note.text, 16.0 * scale, rgb),
            _ => {}
        }
    }
    Some(Painted {
        rgb: canvas.to_rgb(),
        width,
        height,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Links {
    Inline,
    Folder,
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn date_of(ms: u64) -> String {
    let seconds = (ms / 1000) as i64;
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        (rest / 60) % 60
    )
}

/// Days since 1970-01-01 to a calendar date.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn html(
    session: &Session,
    summary: &Summary,
    title: &str,
    images: &[Option<Image>],
    request: &ExportRequest,
    links: Links,
    eager: bool,
) -> String {
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(&format!("<title>{}</title>\n", escape(title)));
    out.push_str(STYLE);
    out.push_str("</head>\n<body>\n<main>\n");
    out.push_str(&format!("<header><h1>{}</h1>\n", escape(title)));
    out.push_str(&format!(
        "<p class=\"meta\">Recorded {} &middot; {} &middot; {} steps</p>\n",
        escape(&date_of(session.created_at)),
        escape(&describe::duration(summary.duration_ms)),
        summary.step_count
    ));
    out.push_str(&format!(
        "<p class=\"overview\">{}</p>\n",
        escape(&summary.overview)
    ));
    if !summary.apps.is_empty() {
        out.push_str("<ul class=\"apps\">");
        for app in &summary.apps {
            out.push_str(&format!(
                "<li>{} <span>{} steps</span></li>",
                escape(&app.app),
                app.steps
            ));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("</header>\n");
    if summary.sections.len() > 1 {
        out.push_str("<nav><h2>Contents</h2><ol>");
        for section in &summary.sections {
            let label = if section.app.is_empty() {
                "Other"
            } else {
                &section.app
            };
            let range = if section.from == section.to {
                format!("Step {}", section.from)
            } else {
                format!("Steps {}&ndash;{}", section.from, section.to)
            };
            out.push_str(&format!(
                "<li><a href=\"#step-{}\">{}</a> <span>{range}</span></li>",
                section.from,
                escape(label)
            ));
        }
        out.push_str("</ol></nav>\n");
    }
    out.push_str("<ol class=\"steps\">\n");
    for (index, step) in session.steps.iter().enumerate() {
        let number = index + 1;
        out.push_str(&format!("<li class=\"step\" id=\"step-{number}\">\n"));
        out.push_str(&format!(
            "<div class=\"head\"><span class=\"num\">{number}</span><div><p class=\"desc\">{}</p>",
            escape(&step.description)
        ));
        let mut facts = vec![clock(step.at)];
        if !step.app.is_empty() {
            facts.push(escape(&step.app));
        }
        out.push_str(&format!(
            "<p class=\"facts\">{}</p>",
            facts.join(" &middot; ")
        ));
        out.push_str("</div></div>\n");
        if request.notes && !step.note.trim().is_empty() {
            out.push_str(&format!(
                "<p class=\"note\">{}</p>\n",
                escape(step.note.trim()).replace('\n', "<br>")
            ));
        }
        if let Some(Some(image)) = images.get(index) {
            let source = match links {
                Links::Inline => format!(
                    "data:{};base64,{}",
                    image.mime,
                    base64::engine::general_purpose::STANDARD.encode(&image.bytes)
                ),
                Links::Folder => format!("images/{}", image.name),
            };
            let loading = if eager { "eager" } else { "lazy" };
            out.push_str(&format!(
                "<img src=\"{source}\" alt=\"Step {number}: {}\" loading=\"{loading}\">\n",
                escape(&step.description)
            ));
        }
        out.push_str("</li>\n");
        if let Some(pause) = summary
            .pauses
            .iter()
            .find(|pause| pause.after as usize == number)
        {
            out.push_str(&format!(
                "<li class=\"pause\">Paused for {}</li>\n",
                escape(&describe::duration(pause.ms))
            ));
        }
    }
    out.push_str("</ol>\n");
    if let Some(system) = session.system.as_ref() {
        out.push_str("<footer><h2>Recorded on</h2><dl>");
        if !system.os.is_empty() {
            out.push_str(&format!("<dt>Windows</dt><dd>{}</dd>", escape(&system.os)));
        }
        for (index, monitor) in system.monitors.iter().enumerate() {
            out.push_str(&format!(
                "<dt>Screen {}</dt><dd>{} &times; {} at {}%{}</dd>",
                index + 1,
                monitor.width,
                monitor.height,
                monitor.scale,
                if monitor.primary { ", main" } else { "" }
            ));
        }
        if !system.app_version.is_empty() {
            out.push_str(&format!(
                "<dt>Recorder</dt><dd>ce-automator {}</dd>",
                escape(&system.app_version)
            ));
        }
        out.push_str("</dl></footer>\n");
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

const STYLE: &str = r#"<style>
:root { color-scheme: light; --accent: #ea580c; }
* { box-sizing: border-box; }
body { margin: 0; background: #f4f4f5; color: #18181b; font: 15px/1.5 "Segoe UI", system-ui, sans-serif; }
main { max-width: 1100px; margin: 0 auto; padding: 32px 24px 64px; }
header h1 { margin: 0 0 4px; font-size: 26px; }
.meta { margin: 0; color: #52525b; }
.overview { margin: 12px 0; font-size: 16px; }
.apps { display: flex; flex-wrap: wrap; gap: 8px; padding: 0; list-style: none; }
.apps li { border: 1px solid #d4d4d8; border-radius: 999px; padding: 2px 10px; background: #fff; }
.apps span { color: #71717a; font-size: 13px; }
nav { margin: 20px 0; padding: 12px 16px; border: 1px solid #e4e4e7; border-radius: 10px; background: #fff; }
nav h2, footer h2 { margin: 0 0 6px; font-size: 15px; }
nav ol { margin: 0; padding-left: 20px; }
nav span { color: #71717a; font-size: 13px; }
a { color: var(--accent); }
.steps { list-style: none; padding: 0; margin: 24px 0; }
.step { margin: 0 0 22px; padding: 16px; border: 1px solid #e4e4e7; border-radius: 12px; background: #fff; break-inside: avoid; page-break-inside: avoid; }
.head { display: flex; gap: 12px; align-items: flex-start; }
.num { flex: none; display: inline-flex; width: 30px; height: 30px; align-items: center; justify-content: center; border-radius: 999px; background: var(--accent); color: #fff; font-weight: 700; }
.desc { margin: 3px 0 0; font-size: 16px; font-weight: 600; }
.facts { margin: 2px 0 0; color: #71717a; font-size: 13px; }
.note { margin: 10px 0 0 42px; padding: 8px 12px; border-left: 3px solid var(--accent); background: #fff7ed; }
.step img { display: block; width: 100%; height: auto; margin-top: 12px; border: 1px solid #e4e4e7; border-radius: 8px; }
.pause { margin: -8px 0 22px 16px; color: #a16207; font-size: 13px; }
footer { margin-top: 32px; padding: 12px 16px; border-top: 1px solid #e4e4e7; color: #52525b; }
footer dl { display: grid; grid-template-columns: max-content 1fr; gap: 2px 16px; margin: 0; }
footer dt { font-weight: 600; }
footer dd { margin: 0; }
@media print { body { background: #fff; } main { padding: 0; } .step { border-color: #ccc; } nav a { color: inherit; } }
</style>
"#;

/// Keeps the on-screen page when WebView prints, so PDF view is one long copy of the web page.
const VIEW_CSS: &str = r#"<style id="steps-pdf-view">
@media print {
  body { background: #f4f4f5; }
  main { max-width: 1100px; margin: 0 auto; padding: 32px 24px 64px; }
  .step { break-inside: auto; page-break-inside: auto; }
}
</style>
"#;

/// Lets the letter page set the column width, and keeps a step from splitting across sheets.
const PRINT_CSS: &str = r#"<style id="steps-pdf-print">
@media print {
  main { max-width: none; }
  .step { break-inside: avoid; page-break-inside: avoid; }
}
</style>
"#;

fn stamp_style(html: String, extra: &str) -> String {
    html.replacen("</head>", &format!("{extra}</head>"), 1)
}

fn markdown(
    session: &Session,
    summary: &Summary,
    title: &str,
    images: &[Option<Image>],
    request: &ExportRequest,
    folder: &str,
) -> String {
    let mut out = format!("# {}\n\n", title.replace('\n', " "));
    out.push_str(&format!(
        "_Recorded {} · {} · {} steps_\n\n",
        date_of(session.created_at),
        describe::duration(summary.duration_ms),
        summary.step_count
    ));
    out.push_str(&summary.overview);
    out.push_str("\n\n");
    for (index, step) in session.steps.iter().enumerate() {
        let number = index + 1;
        out.push_str(&format!(
            "## {number}. {}\n\n",
            step.description.replace('\n', " ")
        ));
        let mut facts = vec![clock(step.at)];
        if !step.app.is_empty() {
            facts.push(step.app.clone());
        }
        out.push_str(&format!("_{}_\n\n", facts.join(" · ")));
        if request.notes && !step.note.trim().is_empty() {
            for line in step.note.trim().lines() {
                out.push_str(&format!("> {line}\n"));
            }
            out.push('\n');
        }
        if let Some(Some(image)) = images.get(index) {
            let link = format!("{folder}/{}", image.name).replace(' ', "%20");
            out.push_str(&format!("![Step {number}]({link})\n\n"));
        }
    }
    if let Some(system) = session.system.as_ref() {
        out.push_str("---\n\n");
        if !system.os.is_empty() {
            out.push_str(&format!("Recorded on {}", system.os));
        }
        for monitor in &system.monitors {
            out.push_str(&format!(
                ", {}×{} at {}%",
                monitor.width, monitor.height, monitor.scale
            ));
        }
        out.push('\n');
    }
    out
}

/// A ZIP with stored entries. Screenshots are already compressed, so deflate would not help them.
#[derive(Default)]
struct Zip {
    body: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

impl Zip {
    fn add(&mut self, name: &str, data: &[u8]) {
        let crc = crc32(data);
        let offset = self.body.len() as u32;
        let size = data.len() as u32;
        let name = name.as_bytes();
        let (time, date) = dos_now();
        let mut local = Vec::with_capacity(30 + name.len());
        local.write_all(&0x0403_4b50u32.to_le_bytes()).ok();
        local.write_all(&20u16.to_le_bytes()).ok();
        local.write_all(&0x0800u16.to_le_bytes()).ok();
        local.write_all(&0u16.to_le_bytes()).ok();
        local.write_all(&time.to_le_bytes()).ok();
        local.write_all(&date.to_le_bytes()).ok();
        local.write_all(&crc.to_le_bytes()).ok();
        local.write_all(&size.to_le_bytes()).ok();
        local.write_all(&size.to_le_bytes()).ok();
        local.write_all(&(name.len() as u16).to_le_bytes()).ok();
        local.write_all(&0u16.to_le_bytes()).ok();
        local.write_all(name).ok();
        self.body.extend_from_slice(&local);
        self.body.extend_from_slice(data);

        let entry = &mut self.directory;
        entry.write_all(&0x0201_4b50u32.to_le_bytes()).ok();
        entry.write_all(&20u16.to_le_bytes()).ok();
        entry.write_all(&20u16.to_le_bytes()).ok();
        entry.write_all(&0x0800u16.to_le_bytes()).ok();
        entry.write_all(&0u16.to_le_bytes()).ok();
        entry.write_all(&time.to_le_bytes()).ok();
        entry.write_all(&date.to_le_bytes()).ok();
        entry.write_all(&crc.to_le_bytes()).ok();
        entry.write_all(&size.to_le_bytes()).ok();
        entry.write_all(&size.to_le_bytes()).ok();
        entry.write_all(&(name.len() as u16).to_le_bytes()).ok();
        entry.write_all(&0u16.to_le_bytes()).ok();
        entry.write_all(&0u16.to_le_bytes()).ok();
        entry.write_all(&0u16.to_le_bytes()).ok();
        entry.write_all(&0u16.to_le_bytes()).ok();
        entry.write_all(&0u32.to_le_bytes()).ok();
        entry.write_all(&offset.to_le_bytes()).ok();
        entry.write_all(name).ok();
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let offset = self.body.len() as u32;
        let size = self.directory.len() as u32;
        self.body.extend_from_slice(&self.directory);
        let end = &mut self.body;
        end.write_all(&0x0605_4b50u32.to_le_bytes()).ok();
        end.write_all(&0u16.to_le_bytes()).ok();
        end.write_all(&0u16.to_le_bytes()).ok();
        end.write_all(&self.count.to_le_bytes()).ok();
        end.write_all(&self.count.to_le_bytes()).ok();
        end.write_all(&size.to_le_bytes()).ok();
        end.write_all(&offset.to_le_bytes()).ok();
        end.write_all(&0u16.to_le_bytes()).ok();
        self.body
    }
}

fn dos_now() -> (u16, u16) {
    let seconds = (library::now_ms() / 1000) as i64;
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    let time =
        ((rest / 3600) as u16) << 11 | (((rest / 60) % 60) as u16) << 5 | ((rest % 60) / 2) as u16;
    let date = ((year - 1980).clamp(0, 127) as u16) << 9 | (month as u16) << 5 | day as u16;
    (time, date)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::{Zip, civil, crc32, escape};

    #[test]
    fn crc_matches_the_reference_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn dates_come_from_unix_days() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_723), (2024, 1, 1));
    }

    #[test]
    fn a_zip_ends_with_its_directory() {
        let mut zip = Zip::default();
        zip.add("a.txt", b"hello");
        let bytes = zip.finish();
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        assert_eq!(
            &bytes[bytes.len() - 22..bytes.len() - 18],
            &[0x50, 0x4b, 0x05, 0x06]
        );
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(escape("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
    }
}
