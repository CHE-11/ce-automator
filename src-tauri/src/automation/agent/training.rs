//! Curated trajectories, DPO preference pairs, mandatory secret scrubbing, and dataset exports.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::automation::flows::FlowStep;
use crate::automation::scrub::{self, ScrubReport};
use crate::automation::{clip, now_ms};
use crate::{files, paths};

pub const STORE_FILE: &str = "agent-training.json";
const TRAJECTORIES_DIR: &str = "agent-trajectories";
const SYNTHETIC_RUN_ID_BASE: u32 = 900_000;
const MAX_CURATED_RUNS: usize = 1000;
const MAX_PREFERENCES: usize = 2000;
const MAX_PENDING_REJECTED: usize = 200;
const MAX_SCRUB_SAMPLES: usize = 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolResultRecord {
    pub call_id: String,
    pub output: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct TurnRecord {
    pub turn_id: u32,
    pub url: String,
    pub compact_observation: String,
    pub system_hash: String,
    pub assistant_text: String,
    pub tool_calls: Vec<ToolCallRecord>,
    pub tool_results: Vec<ToolResultRecord>,
    pub latency_ms: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct CuratedTrajectory {
    pub run_id: u32,
    pub goal: String,
    pub url: String,
    pub source: String,
    pub gold: bool,
    pub created: u64,
    pub turns: Vec<TurnRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PreferencePair {
    pub id: String,
    pub run_id: u32,
    pub turn_id: u32,
    pub reason: String,
    pub url: String,
    pub prompt_summary: String,
    pub chosen_text: String,
    pub rejected_text: String,
    pub note: String,
    pub created: u64,
    #[serde(default)]
    pub chosen_calls: Vec<ToolCallRecord>,
    #[serde(default)]
    pub rejected_calls: Vec<ToolCallRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct CuratedRunInfo {
    pub run_id: u32,
    pub goal: String,
    pub url: String,
    pub turns: usize,
    pub gold: bool,
    pub created: u64,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct TrainingSummary {
    pub curated_runs: Vec<CuratedRunInfo>,
    pub total_turns: usize,
    pub preference_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ScrubPreviewSample {
    pub run_id: u32,
    pub category: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ScrubPreview {
    pub run_count: usize,
    pub turn_count: usize,
    pub redactions: usize,
    pub categories: Vec<String>,
    pub samples: Vec<ScrubPreviewSample>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DatasetExportResult {
    pub path: String,
    pub records: usize,
    pub redactions: usize,
    pub format: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BundleExportResult {
    pub dir: String,
    pub train_count: usize,
    pub val_count: usize,
    pub dpo_count: usize,
    pub redactions: usize,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PendingRejected {
    run_id: u32,
    turn_id: u32,
    reason: String,
    url: String,
    prompt_summary: String,
    rejected_text: String,
    rejected_calls: Vec<ToolCallRecord>,
    note: String,
    created: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TrainingStore {
    curated_runs: Vec<CuratedRunInfo>,
    preferences: Vec<PreferencePair>,
    pending_rejected: Vec<PendingRejected>,
}

struct LoadedStore {
    path: PathBuf,
    store: TrainingStore,
}

fn cache() -> &'static Mutex<Option<LoadedStore>> {
    static CACHE: OnceLock<Mutex<Option<LoadedStore>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn load_store(app: &AppHandle) -> MutexGuard<'static, Option<LoadedStore>> {
    let path = paths::data_file(app, STORE_FILE);
    let mut guard = cache().lock().expect("training store lock");
    if guard.as_ref().is_none_or(|loaded| loaded.path != path) {
        let store: TrainingStore = files::read_json(&path);
        *guard = Some(LoadedStore { path, store });
    }
    guard
}

fn save_store(app: &AppHandle, store: &TrainingStore) -> Result<(), String> {
    let vault_values = resolve_vault_values(app);
    let serialized = serde_json::to_string_pretty(store).map_err(|error| error.to_string())?;
    scrub::assert_clean(&serialized, &vault_values)?;
    let path = paths::data_file(app, STORE_FILE);
    files::write_bytes_atomic(&path, serialized.as_bytes())
}

fn mutate_store<T>(
    app: &AppHandle,
    edit: impl FnOnce(&mut TrainingStore) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = load_store(app);
    let loaded = guard.as_mut().expect("loaded training store");
    let out = edit(&mut loaded.store)?;
    save_store(app, &loaded.store)?;
    Ok(out)
}

fn trajectory_path(app: &AppHandle, run_id: u32) -> PathBuf {
    paths::data_file(app, &format!("{TRAJECTORIES_DIR}/{run_id}.json"))
}

fn new_pair_id() -> String {
    format!("dpo{:x}{:04x}", now_ms(), rand::random::<u16>())
}

fn resolve_vault_values(app: &AppHandle) -> Vec<String> {
    let mut vault_values = Vec::new();
    for name in crate::secrets::vault_names(app) {
        if let Ok(Some(value)) = crate::secrets::vault_resolve(app, &name)
            && !value.is_empty()
        {
            vault_values.push(value);
        }
    }
    vault_values
}

#[derive(Default)]
struct ScrubAccumulator {
    redactions: usize,
    categories: Vec<String>,
    samples: Vec<ScrubPreviewSample>,
}

impl ScrubAccumulator {
    fn record(&mut self, run_id: u32, scrubbed: &str, report: ScrubReport) {
        if report.redactions == 0 {
            return;
        }
        self.redactions += report.redactions;
        for category in report.categories {
            if !self.categories.iter().any(|existing| existing == &category) {
                self.categories.push(category.clone());
            }
            if self.samples.len() < MAX_SCRUB_SAMPLES {
                self.samples.push(ScrubPreviewSample {
                    run_id,
                    category,
                    snippet: clip(scrubbed.trim(), 140),
                });
            }
        }
    }
}

fn is_password_secret_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.contains("{{secret:") && lower.contains("password"))
        || lower.contains("autofill_password")
        || lower.contains("autofillpassword")
}

fn is_sensitive_tool_call(call: &ToolCallRecord) -> bool {
    if call.name == "autofill_password" || call.name == "autofillPassword" {
        return true;
    }
    let args_str = serde_json::to_string(&call.arguments).unwrap_or_default();
    is_password_secret_text(&args_str)
}

fn scrub_json_value(
    value: &Value,
    run_id: u32,
    stats: &mut ScrubAccumulator,
    scrub_fn: &mut impl FnMut(&str) -> (String, ScrubReport),
) -> Value {
    match value {
        Value::String(text) => {
            let (clean, report) = scrub_fn(text);
            stats.record(run_id, &clean, report);
            Value::String(clean)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| scrub_json_value(item, run_id, stats, scrub_fn))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let (clean_key, key_report) = scrub_fn(k);
                stats.record(run_id, &clean_key, key_report);
                let clean_val = scrub_json_value(v, run_id, stats, scrub_fn);
                out.insert(clean_key, clean_val);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn scrub_tool_calls_and_results(
    calls: &[ToolCallRecord],
    results: &[ToolResultRecord],
    run_id: u32,
    stats: &mut ScrubAccumulator,
    scrub_fn: &mut impl FnMut(&str) -> (String, ScrubReport),
) -> (Vec<ToolCallRecord>, Vec<ToolResultRecord>) {
    let mut dropped_ids = HashSet::new();
    let mut clean_calls = Vec::with_capacity(calls.len());

    for call in calls {
        if is_sensitive_tool_call(call) {
            if !call.id.is_empty() {
                dropped_ids.insert(call.id.clone());
            }
            stats.record(
                run_id,
                "[DROPPED_PASSWORD_TOOL]",
                ScrubReport {
                    redactions: 1,
                    categories: vec!["password_tool".into()],
                },
            );
            continue;
        }
        let scrubbed_val = scrub_json_value(&call.arguments, run_id, stats, scrub_fn);
        let serialized_args = serde_json::to_string(&scrubbed_val).unwrap_or_default();
        let (scrubbed_args_str, report) = scrub_fn(&serialized_args);
        stats.record(run_id, &scrubbed_args_str, report);
        let final_args = serde_json::from_str::<Value>(&scrubbed_args_str).unwrap_or(scrubbed_val);

        clean_calls.push(ToolCallRecord {
            id: call.id.clone(),
            name: call.name.clone(),
            arguments: final_args,
        });
    }

    let mut clean_results = Vec::with_capacity(results.len());
    for result in results {
        if (!result.call_id.is_empty() && dropped_ids.contains(&result.call_id))
            || is_password_secret_text(&result.output)
        {
            continue;
        }
        let (clean_output, report) = scrub_fn(&result.output);
        stats.record(run_id, &clean_output, report);
        clean_results.push(ToolResultRecord {
            call_id: result.call_id.clone(),
            output: clean_output,
        });
    }

    (clean_calls, clean_results)
}

fn scrub_turn_with(
    turn: &TurnRecord,
    run_id: u32,
    stats: &mut ScrubAccumulator,
    scrub_fn: &mut impl FnMut(&str) -> (String, ScrubReport),
) -> TurnRecord {
    let (url, r_url) = scrub_fn(&turn.url);
    stats.record(run_id, &url, r_url);

    let (compact_observation, r_obs) = scrub_fn(&turn.compact_observation);
    stats.record(run_id, &compact_observation, r_obs);

    let (assistant_text, r_asst) = scrub_fn(&turn.assistant_text);
    stats.record(run_id, &assistant_text, r_asst);

    let (tool_calls, tool_results) = scrub_tool_calls_and_results(
        &turn.tool_calls,
        &turn.tool_results,
        run_id,
        stats,
        scrub_fn,
    );

    TurnRecord {
        turn_id: turn.turn_id,
        url,
        compact_observation,
        system_hash: turn.system_hash.clone(),
        assistant_text,
        tool_calls,
        tool_results,
        latency_ms: turn.latency_ms,
        tokens_in: turn.tokens_in,
        tokens_out: turn.tokens_out,
    }
}

fn scrub_trajectory_with(
    trajectory: &CuratedTrajectory,
    stats: &mut ScrubAccumulator,
    scrub_fn: &mut impl FnMut(&str) -> (String, ScrubReport),
) -> CuratedTrajectory {
    let (goal, r_goal) = scrub_fn(&trajectory.goal);
    stats.record(trajectory.run_id, &goal, r_goal);

    let (url, r_url) = scrub_fn(&trajectory.url);
    stats.record(trajectory.run_id, &url, r_url);

    let (source, r_src) = scrub_fn(&trajectory.source);
    stats.record(trajectory.run_id, &source, r_src);

    let turns = trajectory
        .turns
        .iter()
        .map(|turn| scrub_turn_with(turn, trajectory.run_id, stats, scrub_fn))
        .collect();

    CuratedTrajectory {
        run_id: trajectory.run_id,
        goal,
        url,
        source,
        gold: trajectory.gold,
        created: trajectory.created,
        turns,
    }
}

fn scrub_preference_with(
    pair: &PreferencePair,
    stats: &mut ScrubAccumulator,
    scrub_fn: &mut impl FnMut(&str) -> (String, ScrubReport),
) -> PreferencePair {
    let (url, r_url) = scrub_fn(&pair.url);
    stats.record(pair.run_id, &url, r_url);

    let (prompt_summary, r_prompt) = scrub_fn(&pair.prompt_summary);
    stats.record(pair.run_id, &prompt_summary, r_prompt);

    let (chosen_text, r_chosen) = scrub_fn(&pair.chosen_text);
    stats.record(pair.run_id, &chosen_text, r_chosen);

    let (rejected_text, r_rejected) = scrub_fn(&pair.rejected_text);
    stats.record(pair.run_id, &rejected_text, r_rejected);

    let (note, r_note) = scrub_fn(&pair.note);
    stats.record(pair.run_id, &note, r_note);

    let (chosen_calls, _) =
        scrub_tool_calls_and_results(&pair.chosen_calls, &[], pair.run_id, stats, scrub_fn);
    let (rejected_calls, _) =
        scrub_tool_calls_and_results(&pair.rejected_calls, &[], pair.run_id, stats, scrub_fn);

    PreferencePair {
        id: pair.id.clone(),
        run_id: pair.run_id,
        turn_id: pair.turn_id,
        reason: pair.reason.clone(),
        url,
        prompt_summary,
        chosen_text,
        rejected_text,
        note,
        created: pair.created,
        chosen_calls,
        rejected_calls,
    }
}

pub fn save_trajectory(
    app: &AppHandle,
    run_id: u32,
    goal: &str,
    url: &str,
    source: &str,
    gold: bool,
    turns: &[TurnRecord],
) -> Result<(), String> {
    let raw = CuratedTrajectory {
        run_id,
        goal: goal.to_string(),
        url: url.to_string(),
        source: source.to_string(),
        gold,
        created: now_ms(),
        turns: turns.to_vec(),
    };
    let mut stats = ScrubAccumulator::default();
    let scrubbed = scrub_trajectory_with(&raw, &mut stats, &mut |text| {
        scrub::scrub_with_app(app, text)
    });

    let vault_values = resolve_vault_values(app);
    let serialized = serde_json::to_string_pretty(&scrubbed).map_err(|error| error.to_string())?;
    scrub::assert_clean(&serialized, &vault_values)?;

    let path = trajectory_path(app, run_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    files::write_bytes_atomic(&path, serialized.as_bytes())?;

    let info = CuratedRunInfo {
        run_id: scrubbed.run_id,
        goal: clip(&scrubbed.goal, 240),
        url: clip(&scrubbed.url, 400),
        turns: scrubbed.turns.len(),
        gold: scrubbed.gold,
        created: scrubbed.created,
        source: scrubbed.source,
    };

    mutate_store(app, |store| {
        if let Some(existing) = store
            .curated_runs
            .iter_mut()
            .find(|item| item.run_id == run_id)
        {
            *existing = info;
        } else {
            store.curated_runs.push(info);
            if store.curated_runs.len() > MAX_CURATED_RUNS {
                store.curated_runs.sort_by_key(|item| item.created);
                let excess = store.curated_runs.len() - MAX_CURATED_RUNS;
                store.curated_runs.drain(0..excess);
            }
        }
        Ok(())
    })
}

fn next_synthetic_run_id(app: &AppHandle) -> u32 {
    let mut max_id = SYNTHETIC_RUN_ID_BASE.saturating_sub(1);
    {
        let guard = load_store(app);
        if let Some(loaded) = guard.as_ref() {
            for item in &loaded.store.curated_runs {
                if item.run_id >= SYNTHETIC_RUN_ID_BASE {
                    max_id = max_id.max(item.run_id);
                }
            }
        }
    }
    let dir = paths::data_file(app, TRAJECTORIES_DIR);
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".json"))
                && let Ok(id) = stem.parse::<u32>()
                && id >= SYNTHETIC_RUN_ID_BASE
            {
                max_id = max_id.max(id);
            }
        }
    }
    max_id.saturating_add(1)
}

fn step_to_tool_call(step: &FlowStep) -> Option<(String, Value, String)> {
    if step.disabled || step.kind == "autofillPassword" || step.kind == "autofill_password" {
        return None;
    }
    if step.kind == "type" && is_password_secret_text(&step.text) {
        return None;
    }
    let (name, args, summary) = match step.kind.as_str() {
        "navigate" => (
            "navigate".to_string(),
            json!({ "url": step.url }),
            format!("Navigate to {}", clip(&step.url, 120)),
        ),
        "click" => {
            if let Some(target) = &step.target {
                let mut obj = json!({
                    "target": target,
                    "double": step.clicks >= 2,
                });
                if !step.keys.is_empty() {
                    obj["button"] = Value::String(step.keys.clone());
                }
                (
                    "click".to_string(),
                    obj,
                    format!("Click {}", clip(&target.name, 60)),
                )
            } else {
                (
                    "click_xy".to_string(),
                    json!({
                        "x": step.x.unwrap_or(0.0),
                        "y": step.y.unwrap_or(0.0),
                    }),
                    "Click at coordinates".to_string(),
                )
            }
        }
        "type" => (
            "type".to_string(),
            json!({
                "target": step.target,
                "text": step.text,
            }),
            format!(
                "Type into {}",
                step.target
                    .as_ref()
                    .map(|t| t.name.as_str())
                    .unwrap_or("field")
            ),
        ),
        "press" => (
            "press".to_string(),
            json!({ "keys": step.keys }),
            format!("Press {}", step.keys),
        ),
        "select" => (
            "select".to_string(),
            json!({
                "target": step.target,
                "values": step.values,
            }),
            format!("Select {}", step.values.join(", ")),
        ),
        "scroll" => (
            "scroll".to_string(),
            json!({
                "direction": if step.text.is_empty() { "down" } else { step.text.as_str() },
            }),
            "Scroll page".to_string(),
        ),
        "hover" => (
            "hover".to_string(),
            json!({ "target": step.target }),
            "Hover element".to_string(),
        ),
        "drag" => (
            "drag".to_string(),
            json!({
                "target": step.target,
                "to": step.to,
                "x": step.x,
                "y": step.y,
                "toX": step.to_x,
                "toY": step.to_y,
            }),
            "Drag element".to_string(),
        ),
        "upload" => (
            "upload".to_string(),
            json!({
                "target": step.target,
                "paths": step.values,
            }),
            "Upload file".to_string(),
        ),
        "wait" | "waitFor" => (
            "wait".to_string(),
            json!({
                "seconds": step.seconds,
                "text": step.text,
            }),
            "Wait".to_string(),
        ),
        "back" => ("back".to_string(), json!({}), "Go back".to_string()),
        "extract" => (
            "extract".to_string(),
            json!({ "spec": step.spec }),
            "Extract data".to_string(),
        ),
        "dialog" => (
            "answer_dialog".to_string(),
            json!({
                "accept": step.keys != "dismiss",
                "text": step.text,
            }),
            "Answer dialog".to_string(),
        ),
        other => (
            other.to_string(),
            serde_json::to_value(step).unwrap_or_else(|_| json!({})),
            format!("Perform {other}"),
        ),
    };
    Some((name, args, summary))
}

pub fn save_demo_trajectory(
    app: &AppHandle,
    goal: &str,
    start_url: &str,
    steps: &[FlowStep],
) -> Result<String, String> {
    let run_id = next_synthetic_run_id(app);
    let mut current_url = start_url.to_string();
    let mut turns = Vec::new();

    for (idx, step) in steps.iter().enumerate() {
        let call_id = format!("demo_{run_id}_{}", idx + 1);
        let Some((name, arguments, summary)) = step_to_tool_call(step) else {
            continue;
        };
        if step.kind == "navigate" && !step.url.trim().is_empty() {
            current_url = step.url.clone();
        }
        turns.push(TurnRecord {
            turn_id: (turns.len() + 1) as u32,
            url: current_url.clone(),
            compact_observation: format!("Page URL: {current_url}"),
            system_hash: "demo-synthesis".into(),
            assistant_text: summary,
            tool_calls: vec![ToolCallRecord {
                id: call_id.clone(),
                name,
                arguments,
            }],
            tool_results: vec![ToolResultRecord {
                call_id,
                output: "OK".into(),
            }],
            latency_ms: 0,
            tokens_in: 0,
            tokens_out: 0,
        });
    }

    save_trajectory(app, run_id, goal, start_url, "demo", true, &turns)?;
    Ok(run_id.to_string())
}

pub fn record_rejected_branch(
    app: &AppHandle,
    run_id: u32,
    turn_id: u32,
    reason: &str,
    url: &str,
    prompt_summary: &str,
    rejected_text: &str,
    rejected_calls: Vec<ToolCallRecord>,
    note: &str,
) {
    let mut stats = ScrubAccumulator::default();
    let mut scrub_fn = |text: &str| scrub::scrub_with_app(app, text);

    let (clean_url, _) = scrub_fn(url);
    let (clean_prompt, _) = scrub_fn(prompt_summary);
    let (clean_rejected, _) = scrub_fn(rejected_text);
    let (clean_note, _) = scrub_fn(note);
    let (clean_calls, _) =
        scrub_tool_calls_and_results(&rejected_calls, &[], run_id, &mut stats, &mut scrub_fn);

    let result = mutate_store(app, |store| {
        if reason == "thumbs_down" && !clean_note.trim().is_empty() {
            store
                .pending_rejected
                .retain(|item| !(item.run_id == run_id && item.turn_id == turn_id));
            store.preferences.push(PreferencePair {
                id: new_pair_id(),
                run_id,
                turn_id,
                reason: reason.to_string(),
                url: clean_url,
                prompt_summary: clean_prompt,
                chosen_text: format!("Correction guidance: {}", clean_note.trim()),
                rejected_text: clean_rejected,
                note: clean_note,
                created: now_ms(),
                chosen_calls: Vec::new(),
                rejected_calls: clean_calls,
            });
            if store.preferences.len() > MAX_PREFERENCES {
                let excess = store.preferences.len() - MAX_PREFERENCES;
                store.preferences.drain(0..excess);
            }
        } else {
            store
                .pending_rejected
                .retain(|item| !(item.run_id == run_id && item.turn_id == turn_id));
            store.pending_rejected.push(PendingRejected {
                run_id,
                turn_id,
                reason: reason.to_string(),
                url: clean_url,
                prompt_summary: clean_prompt,
                rejected_text: clean_rejected,
                rejected_calls: clean_calls,
                note: clean_note,
                created: now_ms(),
            });
            if store.pending_rejected.len() > MAX_PENDING_REJECTED {
                let excess = store.pending_rejected.len() - MAX_PENDING_REJECTED;
                store.pending_rejected.drain(0..excess);
            }
        }
        Ok(())
    });

    if let Err(error) = result {
        eprintln!("agent training record_rejected_branch: {error}");
    }
}

pub fn complete_preference_pair(
    app: &AppHandle,
    run_id: u32,
    turn_id: u32,
    chosen_text: &str,
    chosen_calls: Vec<ToolCallRecord>,
) {
    let mut stats = ScrubAccumulator::default();
    let mut scrub_fn = |text: &str| scrub::scrub_with_app(app, text);

    let (clean_chosen, _) = scrub_fn(chosen_text);
    let (clean_calls, _) =
        scrub_tool_calls_and_results(&chosen_calls, &[], run_id, &mut stats, &mut scrub_fn);

    let result = mutate_store(app, |store| {
        let Some(pos) = store
            .pending_rejected
            .iter()
            .rposition(|item| item.run_id == run_id && item.turn_id == turn_id)
        else {
            return Ok(());
        };
        let pending = store.pending_rejected.remove(pos);
        store.preferences.push(PreferencePair {
            id: new_pair_id(),
            run_id: pending.run_id,
            turn_id: pending.turn_id,
            reason: pending.reason,
            url: pending.url,
            prompt_summary: pending.prompt_summary,
            chosen_text: clean_chosen,
            rejected_text: pending.rejected_text,
            note: pending.note,
            created: now_ms(),
            chosen_calls: clean_calls,
            rejected_calls: pending.rejected_calls,
        });
        if store.preferences.len() > MAX_PREFERENCES {
            let excess = store.preferences.len() - MAX_PREFERENCES;
            store.preferences.drain(0..excess);
        }
        Ok(())
    });

    if let Err(error) = result {
        eprintln!("agent training complete_preference_pair: {error}");
    }
}

pub fn summary(app: &AppHandle) -> TrainingSummary {
    let guard = load_store(app);
    let mut curated_runs = guard
        .as_ref()
        .map(|loaded| loaded.store.curated_runs.clone())
        .unwrap_or_default();
    curated_runs.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| b.run_id.cmp(&a.run_id))
    });
    let total_turns = curated_runs.iter().map(|run| run.turns).sum();
    let preference_count = guard
        .as_ref()
        .map(|loaded| loaded.store.preferences.len())
        .unwrap_or(0);
    TrainingSummary {
        curated_runs,
        total_turns,
        preference_count,
    }
}

pub fn list_preferences(app: &AppHandle) -> Vec<PreferencePair> {
    let guard = load_store(app);
    let mut pairs = guard
        .as_ref()
        .map(|loaded| loaded.store.preferences.clone())
        .unwrap_or_default();
    pairs.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    pairs
}

pub fn delete_preference(app: &AppHandle, id: &str) -> bool {
    mutate_store(app, |store| {
        let before = store.preferences.len();
        store.preferences.retain(|pair| pair.id != id);
        Ok(store.preferences.len() != before)
    })
    .unwrap_or(false)
}

fn selected_run_ids(app: &AppHandle, run_ids: &[u32]) -> Vec<u32> {
    if !run_ids.is_empty() {
        return run_ids.to_vec();
    }
    summary(app)
        .curated_runs
        .into_iter()
        .map(|run| run.run_id)
        .collect()
}

fn load_scrubbed_trajectories(
    app: &AppHandle,
    run_ids: &[u32],
    stats: &mut ScrubAccumulator,
) -> Vec<CuratedTrajectory> {
    let ids = selected_run_ids(app, run_ids);
    let mut out = Vec::new();
    for run_id in ids {
        let path = trajectory_path(app, run_id);
        if !path.is_file() {
            continue;
        }
        let traj: CuratedTrajectory = files::read_json(&path);
        if traj.run_id == 0 && traj.turns.is_empty() && traj.goal.is_empty() {
            continue;
        }
        let clean =
            scrub_trajectory_with(&traj, stats, &mut |text| scrub::scrub_with_app(app, text));
        out.push(clean);
    }
    out
}

pub fn preview_scrub(app: &AppHandle, run_ids: &[u32]) -> ScrubPreview {
    let mut stats = ScrubAccumulator::default();
    let trajectories = load_scrubbed_trajectories(app, run_ids, &mut stats);
    let turn_count = trajectories.iter().map(|traj| traj.turns.len()).sum();
    ScrubPreview {
        run_count: trajectories.len(),
        turn_count,
        redactions: stats.redactions,
        categories: stats.categories,
        samples: stats.samples,
    }
}

fn trajectory_system_prompt(traj: &CuratedTrajectory) -> String {
    format!(
        "You are a browser automation agent in ce-automator. Accomplish the user's goal accurately using browser tools.\nGoal: {}",
        traj.goal.trim()
    )
}

fn turn_user_message(traj: &CuratedTrajectory, turn: &TurnRecord, idx: usize) -> String {
    if idx == 0 {
        format!(
            "Goal: {}\nURL: {}\nObservation:\n{}",
            traj.goal.trim(),
            turn.url.trim(),
            turn.compact_observation.trim()
        )
    } else {
        format!(
            "URL: {}\nObservation:\n{}",
            turn.url.trim(),
            turn.compact_observation.trim()
        )
    }
}

pub(crate) fn format_sft_record(format: &str, traj: &CuratedTrajectory) -> Result<Value, String> {
    let system = trajectory_system_prompt(traj);
    match format {
        "openai_chat" => {
            let mut messages = vec![json!({ "role": "system", "content": system })];
            for (idx, turn) in traj.turns.iter().enumerate() {
                messages.push(json!({
                    "role": "user",
                    "content": turn_user_message(traj, turn, idx),
                }));
                let mut assistant = json!({
                    "role": "assistant",
                    "content": turn.assistant_text,
                });
                if !turn.tool_calls.is_empty() {
                    let calls: Vec<Value> = turn
                        .tool_calls
                        .iter()
                        .map(|call| {
                            json!({
                                "id": call.id,
                                "type": "function",
                                "function": {
                                    "name": call.name,
                                    "arguments": serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".into()),
                                }
                            })
                        })
                        .collect();
                    assistant["tool_calls"] = Value::Array(calls);
                }
                messages.push(assistant);
                for result in &turn.tool_results {
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": result.call_id,
                        "content": result.output,
                    }));
                }
            }
            Ok(json!({ "messages": messages }))
        }
        "anthropic_messages" => {
            let mut messages = Vec::new();
            for (idx, turn) in traj.turns.iter().enumerate() {
                messages.push(json!({
                    "role": "user",
                    "content": turn_user_message(traj, turn, idx),
                }));
                let mut blocks = Vec::new();
                if !turn.assistant_text.trim().is_empty() {
                    blocks.push(json!({
                        "type": "text",
                        "text": turn.assistant_text,
                    }));
                }
                for call in &turn.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": call.arguments,
                    }));
                }
                if blocks.is_empty() {
                    blocks.push(json!({ "type": "text", "text": "" }));
                }
                messages.push(json!({
                    "role": "assistant",
                    "content": blocks,
                }));
                if !turn.tool_results.is_empty() {
                    let result_blocks: Vec<Value> = turn
                        .tool_results
                        .iter()
                        .map(|result| {
                            json!({
                                "type": "tool_result",
                                "tool_use_id": result.call_id,
                                "content": result.output,
                            })
                        })
                        .collect();
                    messages.push(json!({
                        "role": "user",
                        "content": result_blocks,
                    }));
                }
            }
            Ok(json!({ "system": system, "messages": messages }))
        }
        "unsloth_sharegpt" => {
            let mut conversations = vec![json!({ "from": "system", "value": system })];
            for (idx, turn) in traj.turns.iter().enumerate() {
                conversations.push(json!({
                    "from": "human",
                    "value": turn_user_message(traj, turn, idx),
                }));
                let mut gpt_value = turn.assistant_text.clone();
                if !turn.tool_calls.is_empty() {
                    let calls_json =
                        serde_json::to_string(&turn.tool_calls).unwrap_or_else(|_| "[]".into());
                    if !gpt_value.trim().is_empty() {
                        gpt_value.push('\n');
                    }
                    gpt_value.push_str(&format!("<tool_calls>{calls_json}</tool_calls>"));
                }
                conversations.push(json!({
                    "from": "gpt",
                    "value": gpt_value,
                }));
                for result in &turn.tool_results {
                    conversations.push(json!({
                        "from": "observation",
                        "value": format!("[{}] {}", result.call_id, result.output),
                    }));
                }
            }
            Ok(json!({ "conversations": conversations }))
        }
        other => Err(format!("Unsupported dataset format \"{other}\".")),
    }
}

