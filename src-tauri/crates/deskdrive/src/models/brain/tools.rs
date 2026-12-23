//! Only complete function calls become control updates. No partial text or
//! provider-supplied sequence number can execute a desktop action.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    BrainEvent, Ctx, ModelError,
    displays::{Display, View},
};
use crate::{
    control::{Action, Envelope, Update},
    desktop::{MouseButton, NormPoint, Rect},
    models::Target,
    overlay::OverlayShape,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FinishOnSuccess {
    #[default]
    Never,
    OnExecuted,
    OnConfirmed,
}

impl FinishOnSuccess {
    fn for_tool(name: &str) -> Self {
        match name {
            "annotate" | "circle" | "box" | "arrow" | "label" | "clear" | "key" | "text"
            | "move" => Self::OnExecuted,
            "click" | "drag" | "scroll" => Self::OnConfirmed,
            _ => Self::Never,
        }
    }
}

pub(super) async fn publish(
    events: &super::transport::Events<BrainEvent>,
    batch: Vec<BrainEvent>,
) -> Result<(), ModelError> {
    if batch.len() > 1
        && let Some(p) = crate::performance::current()
    {
        if batch.len() > usize::from(p.sequence.clamp(1, 8)) {
            return Err(invalid(
                "Action batch exceeds the configured sequence length",
            ));
        }
        let steps = batch
            .into_iter()
            .map(|event| match event {
                BrainEvent::Update { envelope, update } => Ok((envelope, update)),
                _ => Err(invalid("Expected a desktop action")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        return events.emit(BrainEvent::Sequence(steps)).await;
    }
    for event in batch {
        events.emit(event).await?;
    }
    Ok(())
}

fn declarations(motor: super::MotorMode) -> Vec<Value> {
    for_view(motor, View::Missing, false)
}

pub(super) fn for_view(motor: super::MotorMode, view: View, live: bool) -> Vec<Value> {
    let coordinate = json!({"type":"number", "minimum":0, "maximum":1});
    let mut point = json!({
        "type":"object",
        "description":"Center of the target in the latest screenshot. Divide horizontal position by image width and vertical position by image height independently, including on ultrawide or cropped images. Top left (0,0), bottom right (1,1). Never use pixels or [0,1000].",
        "properties":{"x":coordinate,"y":coordinate},"required":["x","y"]
    });
    let multi = view.numbered()
        || (view == View::Missing && crate::performance::current().is_some_and(|p| p.region == 0));
    let monitor = json!({"type":"integer","minimum":1,
        "description":if live {"Blue monitor badge number."} else {"Required for numbered screens only. The blue N/total badge identifies monitor N. Cyan marks its position in the desktop. Use coordinates local to that image. Wait for the relevant monitor before acting. Never target the badge."}});
    if multi {
        point["properties"]["monitor"] = monitor.clone();
    }
    if live {
        point["description"] = json!("Normalized image coordinates in [0,1].");
    }
    let string = json!({"type":"string"});
    let automation = cfg!(windows) && crate::performance::current().is_some_and(|p| p.automation);
    let guidance = match motor {
        _ if automation => {
            r#"Use {"query":"exact visible label"} for a unique named control in the active window. For unlabeled controls or if lookup fails, inspect the current screenshot and use a normalized point only when unambiguous."#
        }
        super::MotorMode::Grounded => {
            r#"Provide an object with a short query naming only the visible control label (2-4 words, e.g. Issues tab, without surrounding landmarks). A grounding model locates the target. Reserve point coordinates for explicit or unlabeled locations."#
        }
        super::MotorMode::Direct => {
            r#"Use {"point":{"x":0.75,"y":0.2}} with normalized screen coordinates for a clearly visible target. Text grounding is unavailable."#
        }
        super::MotorMode::Unspecified => {
            r#"Prefer {"point":{"x":0.75,"y":0.2}} for visible controls. Use {"query":"button label"} only with a grounding model."#
        }
    };
    let guidance = if live {
        "Use one field only."
    } else {
        guidance
    };
    let target = if motor == super::MotorMode::Direct && !automation {
        json!({
            "type":"object",
            "description":if live { guidance.into() } else { format!("Send exactly one target field, never both query and point. {guidance} If the requested control is absent, obscured or ambiguous, explain that without acting. Never guess its position.") },
            "properties":{"point":point},
            "required":["point"]
        })
    } else {
        json!({
            "type":"object",
            "description":if live { guidance.into() } else { format!("Send exactly one target field, never both query and point. {guidance} If the requested control is absent, obscured or ambiguous, explain that without acting. Never guess its position.") },
            "properties":{"query":string,"point":point}
        })
    };
    let signed = json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX});
    let size = json!({"type":"integer","minimum":1,"maximum":u32::MAX});
    let mut rect = json!({
        "type":"object",
        "properties":{
            "x":signed, "y":signed, "width":size, "height":size
        },
        "required":["x","y","width","height"]
    });
    if multi {
        rect["properties"]["monitor"] = monitor;
        rect["description"] =
            json!("For numbered screens use physical pixels relative to that monitor's top left.");
    }
    let function = |name: &str, description: &str, properties: Value, required: &[&str]| {
        let mut description = description.to_owned();
        if name == "key"
            && let Some(p) = crate::performance::current()
        {
            description.push_str(&format!(" Send up to {} calls together for a same-window sequence. Use only keyboard input or named controls for subsequent steps. Stop before changing focus or when a new observation is needed.",p.sequence.clamp(1,8)));
        }
        json!({"name":name,"description":description,"parameters":{
            "type":"object","properties":properties,"required":required
        }})
    };
    let drawing = |description: &str| {
        format!(
            "{description} Use at most one drawing tool call per turn. Use annotate for up to 16 shapes in one update."
        )
    };
    vec![
        function(
            "move",
            "Hover the pointer without clicking. Do not call move before click, drag, or scroll.",
            json!({"target":target}),
            &["target"],
        ),
        function(
            "click",
            "Move the pointer to a target and click it (defaults to one left click; no separate move call needed). After clicking, inspect the updated screenshot: if the requested change is now visible (even if verification reports uncertain), finish by replying briefly with no tool calls instead of clicking again.",
            json!({"target":target,
            "button":{"type":"string","enum":["left","middle","right"]},"count":{"type":"integer","minimum":1,"maximum":u8::MAX}}),
            &["target"],
        ),
        function(
            "drag",
            "Drag from one target to another. After acting, inspect the updated screenshot before repeating.",
            json!({"from":target,"to":target}),
            &["from", "to"],
        ),
        function(
            "scroll",
            "Scroll in whole mouse-wheel ticks. Positive scrolls up, negative scrolls down. Use 3 ticks for a small scroll or 8 for approximately one page. Use 1 to 20 ticks in either direction. Never use pixel distances. Inspect the updated screenshot before repeating.",
            json!({"target":target,"delta":{"type":"integer","minimum":-20,"maximum":20}}),
            &["target", "delta"],
        ),
        function(
            "key",
            r#"Press a key chord. Supply separate key names, e.g. ["Ctrl","L"]."#,
            json!({"chord":{"type":"array","items":string}}),
            &["chord"],
        ),
        function(
            "text",
            "Enter the exact text once in a confirmed editor. Check the insertion point and preserve existing content. Verify the updated view before reporting success.",
            json!({"text":string}),
            &["text"],
        ),
        function(
            "inspect",
            "Inspect the screen or target",
            json!({"target":target}),
            &[],
        ),
        function(
            "wait",
            "Wait for a whole number of milliseconds",
            json!({"ms":{"type":"integer","minimum":0}}),
            &["ms"],
        ),
        function(
            "circle",
            &drawing("Draw a circle at a point in [0,1] with radius_px > 0."),
            json!({"center":point,"radius_px":{"type":"number","description":"Radius in pixels, greater than zero."}}),
            &["center", "radius_px"],
        ),
        function(
            "box",
            &drawing("Outline a rectangle in desktop pixels."),
            json!({"bounds":rect}),
            &["bounds"],
        ),
        function(
            "arrow",
            &drawing("Draw an arrow between points in [0,1]."),
            json!({"from":point,"to":point}),
            &["from", "to"],
        ),
        function(
            "label",
            &drawing("Place a text label at a point in [0,1]."),
            json!({"at":point,"text":string}),
            &["at", "text"],
        ),
        function(
            "annotate",
            "Draw up to 16 shapes in one update. Use at most one drawing tool call per turn. Points use [0,1], boxes use desktop pixels, and radius_px > 0.",
            json!({"shapes":{
                "type":"array",
                "description":"1 to 16 overlay shapes; each item supplies one of circle, box, arrow, or label.",
                "items":{"type":"object","properties":{
                    "circle":{"type":"object","properties":{
                        "center":point,"radius_px":{"type":"number"}
                    },"required":["center","radius_px"]},
                    "box":{"type":"object","properties":{"bounds":rect},"required":["bounds"]},
                    "arrow":{"type":"object","properties":{"from":point,"to":point},"required":["from","to"]},
                    "label":{"type":"object","properties":{"at":point,"text":string},"required":["at","text"]}
                }}
            }}),
            &["shapes"],
        ),
        function("clear", &drawing("Clear the annotations."), json!({}), &[]),
        function(
            "semantic_action",
            "Request a native action such as focus_window, launch_app, open_url or clipboard_paste. Use click or key to minimize or close a window.",
            json!({
                "intent":string,
                "target":{"type":"string","description":"Plain text such as a window title, application name, URL or paste content."},
                "expected_effect":{"type":"string","description":"Describe the expected change for verification."}
            }),
            &["intent", "target", "expected_effect"],
        ),
    ]
}

#[test]
fn model_tools_cannot_end_the_session() {
    let tools = chat_declarations(super::MotorMode::Direct, View::Missing);
    assert!(tools.iter().any(|tool| tool["name"] == "click"));
    assert!(!tools.iter().any(|tool| tool["name"] == "stop"));
    assert!(update("stop", json!({})).is_err());
}

pub(super) fn chat_declarations(motor: super::MotorMode, view: View) -> Vec<Value> {
    let mut tools = for_view(motor, view, false);
    for tool in &mut tools {
        if FinishOnSuccess::for_tool(tool["name"].as_str().unwrap_or_default())
            != FinishOnSuccess::Never
        {
            tool["parameters"]["properties"]["finish_on_success"] = json!({
                "type":"boolean",
                "description":"Set true when this single action completes the user's request and no further step or written answer is needed."
            });
        }
    }
    tools
}

pub(super) fn chat_update(
    name: &str,
    args: Value,
    scene: &Scene,
) -> Result<(Update, FinishOnSuccess), ModelError> {
    let finish = match args.get("finish_on_success") {
        None | Some(Value::Null | Value::Bool(false)) => FinishOnSuccess::Never,
        Some(Value::Bool(true)) => FinishOnSuccess::for_tool(name),
        Some(_) => {
            let err = invalid("finish_on_success must be a boolean");
            warn_rejected(name, &args, &err);
            return Err(err);
        }
    };
    Ok((scene.update(name, args)?, finish))
}

// Only declared field names and numbers in numeric fields are safe to show.
// The schema also bounds recursion and output size regardless of the payload.
fn sanitized(args: &Value, schema: &Value) -> Value {
    match args {
        Value::Object(fields) => {
            let mut summary = serde_json::Map::new();
            if let Some(properties) = schema["properties"].as_object() {
                for (key, property) in properties {
                    if let Some(value) = fields.get(key) {
                        summary.insert(key.clone(), sanitized(value, property));
                    }
                }
            }
            if fields.len() > summary.len() {
                summary.insert("extra_fields".into(), json!(fields.len() - summary.len()));
            }
            Value::Object(summary)
        }
        Value::Number(_) if matches!(schema["type"].as_str(), Some("number" | "integer")) => {
            args.clone()
        }
        Value::Number(_) => json!("<number>"),
        Value::String(_) => json!("<string>"),
        Value::Array(items) => json!({"items":items.len()}),
        Value::Bool(_) | Value::Null => args.clone(),
    }
}

pub(super) fn warn_rejected(name: &str, args: &Value, error: &ModelError) {
    let tool = declarations(super::MotorMode::Unspecified)
        .into_iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or_default();
    tracing::warn!(
        tool = tool["name"].as_str().unwrap_or("<unknown>"),
        reason = %error,
        args = %sanitized(args, &tool["parameters"]),
        "Rejected desktop tool call"
    );
}

#[cfg(test)]
fn update(name: &str, args: Value) -> Result<Update, ModelError> {
    Scene {
        view: View::Unnumbered,
        ..Default::default()
    }
    .update(name, args)
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::Protocol(message.into())
}

// Live can encode an integer as 1.0. Never round fractional values or
// saturate a conversion. Keep native JSON integers at their full precision.
fn integer<T: TryFrom<i128>>(value: &Value, expected: &str) -> Result<T, ModelError> {
    value
        .as_number()
        .and_then(|n| {
            n.as_i128().or_else(|| {
                let f = n.as_f64()?;
                (f.fract() == 0.0 && f.abs() < (1u64 << 53) as f64).then_some(f as i128)
            })
        })
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| invalid(expected))
}

fn point(value: &Value, field: &str, scene: &Scene) -> Result<NormPoint, ModelError> {
    let axis = |key: &str| {
        value[key]
            .as_f64()
            .ok_or_else(|| invalid(format!("{field}.{key} must be a number in [0,1]")))
    };
    let local = NormPoint {
        x: axis("x")?,
        y: axis("y")?,
    };
    let Some(display) = scene.display(value, field)? else {
        return Ok(local);
    };
    check_point(field, local)?;
    local
        .to_pixel(display.bounds)
        .and_then(|(x, y)| NormPoint::from_pixel(display.desktop, x, y))
        .map_err(|_| invalid("Invalid monitor coordinates"))
}

fn rect(value: &Value, field: &str, scene: &Scene) -> Result<Rect, ModelError> {
    let mut bounds = Rect {
        x: integer(
            &value["x"],
            &format!("{field}.x must be a signed 32-bit pixel coordinate"),
        )?,
        y: integer(
            &value["y"],
            &format!("{field}.y must be a signed 32-bit pixel coordinate"),
        )?,
        width: integer(
            &value["width"],
            &format!("{field}.width must be a positive 32-bit integer in pixels"),
        )?,
        height: integer(
            &value["height"],
            &format!("{field}.height must be a positive 32-bit integer in pixels"),
        )?,
    };
    if let Some(display) = scene.display(value, field)? {
        let b = display.bounds;
        if bounds.x < 0
            || bounds.y < 0
            || bounds.width > b.width
            || bounds.height > b.height
            || bounds.x as u32 > b.width - bounds.width
            || bounds.y as u32 > b.height - bounds.height
        {
            return Err(invalid("Box lies outside the selected monitor"));
        }
        bounds.x = bounds
            .x
            .checked_add(b.x)
            .ok_or_else(|| invalid("Invalid box x"))?;
        bounds.y = bounds
            .y
            .checked_add(b.y)
            .ok_or_else(|| invalid("Invalid box y"))?;
    }
    Ok(bounds)
}

fn overlay_shape(value: &Value, index: usize, scene: &Scene) -> Result<OverlayShape, ModelError> {
    let prefix = format!("shapes[{index}]");
    let Some(entries) = value.as_object().filter(|entries| entries.len() == 1) else {
        return Err(invalid(format!(
            "{prefix} must be an object specifying exactly one of circle, box, arrow or label"
        )));
    };
    let (kind, body) = entries.iter().next().expect("checked len == 1");
    let kind = match kind.as_str() {
        "circle" | "box" | "arrow" | "label" => kind.as_str(),
        _ => {
            return Err(invalid(format!(
                "{prefix} must specify one of circle, box, arrow or label"
            )));
        }
    };
    if !body.is_object() {
        return Err(invalid(format!("{prefix}.{kind} must be a JSON object")));
    }
    match kind {
        "circle" => Ok(OverlayShape::Circle {
            center: point(&body["center"], &format!("{prefix}.circle.center"), scene)?,
            radius_px: body["radius_px"].as_f64().ok_or_else(|| {
                invalid(format!(
                    "{prefix}.circle.radius_px must be a positive number in pixels"
                ))
            })?,
        }),
        "box" => Ok(OverlayShape::Box {
            bounds: rect(&body["bounds"], &format!("{prefix}.box.bounds"), scene)?,
        }),
        "arrow" => Ok(OverlayShape::Arrow {
            from: point(&body["from"], &format!("{prefix}.arrow.from"), scene)?,
            to: point(&body["to"], &format!("{prefix}.arrow.to"), scene)?,
        }),
        "label" => Ok(OverlayShape::Label {
            at: point(&body["at"], &format!("{prefix}.label.at"), scene)?,
            text: body["text"]
                .as_str()
                .map(String::from)
                .ok_or_else(|| invalid(format!("{prefix}.label.text must be a string")))?,
        }),
        _ => Err(invalid(format!(
            "{prefix} must specify one of circle, box, arrow or label"
        ))),
    }
}

fn target(value: &Value, field: &str, scene: &Scene) -> Result<Target, ModelError> {
    if let Some(query) = value.as_str() {
        let trimmed = query.trim();
        let stripped = trimmed
            .get(..6)
            .filter(|prefix| prefix.eq_ignore_ascii_case("query:"))
            .map(|_| trimmed[6..].trim())
            .filter(|rest| !rest.is_empty());
        return Ok(Target::Query(stripped.unwrap_or(query).into()));
    }
    if let Some(fields) = value.as_object().filter(|fields| fields.len() == 1) {
        if let Some(query) = fields.get("query").and_then(Value::as_str) {
            return Ok(Target::Query(query.into()));
        }
        if let Some(p) = fields.get("point") {
            return point(p, &format!("{field}.point"), scene).map(Target::Point);
        }
    }
    Err(invalid(format!(
        r#"{field} must contain exactly one of {{"query":"label"}} or {{"point":{{"x":0.5,"y":0.5}}}} with coordinates in [0,1]"#
    )))
}

fn click_target(value: &Value, scene: &Scene) -> Result<Target, ModelError> {
    if let Some(fields) = value.as_object().filter(|fields| fields.len() == 2)
        && let (Some(query), Some(p)) = (fields.get("query"), fields.get("point"))
    {
        let query = query
            .as_str()
            .ok_or_else(|| invalid("target.query must be a string"))?;
        return Ok(Target::LabeledPoint {
            query: query.trim().into(),
            point: point(p, "target.point", scene)?,
        });
    }
    target(value, "target", scene)
}

fn parse(name: &str, args: &Value, scene: &Scene) -> Result<Update, ModelError> {
    if !args.is_object() {
        return Err(invalid("Tool arguments must be a JSON object"));
    }
    let string = |key: &str| {
        args[key]
            .as_str()
            .map(String::from)
            .ok_or_else(|| invalid(format!("{key} must be a string")))
    };
    let action = match name {
        "annotate" => {
            let shapes = match args.get("shapes") {
                Some(Value::Array(shapes)) if !shapes.is_empty() && shapes.len() <= 16 => shapes,
                _ => {
                    return Err(invalid(
                        "shapes must contain a non-empty array of 1 to 16 overlay shapes",
                    ));
                }
            };
            let changes = shapes
                .iter()
                .enumerate()
                .map(|(i, shape)| overlay_shape(shape, i, scene))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Update::SceneDelta {
                base_revision: 0,
                changes,
            });
        }
        "semantic_action" => {
            return Ok(Update::SemanticAction {
                intent: string("intent")?,
                target: string("target")?,
                expected_effect: string("expected_effect")?,
            });
        }
        "text" => Action::Text(string("text")?),
        "wait" => Action::Wait(Duration::from_millis(integer(
            &args["ms"],
            "ms must be a nonnegative integer in milliseconds",
        )?)),
        "clear" => Action::Clear,
        "move" => Action::Move {
            target: target(&args["target"], "target", scene)?,
        },
        "click" => Action::Click {
            target: click_target(&args["target"], scene)?,
            button: match args.get("button") {
                None | Some(Value::Null) => MouseButton::Left,
                Some(value) => match value.as_str() {
                    Some("left") => MouseButton::Left,
                    Some("middle") => MouseButton::Middle,
                    Some("right") => MouseButton::Right,
                    _ => return Err(invalid("button must be left, middle or right")),
                },
            },
            count: match args.get("count") {
                None | Some(Value::Null) => 1,
                Some(n) => integer(n, "count must be an integer in [1,255]")?,
            },
        },
        "drag" => Action::Drag {
            from: target(&args["from"], "from", scene)?,
            to: target(&args["to"], "to", scene)?,
        },
        "scroll" => Action::Scroll {
            target: target(&args["target"], "target", scene)?,
            delta: integer(&args["delta"], "delta must be a signed 32-bit integer")?,
        },
        "key" => Action::Key {
            chord: Vec::<String>::deserialize(&args["chord"]).map_err(|_| {
                invalid(r#"chord must be an array of key names, e.g. ["Ctrl","L"]"#)
            })?,
        },
        "inspect" => Action::Inspect {
            target: args
                .get("target")
                .filter(|v| !v.is_null())
                .map(|v| target(v, "target", scene))
                .transpose()?,
        },
        "circle" => Action::Circle {
            center: point(&args["center"], "center", scene)?,
            radius_px: args["radius_px"]
                .as_f64()
                .ok_or_else(|| invalid("radius_px must be a positive number in pixels"))?,
        },
        "box" => Action::Box {
            bounds: rect(&args["bounds"], "bounds", scene)?,
        },
        "arrow" => Action::Arrow {
            from: point(&args["from"], "from", scene)?,
            to: point(&args["to"], "to", scene)?,
        },
        "label" => Action::Label {
            at: point(&args["at"], "at", scene)?,
            text: string("text")?,
        },
        _ => {
            return Err(invalid(
                "Unknown desktop tool. Use a declared function name.",
            ));
        }
    };
    Ok(Update::Ready(action))
}

pub fn valid_point(p: NormPoint) -> bool {
    (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)
}

fn check_point(field: &str, p: NormPoint) -> Result<(), ModelError> {
    if valid_point(p) {
        return Ok(());
    }
    let axis = if (0.0..=1.0).contains(&p.x) { "y" } else { "x" };
    Err(invalid(format!(
        "{field}.{axis} must be in [0,1]. Express x and y as fractions of screen width and height."
    )))
}

fn check_target(field: &str, target: &Target) -> Result<(), ModelError> {
    match target {
        Target::Point(p) => check_point(&format!("{field}.point"), *p),
        Target::Query(query) | Target::LabeledPoint { query, .. } if query.trim().is_empty() => {
            Err(invalid(format!("{field}.query must be a nonblank string")))
        }
        Target::LabeledPoint { point, .. } => check_point(&format!("{field}.point"), *point),
        Target::Query(_) => Ok(()),
    }
}

fn valid_circle(center: NormPoint, radius_px: f64) -> bool {
    valid_point(center) && radius_px.is_finite() && radius_px > 0.0
}

/// Also check typed updates arriving from the aggregate adapter or batch scene deltas.
pub fn validated(update: Update) -> Result<Update, ModelError> {
    // Only the aggregate gateway supplies typed cancellations here. Preserve
    // the distinction from the locally generated Live tool withdrawal even
    // when the gateway happens to send the same reason.
    if let Update::Cancelled(reason) = &update
        && reason == Update::LIVE_TOOL_CANCELLED
    {
        return Ok(Update::Cancelled(format!("Gateway: {reason}")));
    }
    if let Update::SemanticAction {
        intent,
        target,
        expected_effect,
    } = &update
    {
        if intent.trim().is_empty() {
            return Err(invalid("intent must be a nonblank string"));
        }
        if target.trim().is_empty() && !intent.eq_ignore_ascii_case("clipboard_paste") {
            return Err(invalid("target must be a nonblank string"));
        }
        if expected_effect.trim().is_empty() {
            return Err(invalid("expected_effect must describe the expected change"));
        }
    }
    if let Update::SceneDelta { changes, .. } = &update {
        for (i, shape) in changes.iter().enumerate() {
            match shape {
                OverlayShape::Circle { center, radius_px } => {
                    check_point(&format!("shapes[{i}].circle.center"), *center)?;
                    if !valid_circle(*center, *radius_px) {
                        return Err(invalid(format!(
                            "shapes[{i}].circle.radius_px must be a positive number in pixels"
                        )));
                    }
                }
                OverlayShape::Box { bounds } => {
                    if bounds.width == 0 || bounds.height == 0 {
                        return Err(invalid(format!(
                            "shapes[{i}].box.bounds.width and .height must be positive pixel counts"
                        )));
                    }
                }
                OverlayShape::Arrow { from, to } => {
                    check_point(&format!("shapes[{i}].arrow.from"), *from)?;
                    check_point(&format!("shapes[{i}].arrow.to"), *to)?;
                }
                OverlayShape::Label { at, .. } => {
                    check_point(&format!("shapes[{i}].label.at"), *at)?;
                }
            }
        }
        return Ok(update);
    }
    let Update::Ready(action) = &update else {
        return Ok(update);
    };
    match action {
        Action::Click { count: 0, .. } => {
            return Err(invalid("count must be an integer in [1,255]"));
        }
        Action::Click { target, .. }
        | Action::Move { target }
        | Action::Inspect {
            target: Some(target),
        } => check_target("target", target)?,
        Action::Scroll { target, delta } => {
            check_target("target", target)?;
            if *delta == 0 || !(-20..=20).contains(delta) {
                return Err(invalid(
                    "scroll.delta must be a nonzero integer in [-20,20]",
                ));
            }
        }
        Action::Drag { from, to } => {
            check_target("from", from)?;
            check_target("to", to)?;
        }
        Action::Key { chord } => {
            if chord.is_empty() || chord.iter().any(|k| k.trim().is_empty()) {
                return Err(invalid(
                    "chord must be a nonempty array of nonblank key names",
                ));
            }
        }
        Action::Circle { center, radius_px } => {
            check_point("center", *center)?;
            if !valid_circle(*center, *radius_px) {
                return Err(invalid("radius_px must be a positive number in pixels"));
            }
        }
        Action::Box { bounds } => {
            if bounds.width == 0 || bounds.height == 0 {
                return Err(invalid(
                    "bounds.width and bounds.height must be positive pixel counts",
                ));
            }
        }
        Action::Arrow { from, to } => {
            check_point("from", *from)?;
            check_point("to", *to)?;
        }
        Action::Label { at, .. } => check_point("at", *at)?,
        Action::Inspect { target: None }
        | Action::Text(_)
        | Action::Wait(_)
        | Action::Stop
        | Action::Clear => {}
    }
    Ok(update)
}

#[derive(Default, Clone)]
pub(super) struct Scene {
    pub view: View,
    pub captured_at: Option<tokio::time::Instant>,
    pub observation_id: Option<u64>,
    pub revision: u64,
    /// Only the monitor images already delivered for this observation.
    pub displays: Vec<Display>,
}

impl Scene {
    pub fn available(&self) -> Vec<usize> {
        match self.view {
            View::Single => vec![1],
            View::Monitor(n) => vec![n],
            View::Numbered(_) => self.displays.iter().map(|d| d.number).collect(),
            _ => Vec::new(),
        }
    }

    pub fn update(&self, name: &str, args: Value) -> Result<Update, ModelError> {
        parse(name, &args, self)
            .and_then(validated)
            .inspect_err(|error| warn_rejected(name, &args, error))
    }

    fn display(&self, value: &Value, field: &str) -> Result<Option<Display>, ModelError> {
        if self.view == View::Missing {
            return Err(invalid("No current screenshot. Inspect before targeting."));
        }
        if !self.view.numbered() && value.get("monitor").is_none() {
            return Ok(None);
        }
        let number: usize = integer(
            &value["monitor"],
            &format!("{field}.monitor must be the monitor number shown on the image"),
        )?;
        if matches!((self.view, number), (View::Single, 1)) || self.view == View::Monitor(number) {
            crate::debug::event(
                "Targeting",
                &format!("Monitor {number} matches the unnumbered capture"),
            );
            return Ok(None);
        }
        if crate::debug::enabled() {
            crate::debug::event(
                "Targeting",
                &format!(
                    "Requested monitor {number} · {:?} · available {:?}",
                    self.view,
                    self.displays.iter().map(|d| d.number).collect::<Vec<_>>()
                ),
            );
        }
        self.displays
            .iter()
            .copied()
            .find(|d| d.number == number)
            .map(Some)
            .ok_or_else(|| {
                let available = self.available();
                invalid(format!("Monitor unavailable in the current view. Requested {number}, delivered {available:?}. {}", self.view.guidance()))
            })
    }

    pub fn event(
        &self,
        ctx: &Ctx,
        seq: &mut u64,
        command_id: String,
        mut update: Update,
    ) -> BrainEvent {
        *seq += 1;
        if let Update::SceneDelta { base_revision, .. } = &mut update {
            *base_revision = self.revision;
        }
        BrainEvent::Update {
            envelope: Envelope {
                session_id: ctx.session_id.clone(),
                generation_id: ctx.generation_id,
                seq: *seq,
                command_id,
                observation_id: self.observation_id,
                scene_revision: self.revision,
            },
            update,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unnumbered_captures_never_reinterpret_foreign_monitor_coordinates() {
        let click = |view, monitor: Option<usize>| {
            let mut point = json!({"x":0.35,"y":0.35});
            if let Some(n) = monitor {
                point["monitor"] = n.into();
            }
            Scene {
                view,
                observation_id: Some(42),
                ..Default::default()
            }
            .update("click", json!({"target":{"point":point}}))
            .is_ok()
        };
        for view in [
            View::Region,
            View::Window,
            View::Unnumbered,
            View::Monitor(2),
            View::Single,
        ] {
            assert!(click(view, None));
            assert_eq!(click(view, Some(1)), view == View::Single);
            assert_eq!(click(view, Some(2)), view == View::Monitor(2));
        }
        assert!(!click(View::Missing, None));
        assert!(!click(View::Numbered(2), Some(1)));
        assert!(!click(View::Numbered(2), None));
    }

    #[test]
    fn dual_click_validates_both_fields() {
        let click = |query: &str, x: f64| {
            update(
                "click",
                json!({
                    "target":{"query":query,"point":{"x":x,"y":0.15}}
                }),
            )
        };
        assert!(
            matches!(click("All events", 0.784), Ok(Update::Ready(Action::Click {
            target: Target::LabeledPoint { query, point }, ..
        })) if query == "All events" && point == NormPoint { x: 0.784, y: 0.15 })
        );
        assert!(click(" ", 0.784).is_err());
        assert!(click("All events", 1.01).is_err());
    }

    #[test]
    fn scene_delta_allows_clear_and_checks_every_shape() {
        let delta = |changes| Update::SceneDelta {
            base_revision: 13,
            changes,
        };
        assert_eq!(validated(delta(vec![])).unwrap(), delta(vec![]));
        let circle = |radius_px| OverlayShape::Circle {
            center: NormPoint { x: 0.5, y: 0.5 },
            radius_px,
        };
        assert!(validated(delta(vec![circle(0.5); 17])).is_ok());
        assert!(validated(delta(vec![circle(0.5), circle(f64::INFINITY)])).is_err());
    }

    #[test]
    fn annotate_requires_one_to_sixteen_shapes() {
        let shape = json!({"circle":{"center":{"x":0.5,"y":0.5},"radius_px":0.5}});
        for count in [0, 16, 17] {
            let args = json!({"shapes":vec![shape.clone(); count]});
            assert_eq!(update("annotate", args).is_ok(), count == 16, "{count}");
        }
        assert!(update("annotate", json!({})).is_err());
        assert!(update("annotate", json!({"shapes":shape})).is_err());
    }

    #[test]
    fn annotate_reuses_strict_field_parsers_and_reports_indexed_paths() {
        assert_eq!(
            update(
                "annotate",
                json!({"shapes":[
                    {"box":{"bounds":{"x":-5.0,"y":0,"width":8.0,"height":1}}}
                ]})
            )
            .unwrap(),
            Update::SceneDelta {
                base_revision: 0,
                changes: vec![OverlayShape::Box {
                    bounds: Rect {
                        x: -5,
                        y: 0,
                        width: 8,
                        height: 1,
                    },
                }],
            }
        );

        let err = update(
            "annotate",
            json!({"shapes":[{"circle":{"center":[0.5, 0.5],"radius_px":12}}]}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("shapes[0].circle.center.x"),
            "{err}"
        );

        let err = update(
            "annotate",
            json!({"shapes":[
                {"label":{"at":{"x":0.1,"y":0.2},"text":"ok"}},
                {"circle":{"center":{"x":0.5,"y":0.5},"radius_px":null}}
            ]}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("shapes[1].circle.radius_px"),
            "{err}"
        );

        let err = update(
            "annotate",
            json!({"shapes":[
                {"circle":{"center":{"x":0.5,"y":0.5},"radius_px":4},"clear":{}}
            ]}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("shapes[0]"), "{err}");

        let err = update("annotate", json!({"shapes":["bad"]})).unwrap_err();
        assert!(err.to_string().contains("shapes[0]"), "{err}");

        let err = update("annotate", json!({"shapes":[{"PRIVATE":null}]})).unwrap_err();
        assert!(
            err.to_string().contains("shapes[0]") && !err.to_string().contains("PRIVATE"),
            "{err}"
        );
    }
}
