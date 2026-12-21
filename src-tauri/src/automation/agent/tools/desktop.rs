//! Tools that drive the Windows desktop. Registered only when Settings allows it,
//! and only for a run whose access includes the desktop. Helpers never get them.

use serde_json::{Value, json};

use crate::automation::desktop::{self, DesktopWindow};
use crate::automation::desktop_a11y::{self, DesktopControl};
use crate::automation::desktop_programs;
use crate::automation::flows::{self, FlowStep};
use crate::automation::{self, fill_secrets, jpeg_data_url, mask_secrets};

use super::super::runs::{self, AgentAccess};
use super::{Ctx, Done, Kind, Tool, arg_bool, arg_f64, arg_str, halt, object, step, tool};

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "read_screen",
            "Read the controls of one window through UI Automation. Returns [d1] role \"name\" lines. click_control and type_control use these refs. No screenshot. Prefer this over look_screen.",
            object(
                json!({
                    "window": { "type": "string", "description": "Window id from list_windows. Optional when only one window is allowed." }
                }),
                &[],
            ),
            Kind::Read,
            false,
            read_screen,
        ),
        tool(
            "click_control",
            "Activate a control from the latest read_screen by its ref, such as d12.",
            object(
                json!({ "ref": { "type": "string", "description": "Ref from the latest read_screen, such as d12." } }),
                &["ref"],
            ),
            Kind::Page,
            false,
            click_control,
        ),
        tool(
            "type_control",
            "Type into a control from the latest read_screen. Replaces the control's value when it has one.",
            object(
                json!({
                    "ref": { "type": "string" },
                    "text": { "type": "string" }
                }),
                &["ref", "text"],
            ),
            Kind::Page,
            false,
            type_control,
        ),
        tool(
            "look_screen",
            "Screenshot the whole desktop, or one window when window is set. click_screen, drag_screen and scroll_screen use this image's pixels. Use this only when read_screen has no ref for the target.",
            object(
                json!({
                    "window": { "type": "string", "description": "Window id from list_windows. Omit it to shoot the whole desktop, or the only allowed window." }
                }),
                &[],
            ),
            Kind::Read,
            false,
            look_screen,
        ),
        tool(
            "click_screen",
            "Click the latest look_screen image. x and y are pixels of that image.",
            object(
                json!({
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "double"] }
                }),
                &["x", "y"],
            ),
            Kind::Page,
            false,
            click_screen,
        ),
        tool(
            "drag_screen",
            "Drag on the latest look_screen image. Coordinates are pixels of that image.",
            object(
                json!({
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "toX": { "type": "number" },
                    "toY": { "type": "number" }
                }),
                &["x", "y", "toX", "toY"],
            ),
            Kind::Page,
            false,
            drag_screen,
        ),
        tool(
            "scroll_screen",
            "Scroll at a point on the latest look_screen image. delta is wheel notches; positive scrolls up.",
            object(
                json!({
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "delta": { "type": "number" }
                }),
                &["x", "y"],
            ),
            Kind::Page,
            false,
            scroll_screen,
        ),
        tool(
            "type_screen",
            "Type text into the focused window, or the allowed window when desktop access is limited.",
            object(json!({ "text": { "type": "string" } }), &["text"]),
            Kind::Page,
            false,
            type_screen,
        ),
        tool(
            "key_screen",
            "Press a named key in the focused window. key is enter, escape, tab, backspace, delete, arrows, home, end, pageup, pagedown, space, f1 through f12, or one letter or digit.",
            object(
                json!({
                    "key": { "type": "string" },
                    "ctrl": { "type": "boolean" },
                    "alt": { "type": "boolean" },
                    "shift": { "type": "boolean" },
                    "win": { "type": "boolean" }
                }),
                &["key"],
            ),
            Kind::Page,
            false,
            key_screen,
        ),
        tool(
            "focus_window",
            "Bring an allowed window to the front. Restores it when it is minimized.",
            object(
                json!({ "window": { "type": "string", "description": "Window id from list_windows." } }),
                &["window"],
            ),
            Kind::Page,
            false,
            focus_window,
        ),
        tool(
            "open_program",
            "Open a program the user allowed in Permissions. program is its name or exe, such as Notepad or notepad.exe. Other programs are refused.",
            object(
                json!({
                    "program": { "type": "string", "description": "Name or exe of an allowed program." }
                }),
                &["program"],
            ),
            Kind::Page,
            false,
            open_program,
        ),
        tool(
            "list_windows",
            "List windows the run may use, with their ids and screen rectangles.",
            object(json!({}), &[]),
            Kind::Read,
            false,
            list_windows,
        ),
    ]
}