fn format_response_with_calls(text: &str, calls: &[ToolCallRecord]) -> String {
    if calls.is_empty() {
        return text.to_string();
    }
    let calls_json = serde_json::to_string(calls).unwrap_or_else(|_| "[]".into());
    if text.trim().is_empty() {
        format!("<tool_calls>{calls_json}</tool_calls>")
    } else {
        format!("{text}\n<tool_calls>{calls_json}</tool_calls>")
    }
}

pub(crate) fn format_dpo_record(pair: &PreferencePair) -> Value {
    let prompt = if pair.url.trim().is_empty() {
        pair.prompt_summary.clone()
    } else {
        format!("URL: {}\n{}", pair.url.trim(), pair.prompt_summary.trim())
    };
    json!({
        "prompt": prompt,
        "chosen": format_response_with_calls(&pair.chosen_text, &pair.chosen_calls),
        "rejected": format_response_with_calls(&pair.rejected_text, &pair.rejected_calls),
        "metadata": {
            "id": pair.id,
            "runId": pair.run_id,
            "turnId": pair.turn_id,
            "reason": pair.reason,
            "url": pair.url,
        }
    })
}

pub(crate) fn split_train_val(
    items: &[CuratedTrajectory],
) -> (Vec<CuratedTrajectory>, Vec<CuratedTrajectory>) {
    let mut sorted = items.to_vec();
    sorted.sort_by_key(|item| item.run_id);
    if sorted.len() < 2 {
        return (sorted, Vec::new());
    }
    let val_target = (sorted.len() / 10).max(1);
    let train_count = sorted.len() - val_target;
    let val = sorted.split_off(train_count);
    (sorted, val)
}

