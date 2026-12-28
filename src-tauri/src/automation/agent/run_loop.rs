//! One agent run: look at the tab, ask the model, run its tools, and repeat.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::ai::{self, ChatMessage, ChatPart, StreamPiece, ToolCall, ToolReply, ToolSpec};
use crate::automation::clip;
use crate::automation::driver::{self, AgentPickedTarget};
use crate::settings::{self, BrowserSettings};
use crate::tabs;

use super::runs::{
    self, TurnEnd, checkpoint, emit, finish, finish_if_current, pause, push_step, set_last_thumb,
    with_run,
};
use super::tools::{self, Outcome};
use super::training::{ToolCallRecord, ToolResultRecord, TurnRecord};
use super::{memory, observe, prompt, store};

const MODEL_TIMEOUT: Duration = Duration::from_secs(180);
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(90);
/// Messages before older turns are condensed into one summary.
const SUMMARY_AFTER: usize = 48;
/// Newest messages kept word for word when summarizing.
const SUMMARY_KEEP: usize = 12;
const DELTA_EVERY: Duration = Duration::from_millis(60);

/// A tool result waiting to go back to the model with the next page state.
struct Pending {
    call_id: String,
    result: String,
    image: Option<String>,
}

pub(super) fn spawn(app: &AppHandle, id: u32) {
    let handle = app.clone();
    let spawned = thread::Builder::new()
        .name("agent-run".into())
        .spawn(move || run(handle, id));
    if spawned.is_err() {
        with_run(id, |state| state.working = false);
        finish(app, id, "failed", "Couldn't start the agent.");
    }
}

fn run(app: AppHandle, id: u32) {
    loop {
        let epoch = with_run(id, |state| state.epoch).unwrap_or(0);
        let mut messages =
            with_run(id, |state| std::mem::take(&mut state.transcript)).unwrap_or_default();
        let mut pending = Vec::new();
        let outcome = drive(&app, id, &mut messages, &mut pending);
        flush(&mut messages, &mut pending, Vec::new());
        observe::prune(&mut messages);
        store::strip_images(&mut messages);
        let ended = runs::end_turn(&app, id, messages);
        if matches!(ended, TurnEnd::Resume) {
            emit(&app);
            continue;
        }
        match outcome {
            Ok((status, result)) => {
                if matches!(status, "done" | "failed") {
                    let ids = with_run(id, |state| state.run.injected_memory_ids.clone())
                        .unwrap_or_default();
                    if !ids.is_empty() {
                        memory::record_outcome(&app, &ids, status == "done");
                    }
                }
                finish_if_current(&app, id, epoch, status, &result);
                if status == "done" {
                    let traj = with_run(id, |state| {
                        if state.run.status == "done"
                            && state.run.gold
                            && !state.ephemeral_tab
                            && !state.turn_records.is_empty()
                            && state.epoch == epoch
                        {
                            Some((
                                state.run.goal.clone(),
                                state.run.start_url.clone(),
                                state.run.source.clone(),
                                state.turn_records.clone(),
                            ))
                        } else {
                            None
                        }
                    })
                    .flatten();
                    if let Some((goal, url, source, turns)) = traj {
                        let _ = super::training::save_trajectory(
                            &app, id, &goal, &url, &source, true, &turns,
                        );
                    }
                }
            }
            Err(error) => {
                let ids =
                    with_run(id, |state| state.run.injected_memory_ids.clone()).unwrap_or_default();
                if !ids.is_empty() {
                    memory::record_outcome(&app, &ids, false);
                }
                let (text, detail) = error.split_once('\n').unwrap_or((error.as_str(), ""));
                push_step(&app, id, "error", text, detail);
                finish_if_current(&app, id, epoch, "failed", &error);
            }
        }
        if matches!(
            ended,
            TurnEnd::Done {
                already_finished: true
            }
        ) {
            // A stop already saved the run before this thread stored the transcript.
            runs::save(&app);
        }
        break;
    }
}

/// Sends the waiting tool results. `parts`, usually the new page state, go with the last one,
/// or in a user message when nothing is waiting.
fn flush(messages: &mut Vec<ChatMessage>, pending: &mut Vec<Pending>, parts: Vec<ChatPart>) {
    let count = pending.len();
    let mut parts = Some(parts);
    for (index, item) in pending.drain(..).enumerate() {
        let mut content = vec![ChatPart::Text(item.result)];
        if let Some(image) = item.image {
            content.push(ChatPart::Image {
                media_type: "image/jpeg".into(),
                data: image,
            });
        }
        if index + 1 == count {
            content.extend(parts.take().unwrap_or_default());
        }
        messages.push(ChatMessage::ToolResult {
            call_id: item.call_id,
            parts: content,
        });
    }
    if let Some(parts) = parts
        && !parts.is_empty()
    {
        messages.push(ChatMessage::User(parts));
    }
}