fn read_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let window = target_window(ctx, window_arg(args), true)?;
    halt(ctx)?;
    let tree = desktop_a11y::read_window(&window)?;
    runs::set_controls(ctx.id, tree.controls, &window.id);
    step(format!("Read {}", window_label(&window)), tree.text)
}

fn click_control(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let raw = control_ref(args)?;
    let controls = runs::screen_controls(ctx.id);
    let control = desktop_a11y::lookup(&controls, &raw)?.clone();
    let window = window_for_control(ctx, &control)?;
    halt(ctx)?;
    let hit = desktop_a11y::click_control(&window, &control)?;
    record(
        ctx,
        FlowStep {
            kind: "desktopClick".into(),
            x: Some(hit.x),
            y: Some(hit.y),
            ..flows::new_step()
        },
    );
    step(
        format!("{} {}", hit.how, control_label(&control)),
        format!("{} {}.", hit.how, control_label(&control)),
    )
}

fn type_control(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let raw = control_ref(args)?;
    let text_raw = arg_str(args, "text");
    if text_raw.is_empty() {
        return Err("Missing \"text\".".into());
    }
    let (text, _) = fill_secrets(ctx.app, &text_raw)?;
    let controls = runs::screen_controls(ctx.id);
    let control = desktop_a11y::lookup(&controls, &raw)?.clone();
    let window = window_for_control(ctx, &control)?;
    halt(ctx)?;
    let how = desktop_a11y::type_control(&window, &control, &text)?;
    record(
        ctx,
        FlowStep {
            kind: "desktopType".into(),
            text: text_raw.clone(),
            ..flows::new_step()
        },
    );
    step(
        format!(
            "Type \"{}\" into {}",
            automation::clip(&mask_secrets(&text_raw), 80),
            control_label(&control)
        ),
        how,
    )
}

fn look_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let access = runs::access(ctx.id);
    let requested = window_arg(args);
    halt(ctx)?;
    let (capture, label) = if access.desktop_scope == "windows" || !requested.is_empty() {
        let window = target_window(ctx, requested, false)?;
        let capture = desktop::capture_window(&window)?;
        (capture, window.title)
    } else {
        (desktop::capture_desktop()?, String::new())
    };
    let thumb = crate::automation::driver::shrink_jpeg(&capture.shot.bytes, 480, 60)?;
    runs::set_screen(
        ctx.app,
        ctx.id,
        jpeg_data_url(&thumb.bytes),
        capture.frame.clone(),
        &label,
    );
    ctx.image = Some(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        &capture.shot.bytes,
    ));
    let where_ = if label.is_empty() {
        "the desktop".to_string()
    } else {
        label
    };
    step(
        format!("Look at {where_}"),
        format!(
            "Screenshot attached, {}x{} pixels. click_screen uses these pixels.",
            capture.shot.width, capture.shot.height
        ),
    )
}

fn click_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let x = arg_f64(args, "x").ok_or("Missing \"x\".")?;
    let y = arg_f64(args, "y").ok_or("Missing \"y\".")?;
    let button = match arg_str(args, "button").as_str() {
        "" | "left" => "left",
        "right" => "right",
        "double" => "double",
        _ => return Err("button is left, right, or double.".into()),
    };
    let (screen_x, screen_y) = screen_point(ctx, x, y)?;
    ensure_inside(ctx, screen_x, screen_y)?;
    halt(ctx)?;
    desktop::click_button(screen_x, screen_y, button)?;
    record(
        ctx,
        FlowStep {
            kind: "desktopClick".into(),
            x: Some(screen_x),
            y: Some(screen_y),
            keys: if button == "right" {
                "right".into()
            } else {
                String::new()
            },
            clicks: if button == "double" { 2 } else { 1 },
            ..flows::new_step()
        },
    );
    step(
        format!("Click the screen at {}, {}", x.round(), y.round()),
        "Clicked.",
    )
}