fn trajectories_to_jsonl(
    format: &str,
    trajectories: &[CuratedTrajectory],
) -> Result<String, String> {
    let mut lines = Vec::with_capacity(trajectories.len());
    for traj in trajectories {
        let record = format_sft_record(format, traj)?;
        lines.push(serde_json::to_string(&record).map_err(|error| error.to_string())?);
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

fn pairs_to_jsonl(pairs: &[PreferencePair]) -> Result<String, String> {
    let mut lines = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let record = format_dpo_record(pair);
        lines.push(serde_json::to_string(&record).map_err(|error| error.to_string())?);
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

pub fn export_sft_jsonl(
    app: &AppHandle,
    format: &str,
    run_ids: &[u32],
    path: &str,
) -> Result<DatasetExportResult, String> {
    let mut stats = ScrubAccumulator::default();
    let trajectories = load_scrubbed_trajectories(app, run_ids, &mut stats);
    let content = trajectories_to_jsonl(format, &trajectories)?;

    let vault_values = resolve_vault_values(app);
    scrub::assert_clean(&content, &vault_values)?;
    files::write_text_file(Path::new(path), &content)?;

    Ok(DatasetExportResult {
        path: path.to_string(),
        records: trajectories.len(),
        redactions: stats.redactions,
        format: format.to_string(),
    })
}

pub fn export_dpo_jsonl(
    app: &AppHandle,
    pair_ids: &[String],
    path: &str,
) -> Result<DatasetExportResult, String> {
    let all = list_preferences(app);
    let selected: Vec<PreferencePair> = if pair_ids.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|pair| pair_ids.iter().any(|id| id == &pair.id))
            .collect()
    };

    let mut stats = ScrubAccumulator::default();
    let scrubbed: Vec<PreferencePair> = selected
        .iter()
        .map(|pair| {
            scrub_preference_with(pair, &mut stats, &mut |text| {
                scrub::scrub_with_app(app, text)
            })
        })
        .collect();

    let content = pairs_to_jsonl(&scrubbed)?;
    let vault_values = resolve_vault_values(app);
    scrub::assert_clean(&content, &vault_values)?;
    files::write_text_file(Path::new(path), &content)?;

    Ok(DatasetExportResult {
        path: path.to_string(),
        records: scrubbed.len(),
        redactions: stats.redactions,
        format: "dpo".into(),
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn modelfile_text(base_model: &str) -> String {
    let model = if base_model.trim().is_empty() {
        "qwen2.5:7b"
    } else {
        base_model.trim()
    };
    format!(
        "FROM {model}\n\
         PARAMETER temperature 0.2\n\
         PARAMETER top_p 0.9\n\
         SYSTEM \"\"\"You are a browser automation agent inside ce-automator. Plan clearly, use page refs, and call done when the task is complete.\"\"\"\n"
    )
}

fn unsloth_script_text(base_model: &str) -> String {
    let model = if base_model.trim().is_empty() {
        "unsloth/Qwen2.5-7B-Instruct-bnb-4bit"
    } else {
        base_model.trim()
    };
    format!(
        r#"#!/usr/bin/env python3
"""Fine-tune a browser agent model with Unsloth (SFT + optional DPO)."""

from datasets import load_dataset
from trl import SFTConfig, SFTTrainer, DPOConfig, DPOTrainer
from unsloth import FastLanguageModel
from unsloth.chat_templates import get_chat_template, standardize_sharegpt

BASE_MODEL = {model:?}
MAX_SEQ_LENGTH = 4096

model, tokenizer = FastLanguageModel.from_pretrained(
    model_name=BASE_MODEL,
    max_seq_length=MAX_SEQ_LENGTH,
    load_in_4bit=True,
)
model = FastLanguageModel.get_peft_model(
    model,
    r=16,
    target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    lora_alpha=16,
    lora_dropout=0,
    bias="none",
    use_gradient_checkpointing="unsloth",
)
tokenizer = get_chat_template(tokenizer, chat_template="chatml")

def format_prompts(examples):
    convos = examples["conversations"]
    texts = [
        tokenizer.apply_chat_template(convo, tokenize=False, add_generation_prompt=False)
        for convo in convos
    ]
    return {{"text": texts}}

train_ds = standardize_sharegpt(load_dataset("json", data_files="train_sft.jsonl", split="train"))
train_ds = train_ds.map(format_prompts, batched=True)

val_files = "val_sft.jsonl"
val_ds = None
try:
    candidate = load_dataset("json", data_files=val_files, split="train")
    if len(candidate) > 0:
        val_ds = standardize_sharegpt(candidate).map(format_prompts, batched=True)
except Exception:
    val_ds = None

trainer = SFTTrainer(
    model=model,
    tokenizer=tokenizer,
    train_dataset=train_ds,
    eval_dataset=val_ds,
    dataset_text_field="text",
    max_seq_length=MAX_SEQ_LENGTH,
    args=SFTConfig(
        output_dir="outputs-sft",
        per_device_train_batch_size=2,
        gradient_accumulation_steps=4,
        num_train_epochs=2,
        learning_rate=2e-4,
        logging_steps=5,
        save_strategy="epoch",
    ),
)
trainer.train()

try:
    dpo_ds = load_dataset("json", data_files="train_dpo.jsonl", split="train")
    if len(dpo_ds) > 0:
        dpo_trainer = DPOTrainer(
            model=model,
            ref_model=None,
            tokenizer=tokenizer,
            train_dataset=dpo_ds,
            args=DPOConfig(
                output_dir="outputs-dpo",
                per_device_train_batch_size=1,
                gradient_accumulation_steps=4,
                num_train_epochs=1,
                learning_rate=5e-5,
                beta=0.1,
            ),
        )
        dpo_trainer.train()
except Exception:
    pass

model.save_pretrained_gguf("outputs-gguf", tokenizer, quantization_method="q4_k_m")
"#
    )
}

fn bundle_readme_text(
    base_model: &str,
    train_count: usize,
    val_count: usize,
    dpo_count: usize,
) -> String {
    let model = if base_model.trim().is_empty() {
        "qwen2.5:7b"
    } else {
        base_model.trim()
    };
    format!(
        "# ce-automator Agent Fine-Tune Bundle\n\n\
         Base model: `{model}`\n\
         - `train_sft.jsonl`: {train_count} curated trajectories (ShareGPT format)\n\
         - `val_sft.jsonl`: {val_count} validation trajectories\n\
         - `train_dpo.jsonl`: {dpo_count} preference pairs\n\
         - `train_unsloth.py`: Unsloth QLoRA SFT + optional DPO script\n\
         - `Modelfile`: Ollama Modelfile template\n\
         - `manifest.json`: SHA-256 checksums for every file in this bundle\n\n\
         ## Quick Start\n\n\
         ```bash\n\
         pip install unsloth datasets trl\n\
         python train_unsloth.py\n\
         ollama create ce-agent -f Modelfile\n\
         ```\n"
    )
}

pub fn export_finetune_bundle(
    app: &AppHandle,
    dir_path: &str,
    base_model: &str,
    run_ids: &[u32],
) -> Result<BundleExportResult, String> {
    let dir = Path::new(dir_path);
    if !dir.is_absolute() {
        return Err("Choose a full folder path.".into());
    }
    fs::create_dir_all(dir)
        .map_err(|error| format!("Could not create {}: {error}", dir.display()))?;

    let mut stats = ScrubAccumulator::default();
    let trajectories = load_scrubbed_trajectories(app, run_ids, &mut stats);
    let (train_trajs, val_trajs) = split_train_val(&trajectories);

    let all_prefs = list_preferences(app);
    let scrubbed_prefs: Vec<PreferencePair> = all_prefs
        .iter()
        .map(|pair| {
            scrub_preference_with(pair, &mut stats, &mut |text| {
                scrub::scrub_with_app(app, text)
            })
        })
        .collect();

    let (clean_base_model, _) = scrub::scrub_with_app(app, base_model);
    let train_sft = trajectories_to_jsonl("unsloth_sharegpt", &train_trajs)?;
    let val_sft = trajectories_to_jsonl("unsloth_sharegpt", &val_trajs)?;
    let train_dpo = pairs_to_jsonl(&scrubbed_prefs)?;
    let modelfile = modelfile_text(&clean_base_model);
    let script = unsloth_script_text(&clean_base_model);
    let readme = bundle_readme_text(
        &clean_base_model,
        train_trajs.len(),
        val_trajs.len(),
        scrubbed_prefs.len(),
    );

    let payload_files: Vec<(&str, String)> = vec![
        ("train_sft.jsonl", train_sft),
        ("val_sft.jsonl", val_sft),
        ("train_dpo.jsonl", train_dpo),
        ("Modelfile", modelfile),
        ("train_unsloth.py", script),
        ("README.md", readme),
    ];

    let vault_values = resolve_vault_values(app);
    for (_, content) in &payload_files {
        scrub::assert_clean(content, &vault_values)?;
    }

    let mut manifest_entries = Vec::with_capacity(payload_files.len());
    let mut written_files = Vec::with_capacity(payload_files.len() + 1);
    for (name, content) in &payload_files {
        let target = dir.join(name);
        files::write_text_file(&target, content)?;
        manifest_entries.push(json!({
            "name": name,
            "bytes": content.len(),
            "sha256": sha256_hex(content.as_bytes()),
        }));
        written_files.push((*name).to_string());
    }

    let manifest = json!({
        "created": now_ms(),
        "baseModel": clean_base_model,
        "trainCount": train_trajs.len(),
        "valCount": val_trajs.len(),
        "dpoCount": scrubbed_prefs.len(),
        "redactions": stats.redactions,
        "files": manifest_entries,
    });
    let manifest_text =
        serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?;
    scrub::assert_clean(&manifest_text, &vault_values)?;
    files::write_text_file(&dir.join("manifest.json"), &manifest_text)?;
    written_files.push("manifest.json".into());

    Ok(BundleExportResult {
        dir: dir_path.to_string(),
        train_count: train_trajs.len(),
        val_count: val_trajs.len(),
        dpo_count: scrubbed_prefs.len(),
        redactions: stats.redactions,
        files: written_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_trajectory() -> CuratedTrajectory {
        CuratedTrajectory {
            run_id: 42,
            goal: "Search Rust docs on https://user:pw@example.com".into(),
            url: "https://example.com/?token=tok_123".into(),
            source: "agent".into(),
            gold: true,
            created: 1_000,
            turns: vec![TurnRecord {
                turn_id: 1,
                url: "https://example.com/?token=tok_123".into(),
                compact_observation: "Authorization: Bearer my-bearer-secret".into(),
                system_hash: "abc".into(),
                assistant_text: "Clicking search with key sk-proj123456".into(),
                tool_calls: vec![
                    ToolCallRecord {
                        id: "c1".into(),
                        name: "click".into(),
                        arguments: json!({ "ref": 3, "note": "secret=val123" }),
                    },
                    ToolCallRecord {
                        id: "c_pw".into(),
                        name: "autofill_password".into(),
                        arguments: json!({ "ref": 9 }),
                    },
                    ToolCallRecord {
                        id: "c_pw2".into(),
                        name: "type".into(),
                        arguments: json!({ "ref": 10, "text": "{{secret:example.com-password}}" }),
                    },
                ],
                tool_results: vec![
                    ToolResultRecord {
                        call_id: "c1".into(),
                        output: "Clicked on C:\\Users\\Connor\\file.txt".into(),
                    },
                    ToolResultRecord {
                        call_id: "c_pw".into(),
                        output: "Autofilled password".into(),
                    },
                    ToolResultRecord {
                        call_id: "c_pw2".into(),
                        output: "Typed password".into(),
                    },
                ],
                latency_ms: 120,
                tokens_in: 500,
                tokens_out: 40,
            }],
        }
    }

    #[test]
    fn scrubs_secrets_and_drops_password_tools() {
        let vault = vec!["my-vault-pass-999".to_string()];
        let mut raw = sample_trajectory();
        raw.turns[0].compact_observation = "Bearer abcdef123456 and my-vault-pass-999".into();

        let mut stats = ScrubAccumulator::default();
        let clean = scrub_trajectory_with(&raw, &mut stats, &mut |text| {
            scrub::scrub_text(text, &vault)
        });

        assert!(stats.redactions > 0);
        assert_eq!(clean.turns[0].tool_calls.len(), 1);
        assert_eq!(clean.turns[0].tool_calls[0].id, "c1");
        assert_eq!(clean.turns[0].tool_results.len(), 1);
        assert_eq!(clean.turns[0].tool_results[0].call_id, "c1");

        let serialized = serde_json::to_string(&clean).unwrap();
        assert!(scrub::assert_clean(&serialized, &vault).is_ok());
        assert!(!serialized.contains("autofill_password"));
        assert!(!serialized.contains("example.com-password"));
        assert!(!serialized.contains("my-vault-pass-999"));
        assert!(!serialized.contains("tok_123"));
        assert!(!serialized.contains("sk-proj123456"));
        assert!(!serialized.contains("Connor"));
    }

    #[test]
    fn formats_all_three_sft_jsonl_variants() {
        let mut stats = ScrubAccumulator::default();
        let clean = scrub_trajectory_with(&sample_trajectory(), &mut stats, &mut |text| {
            scrub::scrub_text(text, &[])
        });

        let openai = format_sft_record("openai_chat", &clean).expect("openai_chat");
        let msgs = openai["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[1]["role"], "user");
        assert_eq!(msgs[2]["role"], "assistant");
        assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "click");
        assert!(msgs[2]["tool_calls"][0]["function"]["arguments"].is_string());
        assert_eq!(msgs[3]["role"], "tool");
        assert_eq!(msgs[3]["tool_call_id"], "c1");

        let anthropic =
            format_sft_record("anthropic_messages", &clean).expect("anthropic_messages");
        assert!(anthropic["system"].is_string());
        let amsgs = anthropic["messages"].as_array().unwrap();
        assert_eq!(amsgs[0]["role"], "user");
        assert_eq!(amsgs[1]["role"], "assistant");
        assert_eq!(amsgs[1]["content"][1]["type"], "tool_use");
        assert_eq!(amsgs[2]["role"], "user");
        assert_eq!(amsgs[2]["content"][0]["type"], "tool_result");

        let sharegpt = format_sft_record("unsloth_sharegpt", &clean).expect("unsloth_sharegpt");
        let convs = sharegpt["conversations"].as_array().unwrap();
        assert_eq!(convs[0]["from"], "system");
        assert_eq!(convs[1]["from"], "human");
        assert_eq!(convs[2]["from"], "gpt");
        assert!(convs[2]["value"].as_str().unwrap().contains("<tool_calls>"));
        assert_eq!(convs[3]["from"], "observation");

        assert!(format_sft_record("unknown_fmt", &clean).is_err());
    }

    #[test]
    fn formats_dpo_preference_pair() {
        let pair = PreferencePair {
            id: "dpo1".into(),
            run_id: 7,
            turn_id: 3,
            reason: "thumbs_down".into(),
            url: "https://example.com/cart".into(),
            prompt_summary: "Checkout".into(),
            chosen_text: "Click Checkout button".into(),
            rejected_text: "Click Cancel".into(),
            note: "Do not cancel".into(),
            created: 500,
            chosen_calls: vec![ToolCallRecord {
                id: "c2".into(),
                name: "click".into(),
                arguments: json!({ "ref": 5 }),
            }],
            rejected_calls: vec![],
        };
        let formatted = format_dpo_record(&pair);
        assert!(
            formatted["prompt"]
                .as_str()
                .unwrap()
                .contains("https://example.com/cart")
        );
        assert!(
            formatted["chosen"]
                .as_str()
                .unwrap()
                .contains("Click Checkout button")
        );
        assert!(
            formatted["chosen"]
                .as_str()
                .unwrap()
                .contains("<tool_calls>")
        );
        assert_eq!(formatted["rejected"], "Click Cancel");
        assert_eq!(formatted["metadata"]["runId"], 7);
    }

    #[test]
    fn deterministic_ninety_ten_split() {
        let items: Vec<CuratedTrajectory> = (1..=20)
            .rev()
            .map(|id| CuratedTrajectory {
                run_id: id,
                ..CuratedTrajectory::default()
            })
            .collect();
        let (train_a, val_a) = split_train_val(&items);
        let (train_b, val_b) = split_train_val(&items);
        assert_eq!(train_a, train_b);
        assert_eq!(val_a, val_b);
        assert_eq!(train_a.len(), 18);
        assert_eq!(val_a.len(), 2);

        let single = vec![CuratedTrajectory {
            run_id: 1,
            ..CuratedTrajectory::default()
        }];
        let (t1, v1) = split_train_val(&single);
        assert_eq!(t1.len(), 1);
        assert!(v1.is_empty());
    }
}
