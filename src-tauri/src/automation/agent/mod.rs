//! The AI agent: looks at a tab, asks the model what to do, runs its tools, and repeats.
//! Runs keep their conversation, so a finished run can take a follow-up.

mod attach;
pub mod evals;
pub mod memory;
mod observe;
pub mod prompt;
mod run_loop;
mod runs;
mod store;
pub(crate) mod tools;
pub mod training;

use tauri::AppHandle;

use crate::automation::clip;
use crate::automation::flows::{self, Flow};

pub use attach::{AgentAttachment, read_file as read_attachment_file};
pub use prompt::preview_prompt_context;
pub use runs::{
    AgentAccess, AgentRun, ArenaEntry, ArenaSession, ForkOptions, HelperMessage, PlanItem,
    StartOptions, allow_risk, answer, clear, clear_dialog, cockpit, continue_run, delete,
    desktop_session_active, edit_message, end_idle_sessions, fork_at, init, note_dialog,
    pick_arena_winner, rate_step, reply, resume, run_assertions, run_detail, run_for_tab, run_tab,
    runs, session, session_checkpoint, session_gate, session_step, set_access, set_assertions,
    set_autonomy, set_promoted_flow, set_run_gold, slice_flow_steps, start_arena, start_with,
    steer_helpers, stop, stop_arena, stop_children, stop_desktop, stop_focused, tab_closed,
    take_over, update_plan,
};
pub use tools::data::{AgentDiagnostics, capture_diagnostics};

pub(crate) fn download_owner(id: u32) -> Option<crate::downloads::DownloadRun> {
    runs::with_run(id, |state| {
        (state.run.source == "agent" && state.run.status == "running" && !state.stop)
            .then_some(crate::downloads::DownloadRun { id, started: state.run.started })
    }).flatten()
}

/// Builds a parameterized playbook draft from a finished or running agent task's recorded steps.
pub fn draft_playbook(
    app: &AppHandle,
    run_id: u32,
    step_indices: Option<Vec<usize>>,
    use_ai: bool,
) -> Result<crate::automation::playbook::PlaybookDraft, String> {
    let (goal, start_url, steps, assertions) = slice_flow_steps(run_id, step_indices.as_deref())?;
    Ok(crate::automation::playbook::build_draft_with_ai(
        app, run_id, &goal, &start_url, steps, assertions, use_ai,
    ))
}

/// Saves a drafted playbook as a reusable flow and links it back to the originating run.
pub fn promote_playbook(
    app: &AppHandle,
    run_id: u32,
    draft: crate::automation::playbook::PlaybookDraft,
) -> Result<Flow, String> {
    let flow = crate::automation::playbook::promote_draft(app, draft)?;
    set_promoted_flow(app, run_id, flow.id.clone());
    Ok(flow)
}

/// Saves the page actions of a run as a new flow. Returns the flow's id.
pub fn save_flow(app: &AppHandle, id: u32) -> Result<String, String> {
    let (goal, start_url, steps) = runs::with_run(id, |state| {
        (
            state.run.goal.clone(),
            state.run.start_url.clone(),
            state.flow_steps.clone(),
        )
    })
    .ok_or("That run was removed.")?;
    if steps.is_empty() {
        return Err("This run has no page actions to save.".into());
    }
    let starts_with_navigate = steps.first().is_some_and(|step| step.kind == "navigate");
    let web = start_url.starts_with("http://") || start_url.starts_with("https://");
    let flow = Flow {
        name: format!("Agent: {}", clip(goal.lines().next().unwrap_or(""), 60)),
        description: clip(&goal, 300),
        start_url: if starts_with_navigate || !web {
            String::new()
        } else {
            start_url
        },
        steps,
        ..Flow::default()
    };
    flows::save(app, flow).map(|flow| flow.id)
}

/// Promotes a run into a scheduled or diff-watching flow and links it back to the run.
pub fn promote_schedule(
    app: &AppHandle,
    run_id: u32,
    request: flows::SchedulePromotionRequest,
) -> Result<Flow, String> {
    let (goal, start_url, steps, assertions, model, budget, access) =
        runs::with_run(run_id, |state| {
            (
                state.run.goal.clone(),
                state.run.start_url.clone(),
                state.flow_steps.clone(),
                state.run.assertions.clone(),
                state.run.model.clone(),
                state.run.budget,
                Some(state.run.access.clone()),
            )
        })
        .ok_or("That run was removed.")?;
    let flow = flows::promote_schedule_from_parts(
        app, &goal, &start_url, steps, assertions, model, budget, access, request,
    )?;
    set_promoted_flow(app, run_id, flow.id.clone());
    Ok(flow)
}

/// Builds an unsaved `Flow` snapshot from an agent run for portable playbook export.
pub fn flow_for_export(id: u32) -> Result<Flow, String> {
    let (goal, start_url, steps, assertions, allow_password_autofill) =
        runs::with_run(id, |state| {
            (
                state.run.goal.clone(),
                state.run.start_url.clone(),
                state.flow_steps.clone(),
                state.run.assertions.clone(),
                state.run.access.password_autofill,
            )
        })
        .ok_or("That run was removed.")?;
    if steps.is_empty() && assertions.is_empty() {
        return Err("This run has no recorded actions to export.".into());
    }
    let mut export_steps = steps;
    for spec in assertions {
        export_steps.push(flows::FlowStep {
            kind: "assert".into(),
            assertion: Some(spec),
            ..flows::FlowStep::default()
        });
    }
    let starts_with_navigate = export_steps
        .first()
        .is_some_and(|step| step.kind == "navigate");
    let web = start_url.starts_with("http://") || start_url.starts_with("https://");
    Ok(Flow {
        name: format!("Agent: {}", clip(goal.lines().next().unwrap_or(""), 60)),
        description: clip(&goal, 300),
        start_url: if starts_with_navigate || !web {
            String::new()
        } else {
            start_url
        },
        steps: export_steps,
        allow_password_autofill,
        ..Flow::default()
    })
}