fn drag_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let x = arg_f64(args, "x").ok_or("Missing \"x\".")?;
    let y = arg_f64(args, "y").ok_or("Missing \"y\".")?;
    let to_x = arg_f64(args, "toX").ok_or("Missing \"toX\".")?;
    let to_y = arg_f64(args, "toY").ok_or("Missing \"toY\".")?;
    let (from_x, from_y) = screen_point(ctx, x, y)?;
    let (end_x, end_y) = screen_point(ctx, to_x, to_y)?;
    ensure_inside(ctx, from_x, from_y)?;
    ensure_inside(ctx, end_x, end_y)?;
    halt(ctx)?;
    desktop::drag(from_x, from_y, end_x, end_y)?;
    record(
        ctx,
        FlowStep {
            kind: "desktopDrag".into(),
            x: Some(from_x),
            y: Some(from_y),
            to_x: Some(end_x),
            to_y: Some(end_y),
            ..flows::new_step()
        },
    );
    step("Drag on the screen", "Dragged.")
}

fn scroll_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let x = arg_f64(args, "x").ok_or("Missing \"x\".")?;
    let y = arg_f64(args, "y").ok_or("Missing \"y\".")?;
    let delta = arg_f64(args, "delta").unwrap_or(-3.0).round() as i32;
    let (screen_x, screen_y) = screen_point(ctx, x, y)?;
    ensure_inside(ctx, screen_x, screen_y)?;
    halt(ctx)?;
    focus_active(ctx)?;
    desktop::scroll(screen_x, screen_y, delta)?;
    step(format!("Scroll the screen by {delta}"), "Scrolled.")
}

fn type_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let raw = arg_str(args, "text");
    if raw.is_empty() {
        return Err("Missing \"text\".".into());
    }
    let (text, _) = fill_secrets(ctx.app, &raw)?;
    halt(ctx)?;
    focus_active(ctx)?;
    desktop::type_text(&text)?;
    record(
        ctx,
        FlowStep {
            kind: "desktopType".into(),
            text: raw.clone(),
            ..flows::new_step()
        },
    );
    step(
        format!(
            "Type \"{}\" on the desktop",
            automation::clip(&mask_secrets(&raw), 80)
        ),
        "Typed.",
    )
}

fn key_screen(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let key = arg_str(args, "key");
    if key.is_empty() {
        return Err("Missing \"key\".".into());
    }
    halt(ctx)?;
    focus_active(ctx)?;
    desktop::press_key(
        &key,
        arg_bool(args, "ctrl", false),
        arg_bool(args, "alt", false),
        arg_bool(args, "shift", false),
        arg_bool(args, "win", false),
    )?;
    step(format!("Press {key}"), "Pressed.")
}

fn focus_window(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let window = target_window(ctx, window_arg(args), false)?;
    halt(ctx)?;
    desktop::focus(&window)?;
    runs::set_controls(ctx.id, runs::screen_controls(ctx.id), &window.id);
    step(
        format!("Focus {}", window_label(&window)),
        "Brought it forward.",
    )
}

fn open_program(ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let access = runs::access(ctx.id);
    let program =
        desktop_programs::match_program(&access.allowed_programs, &arg_str(args, "program"))?
            .clone();
    halt(ctx)?;
    desktop_programs::launch(&program)?;
    std::thread::sleep(std::time::Duration::from_millis(600));
    let window = desktop::list_windows().into_iter().find(|window| {
        desktop_programs::controls_window(&program, &window.exe) && !window.minimized
    });
    let detail = if let Some(window) = &window {
        runs::set_controls(ctx.id, runs::screen_controls(ctx.id), &window.id);
        format!("Opened {}. Window id={}.", program.name, window.id)
    } else {
        format!("Opened {}.", program.name)
    };
    step(format!("Open {}", program.name), detail)
}

fn list_windows(ctx: &mut Ctx, _args: &Value) -> Result<Done, String> {
    runs::approve_desktop(ctx.app, ctx.id)?;
    let access = runs::access(ctx.id);
    let windows = visible_windows(&access);
    step(
        "List windows",
        if windows.is_empty() {
            if access.desktop_scope == "windows" {
                "None of the chosen windows are open.".into()
            } else {
                "No visible windows.".into()
            }
        } else {
            windows
                .iter()
                .map(desktop::format_window)
                .collect::<Vec<_>>()
                .join("\n")
        },
    )
}

fn window_arg(args: &Value) -> String {
    arg_str(args, "window")
}