fn stopped() -> Result<(&'static str, String), String> {
    Ok(("stopped", "Stopped.".into()))
}

struct Setup {
    goal: String,
    window: String,
    model: String,
    follow_up: Option<String>,
    context_tabs: Vec<u32>,
    instructions: String,
    budget: u64,
    max_steps: u32,
    max_cost_usd: f64,
    hard_stop: bool,
    pinned_targets: Vec<AgentPickedTarget>,
    max_verify_retries: u8,
    helper: bool,
    provider: String,
    thinking: String,
}

fn conservative_model_rates(provider: &str, endpoint: &str, model: &str) -> (f64, f64) {
    if provider == "local" || (provider == "custom" && ai::localhost_endpoint(endpoint)) {
        return (0.0, 0.0);
    }
    let lower = model.to_ascii_lowercase();
    if lower.contains("opus") {
        (15.0, 75.0)
    } else if lower.contains("mini")
        || lower.contains("haiku")
        || lower.contains("nano")
        || lower.contains("flash")
    {
        (1.0, 5.0)
    } else if lower.contains("sonnet") || lower.contains("gpt-4o") || lower.contains("gpt-5") {
        (5.0, 15.0)
    } else {
        (5.0, 15.0)
    }
}

pub(super) fn estimate_cost_usd(
    current: &BrowserSettings,
    model: &str,
    tokens_in: u64,
    tokens_out: u64,
) -> f64 {
    let provider = ai::provider_id(current);
    let endpoint = ai::endpoint_of(current);
    let (in_rate, out_rate) = conservative_model_rates(provider, &endpoint, model);
    (tokens_in as f64 * in_rate + tokens_out as f64 * out_rate) / 1_000_000.0
}

fn parse_thumb_image(thumb: &str) -> Option<ChatPart> {
    let thumb = thumb.trim();
    if thumb.is_empty() {
        return None;
    }
    if let Some(rest) = thumb.strip_prefix("data:") {
        let (meta, data) = rest.split_once(";base64,")?;
        let data = data.trim();
        if data.is_empty() {
            return None;
        }
        return Some(ChatPart::Image {
            media_type: if meta.is_empty() {
                "image/jpeg".into()
            } else {
                meta.to_string()
            },
            data: data.to_string(),
        });
    }
    Some(ChatPart::Image {
        media_type: "image/jpeg".into(),
        data: thumb.to_string(),
    })
}

fn render_pinned_targets(
    app: &AppHandle,
    tab: u32,
    targets: &[AgentPickedTarget],
    with_images: bool,
) -> (String, Vec<ChatPart>) {
    if targets.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut text =
        String::from("PINNED TARGETS (elements/lists the user pointed you to on the page):");
    let mut images = Vec::new();
    for (index, target) in targets.iter().enumerate() {
        text.push_str(&format!(
            "\n- #{} [{}] {} ({})",
            index + 1,
            target.mode,
            clip(target.label.trim(), 100),
            clip(target.url.trim(), 140)
        ));
        if let Some(flow_target) = &target.target {
            let live = serde_json::to_value(flow_target)
                .ok()
                .and_then(|val| driver::locate(app, tab, &val).ok().flatten());
            if let Some((live_ref, matched_by)) = live {
                text.push_str(&format!(
                    "\n  liveRef: [{live_ref}] (matched by {matched_by})"
                ));
            } else if let Some(old_ref) = target.r#ref {
                text.push_str(&format!("\n  pickedRef: [{old_ref}]"));
            }
            let mut locs = Vec::new();
            if !flow_target.role.trim().is_empty() {
                locs.push(format!("role={}", flow_target.role.trim()));
            }
            if !flow_target.name.trim().is_empty() {
                locs.push(format!("name=\"{}\"", clip(flow_target.name.trim(), 60)));
            }
            if !flow_target.test_id.trim().is_empty() {
                locs.push(format!("testId={}", clip(flow_target.test_id.trim(), 60)));
            }
            if !flow_target.css.trim().is_empty() {
                locs.push(format!("css={}", clip(flow_target.css.trim(), 120)));
            }
            if !flow_target.xpath.trim().is_empty() {
                locs.push(format!("xpath={}", clip(flow_target.xpath.trim(), 120)));
            }
            if !flow_target.frame.trim().is_empty() {
                locs.push(format!("frame={}", clip(flow_target.frame.trim(), 80)));
            }
            if !locs.is_empty() {
                text.push_str(&format!("\n  locators: {}", locs.join(", ")));
            }
        } else if let Some(old_ref) = target.r#ref {
            text.push_str(&format!("\n  pickedRef: [{old_ref}]"));
        }
        if let Some(spec) = &target.extract_spec
            && let Ok(spec_json) = serde_json::to_string(spec)
        {
            text.push_str(&format!("\n  extractSpec: {}", clip(&spec_json, 1000)));
        }
        if !target.preview_rows.is_empty() {
            let sample = &target.preview_rows[..target.preview_rows.len().min(5)];
            if let Ok(rows_json) = serde_json::to_string(sample) {
                text.push_str(&format!("\n  sampleRows: {}", clip(&rows_json, 1200)));
            }
        }
        if !target.html.trim().is_empty() {
            text.push_str(&format!("\n  html: {}", clip(target.html.trim(), 600)));
        }
        if with_images
            && let Some(thumb) = &target.thumb
            && let Some(part) = parse_thumb_image(thumb)
        {
            images.push(part);
        }
    }
    (text, images)
}

