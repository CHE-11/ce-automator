//! Sentences for steps and the session summary, written on this computer from what UI Automation
//! reported. Nothing is sent anywhere.

use serde::Serialize;

use super::library::{Session, Step};

const LONG_PAUSE_MS: u64 = 20_000;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// A title made from the programs used, for sessions nobody named.
    pub title: String,
    pub overview: String,
    pub duration_ms: u64,
    pub step_count: u32,
    pub counts: Counts,
    pub apps: Vec<AppUse>,
    pub sections: Vec<Section>,
    pub pauses: Vec<Pause>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub clicks: u32,
    pub typing: u32,
    pub keys: u32,
    pub scrolls: u32,
    pub switches: u32,
    pub comments: u32,
    pub screenshots: u32,
    pub hidden: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUse {
    pub app: String,
    pub exe: String,
    pub steps: u32,
    /// Step numbers, from 1.
    pub first: u32,
    pub last: u32,
}

/// A run of steps in one program.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub app: String,
    pub window: String,
    /// Step numbers, from 1, inclusive.
    pub from: u32,
    pub to: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pause {
    /// The pause came after this step number.
    pub after: u32,
    pub ms: u64,
}

fn quoted(text: &str) -> String {
    format!("\u{201c}{}\u{201d}", text.trim())
}

/// `"Save" button`, or just the type, or nothing.
fn target_of(step: &Step) -> String {
    let Some(element) = step.element.as_ref() else {
        return String::new();
    };
    let kind = match element.control_type.as_str() {
        "" | "pane" | "custom" | "group" | "window" => "",
        kind => kind,
    };
    match (element.name.is_empty(), kind.is_empty()) {
        (false, false) => format!("{} {kind}", quoted(&element.name)),
        (false, true) => quoted(&element.name),
        (true, false) if kind != "document" && kind != "text" => format!("a {kind}"),
        _ => String::new(),
    }
}

/// ` in the "File" menu`, when the control sits inside something named.
fn container_of(step: &Step) -> String {
    let Some(element) = step.element.as_ref() else {
        return String::new();
    };
    if element.parent.is_empty() || element.parent == step.window || element.parent == element.name
    {
        return String::new();
    }
    match element.parent_type.as_str() {
        "menu" | "menu bar" | "toolbar" | "tool bar" | "list" | "tree" | "tab" | "group"
        | "dialog" => {
            format!(
                " in the {} {}",
                quoted(&element.parent),
                element.parent_type
            )
        }
        _ => String::new(),
    }
}

/// ` in "Untitled - Notepad" (Notepad)`.
fn place_of(step: &Step) -> String {
    let window = step.window.trim();
    let app = step.app.trim();
    match (window.is_empty(), app.is_empty()) {
        (false, false) if window.contains(app) => format!(" in {}", quoted(window)),
        (false, false) => format!(" in {} ({app})", quoted(window)),
        (false, true) => format!(" in {}", quoted(window)),
        (true, false) => format!(" in {app}"),
        (true, true) => String::new(),
    }
}

fn times(count: u32) -> String {
    match count {
        0 | 1 => String::new(),
        2 => " twice".into(),
        n => format!(" {n} times"),
    }
}

pub fn describe(step: &Step) -> String {
    let target = target_of(step);
    let container = container_of(step);
    let place = place_of(step);
    let on = |verb: &str| {
        if target.is_empty() {
            format!("{verb}{place}")
        } else {
            format!("{verb} {target}{container}{place}")
        }
    };
    match step.kind.as_str() {
        "click" => on("Click"),
        "doubleClick" => on("Double-click"),
        "rightClick" => on("Right-click"),
        "middleClick" => on("Middle-click"),
        "drag" => {
            if target.is_empty() {
                format!("Drag{place}")
            } else {
                format!("Drag {target}{place}")
            }
        }
        "scroll" => {
            let notches = step.scroll.unsigned_abs();
            let direction = match (step.horizontal, step.scroll > 0) {
                (false, true) => "up",
                (false, false) => "down",
                (true, true) => "right",
                (true, false) => "left",
            };
            let amount = if notches > 1 {
                format!(" ({notches} notches)")
            } else {
                String::new()
            };
            if target.is_empty() {
                format!("Scroll {direction}{amount}{place}")
            } else {
                format!("Scroll {direction}{amount} over {target}{place}")
            }
        }
        "type" => {
            let typed = if step.masked {
                "hidden text".to_string()
            } else {
                quoted(&step.text)
            };
            let field = if target.is_empty() {
                String::new()
            } else {
                format!(" in {target}")
            };
            let ending = if step.keys.is_empty() {
                String::new()
            } else {
                format!(" and press {}", step.keys)
            };
            format!("Type {typed}{field}{place}{ending}")
        }
        "keys" => format!("Press {}{}{place}", step.keys, times(step.count)),
        "focus" => {
            let window = step.window.trim();
            match (window.is_empty(), step.app.is_empty()) {
                (false, false) if !window.contains(step.app.trim()) => {
                    format!("Switch to {} ({})", quoted(window), step.app)
                }
                (false, _) => format!("Switch to {}", quoted(window)),
                (true, false) => format!("Switch to {}", step.app),
                (true, true) => "Switch windows".into(),
            }
        }
        "comment" => {
            let text = step.text.trim();
            if text.is_empty() {
                "Comment".into()
            } else {
                text.to_string()
            }
        }
        "screenshot" => {
            if step.window.is_empty() {
                "Screenshot".into()
            } else {
                format!("Screenshot of {}", quoted(&step.window))
            }
        }
        _ => on("Click"),
    }
}

pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if hours > 0 {
        format!("{hours} h {minutes} min")
    } else if minutes > 0 {
        if seconds > 0 {
            format!("{minutes} min {seconds} s")
        } else {
            format!("{minutes} min")
        }
    } else {
        format!("{seconds} s")
    }
}

fn list_words(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        2 => format!("{} and {}", items[0], items[1]),
        n => format!("{}, and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

fn plural(count: u32, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

pub fn title_for(session: &Session) -> String {
    let summary_apps = apps_of(session);
    let names: Vec<String> = summary_apps.iter().map(|app| app.app.clone()).collect();
    match names.len() {
        0 => "Steps".into(),
        1 | 2 => format!("Steps in {}", list_words(&names)),
        n => format!("Steps in {} and {} more", names[0], n - 1),
    }
}

fn apps_of(session: &Session) -> Vec<AppUse> {
    let mut apps: Vec<AppUse> = Vec::new();
    for (index, step) in session.steps.iter().enumerate() {
        if step.app.is_empty() {
            continue;
        }
        let number = index as u32 + 1;
        if let Some(app) = apps.iter_mut().find(|app| app.app == step.app) {
            app.steps += 1;
            app.last = number;
        } else {
            apps.push(AppUse {
                app: step.app.clone(),
                exe: step.exe.clone(),
                steps: 1,
                first: number,
                last: number,
            });
        }
    }
    apps
}

pub fn summary(session: &Session) -> Summary {
    let mut counts = Counts::default();
    for step in &session.steps {
        match step.kind.as_str() {
            "click" | "doubleClick" | "rightClick" | "middleClick" | "drag" => counts.clicks += 1,
            "type" => counts.typing += 1,
            "keys" => counts.keys += 1,
            "scroll" => counts.scrolls += 1,
            "focus" => counts.switches += 1,
            "comment" => counts.comments += 1,
            "screenshot" => counts.screenshots += 1,
            _ => {}
        }
        if step.masked {
            counts.hidden += 1;
        }
    }
    let apps = apps_of(session);

    let mut sections: Vec<Section> = Vec::new();
    for (index, step) in session.steps.iter().enumerate() {
        let number = index as u32 + 1;
        let app = if step.app.is_empty() {
            sections
                .last()
                .map(|section| section.app.clone())
                .unwrap_or_default()
        } else {
            step.app.clone()
        };
        match sections.last_mut() {
            Some(section) if section.app == app => {
                section.to = number;
                if section.window.is_empty() {
                    section.window = step.window.clone();
                }
            }
            _ => sections.push(Section {
                app,
                window: step.window.clone(),
                from: number,
                to: number,
            }),
        }
    }

    let mut pauses = Vec::new();
    for (index, pair) in session.steps.windows(2).enumerate() {
        let gap = pair[1].at.saturating_sub(pair[0].at);
        if gap >= LONG_PAUSE_MS {
            pauses.push(Pause {
                after: index as u32 + 1,
                ms: gap,
            });
        }
    }

    let duration_ms = if session.duration_ms > 0 {
        session.duration_ms
    } else {
        session.steps.last().map(|step| step.at).unwrap_or(0)
    };
    let step_count = session.steps.len() as u32;
    let overview = overview(session, &apps, &counts, duration_ms, &pauses);
    Summary {
        title: title_for(session),
        overview,
        duration_ms,
        step_count,
        counts,
        apps,
        sections,
        pauses,
    }
}

fn overview(
    session: &Session,
    apps: &[AppUse],
    counts: &Counts,
    duration_ms: u64,
    pauses: &[Pause],
) -> String {
    let steps = session.steps.len() as u32;
    if steps == 0 {
        return "No steps were recorded.".into();
    }
    let names: Vec<String> = apps.iter().map(|app| app.app.clone()).collect();
    let mut text = format!(
        "{} over {}",
        plural(steps, "step", "steps"),
        duration(duration_ms)
    );
    if !names.is_empty() {
        text.push_str(&format!(" in {}", list_words(&names)));
    }
    text.push('.');
    let first = session
        .steps
        .iter()
        .find(|step| !step.app.is_empty())
        .map(|step| step.app.clone());
    let last = session
        .steps
        .iter()
        .rev()
        .find(|step| !step.app.is_empty())
        .map(|step| step.app.clone());
    if let (Some(first), Some(last)) = (first, last) {
        if names.len() > 1 && first != last {
            text.push_str(&format!(" It starts in {first} and ends in {last}."));
        }
    }
    let mut parts = Vec::new();
    if counts.clicks > 0 {
        parts.push(plural(counts.clicks, "click", "clicks"));
    }
    if counts.typing > 0 {
        parts.push(plural(counts.typing, "typed entry", "typed entries"));
    }
    if counts.keys > 0 {
        parts.push(plural(counts.keys, "key press", "key presses"));
    }
    if counts.scrolls > 0 {
        parts.push(plural(counts.scrolls, "scroll", "scrolls"));
    }
    if counts.switches > 0 {
        parts.push(plural(counts.switches, "window switch", "window switches"));
    }
    if counts.comments > 0 {
        parts.push(plural(counts.comments, "comment", "comments"));
    }
    if counts.screenshots > 0 {
        parts.push(plural(
            counts.screenshots,
            "extra screenshot",
            "extra screenshots",
        ));
    }
    if !parts.is_empty() {
        let joined = list_words(&parts);
        let mut chars = joined.chars();
        if let Some(first) = chars.next() {
            text.push(' ');
            text.extend(first.to_uppercase());
            text.push_str(chars.as_str());
            text.push('.');
        }
    }
    if counts.hidden > 0 {
        text.push_str(&format!(
            " {} hidden for privacy.",
            if counts.hidden == 1 {
                "1 typed entry is".to_string()
            } else {
                format!("{} typed entries are", counts.hidden)
            }
        ));
    }
    if let Some(longest) = pauses.iter().max_by_key(|pause| pause.ms) {
        text.push_str(&format!(
            " The longest pause is {} after step {}.",
            duration(longest.ms),
            longest.after
        ));
    }
    text
}

/// The steps as plain text, for the clipboard and the text export.
pub fn text_report(session: &Session, summary: &Summary, notes: bool) -> String {
    let mut out = String::new();
    let title = if session.title.is_empty() {
        summary.title.clone()
    } else {
        session.title.clone()
    };
    out.push_str(&title);
    out.push('\n');
    out.push_str(&summary.overview);
    out.push_str("\n\n");
    for (index, step) in session.steps.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", index + 1, step.description));
        if notes && !step.note.trim().is_empty() {
            for line in step.note.trim().lines() {
                out.push_str(&format!("   {line}\n"));
            }
        }
    }
    if let Some(system) = session.system.as_ref() {
        out.push('\n');
        if !system.os.is_empty() {
            out.push_str(&format!("Recorded on {}", system.os));
        }
        if !system.monitors.is_empty() {
            let screens: Vec<String> = system
                .monitors
                .iter()
                .map(|monitor| {
                    format!("{}x{} at {}%", monitor.width, monitor.height, monitor.scale)
                })
                .collect();
            out.push_str(&format!(", screens {}", screens.join(", ")));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{describe, duration, summary};
    use crate::steps::library::{Session, Step};
    use crate::steps::uia::Element;

    fn step(kind: &str) -> Step {
        Step {
            kind: kind.into(),
            app: "Notepad".into(),
            window: "Untitled - Notepad".into(),
            ..Step::default()
        }
    }

    #[test]
    fn a_click_names_the_control_and_the_window() {
        let mut click = step("click");
        click.element = Some(Element {
            name: "Save".into(),
            control_type: "menu item".into(),
            parent: "File".into(),
            parent_type: "menu".into(),
            ..Element::default()
        });
        assert_eq!(
            describe(&click),
            "Click \u{201c}Save\u{201d} menu item in the \u{201c}File\u{201d} menu in \u{201c}Untitled - Notepad\u{201d}"
        );
    }

    #[test]
    fn typing_is_hidden_when_masked() {
        let mut typed = step("type");
        typed.text = "secret".into();
        typed.masked = true;
        typed.keys = "Enter".into();
        let sentence = describe(&typed);
        assert!(sentence.contains("hidden text"));
        assert!(!sentence.contains("secret"));
        assert!(sentence.ends_with("and press Enter"));
    }

    #[test]
    fn repeated_keys_are_counted() {
        let mut keys = step("keys");
        keys.keys = "Ctrl+Z".into();
        keys.count = 3;
        assert!(describe(&keys).starts_with("Press Ctrl+Z 3 times"));
    }

    #[test]
    fn the_summary_groups_programs_and_finds_pauses() {
        let mut first = step("click");
        first.at = 1_000;
        let mut second = step("click");
        second.at = 40_000;
        let mut third = step("focus");
        third.app = "Excel".into();
        third.at = 41_000;
        let session = Session {
            steps: vec![first, second, third],
            duration_ms: 42_000,
            ..Session::default()
        };
        let summary = summary(&session);
        assert_eq!(summary.sections.len(), 2);
        assert_eq!(summary.apps.len(), 2);
        assert_eq!(summary.pauses.len(), 1);
        assert_eq!(summary.pauses[0].after, 1);
        assert_eq!(summary.title, "Steps in Notepad and Excel");
        assert!(
            summary
                .overview
                .starts_with("3 steps over 42 s in Notepad and Excel.")
        );
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration(5_000), "5 s");
        assert_eq!(duration(125_000), "2 min 5 s");
        assert_eq!(duration(3_720_000), "1 h 2 min");
    }
}