fn control_ref(args: &Value) -> Result<String, String> {
    match args.get("ref") {
        Some(Value::String(text)) if !text.trim().is_empty() => Ok(text.trim().to_string()),
        Some(Value::Number(number)) => Ok(format!("d{}", number.as_u64().unwrap_or(0))),
        _ => Err("Missing \"ref\".".into()),
    }
}

fn screen_point(ctx: &Ctx, x: f64, y: f64) -> Result<(f64, f64), String> {
    desktop::image_point(&runs::screen_frame(ctx.id), x, y)
}

fn ensure_inside(ctx: &Ctx, x: f64, y: f64) -> Result<(), String> {
    let access = runs::access(ctx.id);
    if access.desktop_scope != "windows" {
        return Ok(());
    }
    let windows = visible_windows(&access);
    if windows.iter().any(|window| window.contains(x, y)) {
        Ok(())
    } else {
        Err("That point is outside the chosen windows. Call look_screen again.".into())
    }
}

/// Focuses the window this run is working in when access is limited to windows.
fn focus_active(ctx: &Ctx) -> Result<(), String> {
    let access = runs::access(ctx.id);
    if access.desktop_scope != "windows" {
        return Ok(());
    }
    let windows = visible_windows(&access);
    let active = runs::active_window(ctx.id);
    let window = windows
        .iter()
        .find(|window| window.id == active)
        .or_else(|| (windows.len() == 1).then(|| &windows[0]));
    match window {
        Some(window) => desktop::focus(window),
        None if windows.is_empty() => Err("None of the chosen windows are open.".into()),
        None => Err("Call read_screen or look_screen for the window to type into.".into()),
    }
}

fn window_for_control(ctx: &Ctx, control: &DesktopControl) -> Result<DesktopWindow, String> {
    target_window(ctx, control.window_id.clone(), false)
}

/// `reading` is true for read_screen: the whole desktop reads the foreground window when no id is given.
fn target_window(ctx: &Ctx, requested: String, reading: bool) -> Result<DesktopWindow, String> {
    let access = runs::access(ctx.id);
    let requested = requested.trim().to_string();
    if access.desktop_scope == "windows" {
        let windows = visible_windows(&access);
        if windows.is_empty() {
            return Err("None of the chosen windows are open.".into());
        }
        if requested.is_empty() {
            if windows.len() == 1 {
                return windows
                    .into_iter()
                    .next()
                    .ok_or_else(|| "None of the chosen windows are open.".to_string());
            }
            return Err(format!(
                "Name a window. Allowed windows:\n{}",
                windows
                    .iter()
                    .map(desktop::format_window)
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        return windows
            .into_iter()
            .find(|window| window.id == requested)
            .ok_or_else(|| "That window is not one of the chosen windows.".to_string());
    }
    if !requested.is_empty() {
        return desktop::list_windows()
            .into_iter()
            .find(|window| window.id == requested)
            .ok_or_else(|| "That window is not open.".to_string());
    }
    if reading {
        return desktop::foreground_window().ok_or_else(|| "No window is in front.".to_string());
    }
    Err("Name a window, or omit it to shoot the whole desktop.".into())
}

fn visible_windows(access: &AgentAccess) -> Vec<DesktopWindow> {
    let live = desktop::list_windows();
    if access.desktop_scope != "windows" {
        return live;
    }
    let mut found = Vec::new();
    for saved in &access.allowed_windows {
        if let Some(window) = live.iter().find(|window| window.id == saved.id) {
            found.push(window.clone());
            continue;
        }
        if saved.exe.is_empty() {
            continue;
        }
        if let Some(window) = live.iter().find(|window| {
            window.exe.eq_ignore_ascii_case(&saved.exe) && window.title == saved.title
        }) {
            found.push(window.clone());
        }
    }
    for window in &live {
        if found.iter().any(|saved| saved.id == window.id) {
            continue;
        }
        if access
            .allowed_programs
            .iter()
            .any(|program| desktop_programs::controls_window(program, &window.exe))
        {
            found.push(window.clone());
        }
    }
    found
}

fn window_label(window: &DesktopWindow) -> String {
    if window.title.is_empty() {
        window.exe.clone()
    } else {
        window.title.clone()
    }
}

fn control_label(control: &DesktopControl) -> String {
    if control.name.is_empty() {
        control.role.clone()
    } else {
        format!("{} \"{}\"", control.role, control.name)
    }
}

fn record(ctx: &mut Ctx, step: FlowStep) {
    ctx.flow.push(step);
}