fn drive(
    app: &AppHandle,
    id: u32,
    messages: &mut Vec<ChatMessage>,
    pending: &mut Vec<Pending>,
) -> Result<(&'static str, String), String> {
    let current = settings::get(app);
    let auto = current.automation_with_blocks();
    let setup = with_run(id, |state| Setup {
        goal: state.run.goal.clone(),
        window: state.run.window.clone(),
        model: state.run.model.clone(),
        follow_up: state.follow_up.clone(),
        context_tabs: state.context_tabs.clone(),
        instructions: state.instructions.clone(),
        budget: state.run.budget,
        max_steps: state.run.max_steps,
        max_cost_usd: state.run.max_cost_usd,
        hard_stop: state.run.hard_stop,
        pinned_targets: state.pinned_targets.clone(),
        max_verify_retries: state.max_verify_retries,
        helper: state.run.parent.is_some(),
        provider: state.run.provider.clone(),
        thinking: state.run.thinking.clone(),
    })
    .ok_or("The run was removed.")?;
    let targeted = !setup.provider.trim().is_empty();
    // The agent model in Settings belongs to the saved provider, so another provider uses its own.
    let model = if setup.model.trim().is_empty() && !targeted {
        auto.agent_model.clone()
    } else {
        setup.model.clone()
    };
    let effective_settings = if targeted || !setup.thinking.trim().is_empty() {
        ai::settings_with_target(
            &current,
            &ai::ModelTarget {
                provider: setup.provider.clone(),
                model: model.clone(),
                thinking: setup.thinking.clone(),
            },
        )
    } else {
        current.clone()
    };
    // Every model call, cost estimate and summary below runs against this provider.
    let current = effective_settings;
    let opening_attachments =
        with_run(id, |state| std::mem::take(&mut state.opening_parts)).unwrap_or_default();
    let mut opening = Some(match &setup.follow_up {
        Some(text) if !messages.is_empty() => format!("Follow-up from the user: {text}"),
        Some(text) => format!("Task: {}\n\nFollow-up from the user: {text}", setup.goal),
        None => {
            let mut text = format!("Task: {}", setup.goal);
            if !setup.instructions.is_empty() {
                text.push_str(&format!("\n\nHow to go about it: {}", setup.instructions));
            }
            text.push_str(&observe::context_tabs(app, &setup.context_tabs));
            text
        }
    });
    let mut opening_attachments = Some(opening_attachments);
    let step_chunk = if setup.max_steps > 0 {
        setup.max_steps
    } else {
        auto.max_steps
    }
    .max(1);
    let mut limit = step_chunk;
    let mut turns = 0u32;
    let mut budget = setup.budget;
    let mut cost_cap = setup.max_cost_usd;
    let mut verify_retries = 0u8;
    'turns: loop {
        let turn_started = Instant::now();
        if checkpoint(id).is_err() {
            return stopped();
        }
        if turns >= limit {
            if setup.hard_stop {
                return Ok((
                    "failed",
                    format!("Stopped after {turns} steps (hard step limit)."),
                ));
            }
            let more = runs::ask_more(
                app,
                id,
                &format!(
                    "The agent has taken {turns} turns without finishing. Let it keep going for {step_chunk} more?"
                ),
            );
            if !more {
                return Ok((
                    "failed",
                    format!("Stopped after {turns} steps without finishing."),
                ));
            }
            limit += step_chunk;
        }
        if budget > 0 {
            let used =
                with_run(id, |state| state.run.tokens_in + state.run.tokens_out).unwrap_or(0);
            if used >= budget {
                if setup.hard_stop {
                    return Ok((
                        "failed",
                        format!("Stopped at hard token budget ({used} / {budget} tokens)."),
                    ));
                }
                let more = runs::ask_more(
                    app,
                    id,
                    &format!(
                        "The agent used {used} tokens, its budget of {budget}. Let it use {} more?",
                        setup.budget
                    ),
                );
                if !more {
                    return Ok(("failed", "Stopped at its token budget.".into()));
                }
                budget += setup.budget;
                with_run(id, |state| state.run.budget = budget);
            }
        }
        if cost_cap > 0.0 {
            let (tokens_in, tokens_out) =
                with_run(id, |state| (state.run.tokens_in, state.run.tokens_out)).unwrap_or((0, 0));
            let est_cost = estimate_cost_usd(&current, &model, tokens_in, tokens_out);
            if est_cost >= cost_cap {
                if setup.hard_stop {
                    return Ok((
                        "failed",
                        format!("Stopped at hard cost cap (${est_cost:.3} / ${cost_cap:.2})."),
                    ));
                }
                let more = runs::ask_more(
                    app,
                    id,
                    &format!(
                        "Estimated cost reached ${est_cost:.3} (cap ${cost_cap:.2}). Let it spend ${:.2} more?",
                        setup.max_cost_usd
                    ),
                );
                if !more {
                    return Ok(("failed", "Stopped at its cost cap.".into()));
                }
                cost_cap += setup.max_cost_usd;
                with_run(id, |state| state.run.max_cost_usd = cost_cap);
            }
        }
        let tab = runs::current_tab(id).ok_or("The run was removed.")?;
        if tabs::tab_info(app, tab).is_none() {
            return Ok(("stopped", "The tab was closed.".into()));
        }
        let page_url = tabs::tab_info(app, tab)
            .map(|info| info.url)
            .unwrap_or_default();
        if settings::get(app).ai_blocked(&page_url) {
            return Ok(("failed", settings::AI_SITE_BLOCKED.into()));
        }
        runs::note_source(app, id, &page_url);
        let first_turn = opening.is_some();
        // Screenshots are expensive. Only take one when Settings allow it and the
        // opening ask needs vision; later turns rely on the `look` tool.
        let with_shot = auto.screenshots_to_model
            && first_turn
            && observe::task_wants_screenshot(
                &setup.goal,
                &setup.instructions,
                setup.follow_up.as_deref(),
            );
        let observation = observe::observe(app, tab, id, with_shot);
        if checkpoint(id).is_err() {
            return stopped();
        }
        if let Some(thumb) = observation.thumb.clone() {
            set_last_thumb(id, thumb);
            emit(app);
        }
        let mut parts = Vec::new();
        if let Some(text) = opening.take() {
            parts.push(ChatPart::Text(text));
        }
        if let Some(extra) = opening_attachments.take() {
            parts.extend(extra);
        }
        if first_turn && !setup.pinned_targets.is_empty() {
            let (pinned_text, pinned_images) =
                render_pinned_targets(app, tab, &setup.pinned_targets, auto.screenshots_to_model);
            if !pinned_text.is_empty() {
                parts.push(ChatPart::Text(pinned_text));
            }
            parts.extend(pinned_images);
        }
        parts.push(ChatPart::Text(observation.text.clone()));
        if let Some(image) = observation.image.clone() {
            parts.push(ChatPart::Image {
                media_type: "image/jpeg".into(),
                data: image,
            });
        }
        flush(messages, pending, parts);
        if let Err(error) = runs::hold_page(id, &observation.url, true) {
            with_run(id, |state| state.notes.push(error));
        }
        let (notes, pending_parts) = with_run(id, |state| {
            (
                std::mem::take(&mut state.notes),
                std::mem::take(&mut state.pending_user_parts),
            )
        })
        .unwrap_or_default();
        if !notes.is_empty() || !pending_parts.is_empty() {
            let user_notes = notes
                .iter()
                .filter(|note| note.trim_start().starts_with("Message from the user:"))
                .count();
            runs::stamp_recent_user_steps(id, user_notes, messages.len() as u32);
            let mut content: Vec<ChatPart> = notes.into_iter().map(ChatPart::Text).collect();
            content.extend(pending_parts);
            messages.push(ChatMessage::User(content));
        }
        summarize(app, id, &current, &model, &setup.goal, messages);
        let compact_obs = build_compact_observation(messages, &observation.url);
        observe::prune(messages);
        let autonomy = with_run(id, |state| state.run.autonomy.clone()).unwrap_or_default();
        let access = runs::access(id);
        let mut tools = tools::all(&auto, setup.helper, &access);
        tools.extend(tools::recipes::available(app, &access, &observation.url));
        let specs: Vec<ToolSpec> = tools.iter().map(|tool| tool.spec.clone()).collect();
        let nav_domain = runs::nav_domain(id);
        let (system, selection) = prompt::system_prompt_with_selection(
            app,
            &auto,
            &autonomy,
            &access,
            &observation.url,
            &nav_domain,
            &setup.goal,
            setup.helper,
        );
        let sys_hash = system_hash(&system);
        let turn_id = turns + 1;
        with_run(id, |state| {
            state.current_turn = turn_id;
            for item in &selection.items {
                if !state.run.injected_memory_ids.contains(&item.id) {
                    state.run.injected_memory_ids.push(item.id.clone());
                }
            }
        });
        let reply = match ask_twice(app, id, &current, &model, &system, messages, &specs) {
            Ok(reply) => reply,
            Err(AskError::Stopped) => return stopped(),
            Err(AskError::Failed(error)) => return Err(error),
        };
        let latency_ms = turn_started.elapsed().as_millis() as u64;
        with_run(id, |state| {
            state.run.tokens_in += reply.usage.input;
            state.run.tokens_out += reply.usage.output;
        });
        if let Some(rejected_turn_id) = with_run(id, |state| {
            if state.ephemeral_tab {
                state.pending_rejected_turn = None;
                None
            } else {
                state.pending_rejected_turn.take()
            }
        })
        .flatten()
        {
            super::training::complete_preference_pair(
                app,
                id,
                rejected_turn_id,
                &reply.text,
                to_tool_call_records(&reply.calls),
            );
        }
        runs::emit_delta(app, id, "", "");
        if checkpoint(id).is_err() {
            return stopped();
        }
        messages.push(ChatMessage::Assistant {
            text: reply.text.clone(),
            calls: reply.calls.clone(),
        });
        if !reply.text.is_empty() {
            push_step(app, id, "think", &reply.text, "");
        } else {
            emit(app);
        }
        if reply.calls.is_empty() {
            store_turn_record(
                id,
                &current,
                TurnRecord {
                    turn_id,
                    url: observation.url.clone(),
                    compact_observation: compact_obs,
                    system_hash: sys_hash,
                    assistant_text: reply.text.clone(),
                    tool_calls: Vec::new(),
                    tool_results: Vec::new(),
                    latency_ms,
                    tokens_in: reply.usage.input,
                    tokens_out: reply.usage.output,
                },
            );
            let text = if reply.text.is_empty() {
                "Finished.".to_string()
            } else {
                reply.text
            };
            match verify_before_done(
                app,
                id,
                &text,
                &mut verify_retries,
                setup.max_verify_retries,
            ) {
                VerifyOutcome::Passed => return Ok(("done", text)),
                VerifyOutcome::Retry(prompt) => {
                    messages.push(ChatMessage::User(vec![ChatPart::Text(prompt)]));
                    if pause(id, Duration::from_millis(350)).is_err() {
                        return stopped();
                    }
                    continue 'turns;
                }
                VerifyOutcome::Failed(err_text) => return Ok(("failed", err_text)),
            }
        }
        turns += 1;
        let mut page_done = false;
        for (index, call) in reply.calls.iter().enumerate() {
            if page_done {
                pending.push(Pending {
                    call_id: call.id.clone(),
                    result: "Skipped. Only one page action runs per turn; look at the new page state first.".into(),
                    image: None,
                });
                continue;
            }
            match tools::execute(
                app,
                id,
                &auto,
                &setup.window,
                observation.scale,
                &tools,
                call,
            ) {
                Outcome::Continue {
                    result,
                    image,
                    page,
                } => {
                    with_run(id, |state| state.run.actions += 1);
                    pending.push(Pending {
                        call_id: call.id.clone(),
                        result,
                        image,
                    });
                    page_done = page;
                }
                Outcome::Finish(status, text) => {
                    pending.push(Pending {
                        call_id: call.id.clone(),
                        result: "Finished.".into(),
                        image: None,
                    });
                    for rest in &reply.calls[index + 1..] {
                        pending.push(Pending {
                            call_id: rest.id.clone(),
                            result: "Not run; the task finished.".into(),
                            image: None,
                        });
                    }
                    store_turn_record(
                        id,
                        &current,
                        TurnRecord {
                            turn_id,
                            url: observation.url.clone(),
                            compact_observation: compact_obs.clone(),
                            system_hash: sys_hash.clone(),
                            assistant_text: reply.text.clone(),
                            tool_calls: to_tool_call_records(&reply.calls),
                            tool_results: to_tool_result_records(pending),
                            latency_ms,
                            tokens_in: reply.usage.input,
                            tokens_out: reply.usage.output,
                        },
                    );
                    if status == "done" {
                        match verify_before_done(
                            app,
                            id,
                            &text,
                            &mut verify_retries,
                            setup.max_verify_retries,
                        ) {
                            VerifyOutcome::Passed => return Ok((status, text)),
                            VerifyOutcome::Retry(prompt) => {
                                flush(messages, pending, Vec::new());
                                messages.push(ChatMessage::User(vec![ChatPart::Text(prompt)]));
                                if pause(id, Duration::from_millis(350)).is_err() {
                                    return stopped();
                                }
                                continue 'turns;
                            }
                            VerifyOutcome::Failed(err_text) => return Ok(("failed", err_text)),
                        }
                    }
                    return Ok((status, text));
                }
            }
        }
        store_turn_record(
            id,
            &current,
            TurnRecord {
                turn_id,
                url: observation.url.clone(),
                compact_observation: compact_obs,
                system_hash: sys_hash,
                assistant_text: reply.text.clone(),
                tool_calls: to_tool_call_records(&reply.calls),
                tool_results: to_tool_result_records(pending),
                latency_ms,
                tokens_in: reply.usage.input,
                tokens_out: reply.usage.output,
            },
        );
        if pause(id, Duration::from_millis(350)).is_err() {
            return stopped();
        }
    }
}

fn system_hash(system: &str) -> String {
    let digest = Sha256::digest(system.as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn strip_base64_data_urls(text: &str) -> String {
    if !text.contains("data:image/") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("data:image/") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        if after.contains(";base64,") {
            let end = after
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>'))
                .unwrap_or(after.len());
            out.push_str("[image omitted]");
            rest = &after[end..];
        } else {
            out.push_str("data:image/");
            rest = &rest[start + "data:image/".len()..];
        }
    }
    out.push_str(rest);
    out
}

fn build_compact_observation(messages: &[ChatMessage], fallback_url: &str) -> String {
    let start = messages
        .iter()
        .rposition(|msg| matches!(msg, ChatMessage::Assistant { .. }))
        .map_or(0, |idx| idx + 1);
    let mut chunks = Vec::new();
    for msg in &messages[start..] {
        let parts = match msg {
            ChatMessage::User(parts) | ChatMessage::ToolResult { parts, .. } => parts,
            ChatMessage::Assistant { .. } => continue,
        };
        for part in parts {
            if let ChatPart::Text(text) = part {
                let cleaned = strip_base64_data_urls(text);
                let trimmed = cleaned.trim();
                if !trimmed.is_empty() {
                    chunks.push(trimmed.to_string());
                }
            }
        }
    }
    let joined = if chunks.is_empty() {
        fallback_url.to_string()
    } else {
        chunks.join("\n\n")
    };
    clip(&joined, 5999)
}

fn to_tool_call_records(calls: &[ToolCall]) -> Vec<ToolCallRecord> {
    calls
        .iter()
        .map(|c| ToolCallRecord {
            id: c.id.clone(),
            name: c.name.clone(),
            arguments: c.arguments.clone(),
        })
        .collect()
}

fn to_tool_result_records(pending: &[Pending]) -> Vec<ToolResultRecord> {
    pending
        .iter()
        .map(|p| ToolResultRecord {
            call_id: p.call_id.clone(),
            output: clip(&strip_base64_data_urls(&p.result), 2000),
        })
        .collect()
}

fn store_turn_record(id: u32, current: &BrowserSettings, record: TurnRecord) {
    if current.ai_blocked(&record.url) {
        return;
    }
    with_run(id, |state| {
        if state.ephemeral_tab || state.turn_records.len() >= 60 {
            return;
        }
        state.turn_records.push(record);
    });
}

enum VerifyOutcome {
    Passed,
    Retry(String),
    Failed(String),
}

fn verify_before_done(
    app: &AppHandle,
    id: u32,
    text: &str,
    verify_retries: &mut u8,
    max_verify_retries: u8,
) -> VerifyOutcome {
    let Some((tab, assertions, steps)) = with_run(id, |state| {
        (
            state.run.tab_id,
            state.run.assertions.clone(),
            state.run.steps.clone(),
        )
    }) else {
        return VerifyOutcome::Passed;
    };
    if assertions.is_empty() {
        return VerifyOutcome::Passed;
    }
    let rows = runs::latest_dataset_rows(app, &steps);
    let ctx = crate::automation::assert::EvalContext {
        app,
        tab,
        output: text,
        rows: &rows,
    };
    let results = crate::automation::assert::evaluate_all(&ctx, &assertions);
    runs::set_verifications(app, id, results.clone());

    let failed: Vec<_> = results
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.passed && !r.soft)
        .collect();
    if failed.is_empty() {
        return VerifyOutcome::Passed;
    }

    let summary = failed
        .iter()
        .map(|(_, r)| {
            let label = if r.label.is_empty() {
                &r.kind
            } else {
                &r.label
            };
            if r.detail.is_empty() {
                label.to_string()
            } else {
                format!("{label} ({})", r.detail)
            }
        })
        .collect::<Vec<_>>()
        .join("; ");

    let any_retry = failed.iter().any(|(idx, r)| {
        assertions
            .get(*idx)
            .or_else(|| {
                assertions
                    .iter()
                    .find(|spec| !r.id.is_empty() && spec.id == r.id)
            })
            .is_some_and(|spec| spec.on_fail == "retry")
    });

    if *verify_retries < max_verify_retries && any_retry {
        *verify_retries += 1;
        let failed_lines = failed
            .iter()
            .map(|(_, r)| {
                let label = if r.label.is_empty() {
                    &r.kind
                } else {
                    &r.label
                };
                format!(
                    "- [{}] {label}: {} (actual: {})",
                    r.kind, r.detail, r.actual
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        push_step(
            app,
            id,
            "blocked",
            &format!(
                "Verification failed (retry {}/{max_verify_retries})",
                *verify_retries
            ),
            &summary,
        );
        return VerifyOutcome::Retry(format!(
            "Verification checks failed. Fix these exact failed assertions before finishing:\n{failed_lines}"
        ));
    }

    VerifyOutcome::Failed(format!("{text}\n\nVerification failed: {summary}"))
}

/// Condenses older turns into one note once the conversation grows long, keeping exact facts.
fn summarize(
    app: &AppHandle,
    id: u32,
    current: &BrowserSettings,
    model: &str,
    goal: &str,
    messages: &mut Vec<ChatMessage>,
) {
    if messages.len() <= SUMMARY_AFTER {
        return;
    }
    let mut split = messages.len() - SUMMARY_KEEP;
    while split > 1 && !matches!(messages[split], ChatMessage::Assistant { .. }) {
        split -= 1;
    }
    if split <= 1 {
        return;
    }
    let history = render(&messages[..split]);
    let summary = ai::complete(
        app,
        current,
        model,
        prompt::SUMMARY_SYSTEM,
        &history,
        false,
        SUMMARY_TIMEOUT,
    )
    .map(|text| clip(text.trim(), 1800))
    .unwrap_or_else(|_| {
        with_run(id, |state| {
            state
                .run
                .steps
                .iter()
                .filter(|step| step.kind == "action" || step.kind == "tool")
                .map(|step| format!("- {}", clip(&step.text, 100)))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .map(|text| clip(&text, 1800))
        .unwrap_or_default()
    });
    let head = ChatMessage::User(vec![ChatPart::Text(format!(
        "Task: {}\n\nPROGRESS SO FAR (older turns, summarized):\n{summary}",
        clip(goal, 600)
    ))]);
    messages.splice(0..split, [head]);
    push_step(
        app,
        id,
        "tool",
        "Summarized older steps to keep the conversation short",
        "",
    );
}

fn part_texts(parts: &[ChatPart], max: usize) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            ChatPart::Text(text) => Some(clip(text, max)),
            ChatPart::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn render(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for message in messages {
        let line = match message {
            ChatMessage::User(parts) => format!("USER: {}", part_texts(parts, 1500)),
            ChatMessage::Assistant { text, calls } => {
                let calls: Vec<String> = calls
                    .iter()
                    .map(|call| {
                        format!("{}({})", call.name, clip(&call.arguments.to_string(), 200))
                    })
                    .collect();
                format!("AGENT: {} {}", clip(text, 600), calls.join(", "))
            }
            ChatMessage::ToolResult { parts, .. } => {
                format!("RESULT: {}", part_texts(parts, 800))
            }
        };
        out.push_str(&line);
        out.push('\n');
    }
    clip(&out, 40_000)
}

enum AskError {
    Stopped,
    Failed(String),
}

/// Asks the model, trying once more after a short wait when the first request fails.
fn ask_twice(
    app: &AppHandle,
    id: u32,
    current: &BrowserSettings,
    model: &str,
    system: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Result<ToolReply, AskError> {
    match ask_model(app, id, current, model, system, messages, tools) {
        Err(AskError::Failed(first)) => {
            if pause(id, Duration::from_secs(2)).is_err() {
                return Err(AskError::Stopped);
            }
            match ask_model(app, id, current, model, system, messages, tools) {
                Err(AskError::Failed(_)) => Err(AskError::Failed(first)),
                other => other,
            }
        }
        other => other,
    }
}

/// Asks the model on another thread. Returns as soon as the user stops the run, and drops a
/// reply that arrives after that, so the model cannot click or type over the user.
fn ask_model(
    app: &AppHandle,
    id: u32,
    current: &BrowserSettings,
    model: &str,
    system: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Result<ToolReply, AskError> {
    if checkpoint(id).is_err() {
        return Err(AskError::Stopped);
    }
    let (tx, rx) = mpsc::channel();
    let app = app.clone();
    let current = current.clone();
    let model = model.to_string();
    let system = system.to_string();
    let messages = messages.to_vec();
    let tools = tools.to_vec();
    let spawned = thread::Builder::new()
        .name("agent-model".into())
        .spawn(move || {
            let reply = if current.automation.stream_replies {
                let mut text = String::new();
                let mut thinking = String::new();
                let mut last = Instant::now();
                let mut on_delta = |piece: StreamPiece, so_far: &str| {
                    if runs::halted(id) {
                        return false;
                    }
                    match piece {
                        StreamPiece::Text => text = so_far.to_string(),
                        StreamPiece::Thinking => thinking = so_far.to_string(),
                    }
                    if last.elapsed() >= DELTA_EVERY {
                        runs::emit_delta(&app, id, &text, &thinking);
                        last = Instant::now();
                    }
                    true
                };
                ai::complete_tools_stream(
                    &app,
                    &current,
                    &model,
                    &system,
                    &messages,
                    &tools,
                    MODEL_TIMEOUT,
                    &mut on_delta,
                )
            } else {
                ai::complete_tools(
                    &app,
                    &current,
                    &model,
                    &system,
                    &messages,
                    &tools,
                    MODEL_TIMEOUT,
                )
            };
            let _ = tx.send(reply);
        });
    if spawned.is_err() {
        return Err(AskError::Failed("Couldn't reach the assistant.".into()));
    }
    loop {
        if checkpoint(id).is_err() {
            return Err(AskError::Stopped);
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(Ok(reply)) => {
                if checkpoint(id).is_err() {
                    return Err(AskError::Stopped);
                }
                return Ok(reply);
            }
            Ok(Err(error)) => return Err(AskError::Failed(error)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(AskError::Failed("The assistant returned nothing.".into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conservative_rates_distinguish_local_and_cloud_models() {
        assert_eq!(
            conservative_model_rates("local", "http://127.0.0.1:11434/v1", "llama3.2"),
            (0.0, 0.0)
        );
        assert_eq!(
            conservative_model_rates("custom", "http://localhost:1234/v1", "qwen"),
            (0.0, 0.0)
        );
        let mini = conservative_model_rates("openai", "https://api.openai.com/v1", "gpt-4o-mini");
        let opus =
            conservative_model_rates("claude", "https://api.anthropic.com/v1", "claude-3-opus");
        assert!(mini.0 > 0.0 && opus.0 > mini.0);
    }

    #[test]
    fn parses_data_url_and_raw_base64_thumbs() {
        let Some(ChatPart::Image { media_type, data }) =
            parse_thumb_image("data:image/png;base64,QUJD")
        else {
            panic!("expected image");
        };
        assert_eq!(media_type, "image/png");
        assert_eq!(data, "QUJD");

        let Some(ChatPart::Image { media_type, data }) = parse_thumb_image("QUJD") else {
            panic!("expected raw image");
        };
        assert_eq!(media_type, "image/jpeg");
        assert_eq!(data, "QUJD");
        assert!(parse_thumb_image("  ").is_none());
    }

    #[test]
    fn compact_observation_strips_images_and_caps_at_6000() {
        let big = "x".repeat(8000);
        let messages = vec![
            ChatMessage::Assistant {
                text: "old".into(),
                calls: Vec::new(),
            },
            ChatMessage::User(vec![
                ChatPart::Text(format!(
                    "PAGE STATE\ndata:image/jpeg;base64,/9j/4AAQSkZJRg==\n{big}"
                )),
                ChatPart::Image {
                    media_type: "image/jpeg".into(),
                    data: "AAAA".into(),
                },
            ]),
        ];
        let compact = build_compact_observation(&messages, "https://example.com");
        assert!(compact.chars().count() <= 6000);
        assert!(!compact.contains("old"));
        assert!(!compact.contains("/9j/4AAQSkZJRg=="));
        assert!(!compact.contains("AAAA"));
        assert!(compact.contains("[image omitted]"));
    }
}
