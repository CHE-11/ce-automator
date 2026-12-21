//! Evaluation suites and benchmark runs across models and providers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter};

use crate::ai::{self, ModelTarget};
use crate::automation::assert::{self, AssertionSpec, EvalContext};
use crate::automation::{clip, now_ms};
use crate::{files, paths, settings, tabs};

use super::run_loop;
use super::runs::{self, AgentAccess, StartOptions};

pub const FILE: &str = "agent-evals.json";
const MAX_RUNS_STORED: usize = 50;
const CELL_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EvalCase {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub start_url: String,
    pub source_run_id: Option<u32>,
    pub access: Option<AgentAccess>,
    pub max_steps: u32,
    pub checks: Vec<AssertionSpec>,
    pub judge_rubric: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EvalSuite {
    pub id: String,
    pub name: String,
    pub description: String,
    pub cases: Vec<EvalCase>,
    pub created: u64,
    pub updated: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EvalCellResult {
    pub case_id: String,
    pub target: ModelTarget,
    pub run_id: Option<u32>,
    pub status: String,
    pub deterministic_pass: bool,
    pub judge_score: Option<u32>,
    pub judge_rationale: String,
    pub actions: u32,
    pub latency_ms: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost_usd: f64,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EvalRun {
    pub id: String,
    pub suite_id: String,
    pub targets: Vec<ModelTarget>,
    pub status: String,
    pub started: u64,
    pub finished: u64,
    pub results: Vec<EvalCellResult>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct EvalStore {
    suites: Vec<EvalSuite>,
    runs: Vec<EvalRun>,
}

#[derive(Default)]
struct ActiveEval {
    stop: Arc<AtomicBool>,
    active_agent_run: Option<u32>,
}

static STORE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static ACTIVE: OnceLock<Mutex<HashMap<String, Arc<Mutex<ActiveEval>>>>> = OnceLock::new();

fn store_lock() -> &'static Mutex<()> {
    STORE_LOCK.get_or_init(|| Mutex::new(()))
}

fn active_map() -> &'static Mutex<HashMap<String, Arc<Mutex<ActiveEval>>>> {
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn new_id(prefix: &str) -> String {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

fn load_store(app: &AppHandle) -> EvalStore {
    files::read_json(&paths::data_file(app, FILE))
}

fn write_store(app: &AppHandle, store: &EvalStore) -> Result<(), String> {
    files::write_json(&paths::data_file(app, FILE), store)
}

fn mutate_store<T>(
    app: &AppHandle,
    change: impl FnOnce(&mut EvalStore) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = store_lock().lock().expect("eval store lock");
    let mut store = load_store(app);
    let out = change(&mut store)?;
    if store.runs.len() > MAX_RUNS_STORED {
        let excess = store.runs.len() - MAX_RUNS_STORED;
        store.runs.drain(0..excess);
    }
    write_store(app, &store)?;
    Ok(out)
}

/// Locks an evaluation run to read-only inspection so benchmarks cannot alter accounts, files,
/// passwords, scripts, desktop state or spawn helpers.
pub fn eval_sandbox_access(base: Option<AgentAccess>) -> AgentAccess {
    let mut access = base.unwrap_or_default().normalize();
    access.read_only = true;
    access.scripts = false;
    access.desktop = false;
    access.password_autofill = false;
    access.files = false;
    access.helpers = false;
    access
}

pub fn list_suites(app: &AppHandle) -> Vec<EvalSuite> {
    let _guard = store_lock().lock().expect("eval store lock");
    load_store(app).suites
}

pub fn save_suite(app: &AppHandle, mut suite: EvalSuite) -> Result<EvalSuite, String> {
    let now = now_ms();
    if suite.id.trim().is_empty() {
        suite.id = new_id("suite");
    }
    if suite.name.trim().is_empty() {
        suite.name = "Untitled suite".into();
    } else {
        suite.name = clip(suite.name.trim(), 120);
    }
    suite.description = clip(suite.description.trim(), 500);
    if suite.created == 0 {
        suite.created = now;
    }
    suite.updated = now;
    for case in &mut suite.cases {
        if case.id.trim().is_empty() {
            case.id = new_id("case");
        }
        if case.max_steps == 0 {
            case.max_steps = 20;
        }
        case.access = Some(eval_sandbox_access(case.access.clone()));
    }
    let saved = suite.clone();
    mutate_store(app, |store| {
        if let Some(existing) = store.suites.iter_mut().find(|item| item.id == suite.id) {
            *existing = suite;
        } else {
            store.suites.push(suite);
        }
        Ok(())
    })?;
    Ok(saved)
}

pub fn delete_suite(app: &AppHandle, id: &str) -> Result<bool, String> {
    let id = id.trim();
    if id.is_empty() {
        return Ok(false);
    }
    mutate_store(app, |store| {
        let before = store.suites.len();
        store.suites.retain(|suite| suite.id != id);
        Ok(store.suites.len() != before)
    })
}

pub fn promote_run_to_case(
    app: &AppHandle,
    run_id: u32,
    suite_id: &str,
) -> Result<EvalSuite, String> {
    let run = runs::run_detail(run_id).ok_or("That run was removed.")?;
    let case_name = clip(
        run.goal
            .lines()
            .next()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .unwrap_or("Eval case"),
        80,
    );
    let case = EvalCase {
        id: new_id("case"),
        name: case_name,
        goal: run.goal,
        start_url: run.start_url,
        source_run_id: Some(run_id),
        access: Some(eval_sandbox_access(Some(run.access))),
        max_steps: if run.max_steps > 0 { run.max_steps } else { 20 },
        checks: run.assertions,
        judge_rubric: String::new(),
    };
    let target_suite = suite_id.trim();
    let now = now_ms();
    mutate_store(app, |store| {
        if target_suite.is_empty() {
            let suite = EvalSuite {
                id: new_id("suite"),
                name: "Saved cases".into(),
                description: String::new(),
                cases: vec![case],
                created: now,
                updated: now,
            };
            store.suites.push(suite.clone());
            return Ok(suite);
        }
        let Some(suite) = store.suites.iter_mut().find(|s| s.id == target_suite) else {
            return Err("Eval suite not found.".into());
        };
        suite.cases.push(case);
        suite.updated = now;
        Ok(suite.clone())
    })
}

pub fn list_eval_runs(app: &AppHandle, suite_id: Option<&str>) -> Vec<EvalRun> {
    let _guard = store_lock().lock().expect("eval store lock");
    let filter = suite_id.map(str::trim).filter(|id| !id.is_empty());
    let mut runs: Vec<EvalRun> = load_store(app)
        .runs
        .into_iter()
        .filter(|run| filter.is_none_or(|id| run.suite_id == id))
        .collect();
    runs.reverse();
    runs
}

pub fn start_eval_run(
    app: &AppHandle,
    suite_id: &str,
    targets: Vec<ModelTarget>,
) -> Result<EvalRun, String> {
    let suite = {
        let _guard = store_lock().lock().expect("eval store lock");
        load_store(app)
            .suites
            .into_iter()
            .find(|item| item.id == suite_id.trim())
            .ok_or("Eval suite not found.")?
    };
    if suite.cases.is_empty() {
        return Err("Add at least one case to the eval suite first.".into());
    }
    if targets.is_empty() {
        return Err("Pick at least one model target to evaluate.".into());
    }
    let eval_run = EvalRun {
        id: new_id("eval"),
        suite_id: suite.id.clone(),
        targets: targets.clone(),
        status: "running".into(),
        started: now_ms(),
        finished: 0,
        results: Vec::new(),
    };
    mutate_store(app, |store| {
        store.runs.push(eval_run.clone());
        Ok(())
    })?;
    let active = Arc::new(Mutex::new(ActiveEval::default()));
    active_map()
        .lock()
        .expect("eval active lock")
        .insert(eval_run.id.clone(), active.clone());
    let _ = app.emit("agent-eval-changed", &eval_run);

    let app_handle = app.clone();
    let run_id = eval_run.id.clone();
    thread::spawn(move || {
        execute_eval_run(&app_handle, &run_id, suite, targets, active);
    });
    Ok(eval_run)
}

pub fn stop_eval_run(app: &AppHandle, eval_run_id: &str) -> Result<(), String> {
    let entry = active_map()
        .lock()
        .expect("eval active lock")
        .get(eval_run_id.trim())
        .cloned();
    if let Some(active) = entry {
        let agent_id = {
            let state = active.lock().expect("eval state lock");
            state.stop.store(true, Ordering::Relaxed);
            state.active_agent_run
        };
        if let Some(id) = agent_id {
            runs::stop(app, id);
        }
        return Ok(());
    }
    let updated = mutate_store(app, |store| {
        if let Some(run) = store.runs.iter_mut().find(|r| r.id == eval_run_id.trim())
            && run.status == "running"
        {
            run.status = "stopped".into();
            run.finished = now_ms();
            return Ok(Some(run.clone()));
        }
        Ok(None)
    })?;
    if let Some(run) = updated {
        let _ = app.emit("agent-eval-changed", &run);
    }
    Ok(())
}

fn execute_eval_run(
    app: &AppHandle,
    eval_run_id: &str,
    suite: EvalSuite,
    targets: Vec<ModelTarget>,
    active: Arc<Mutex<ActiveEval>>,
) {
    let stop_flag = active.lock().expect("eval state lock").stop.clone();
    let mut results = Vec::new();
    let mut stopped = false;

    'outer: for case in &suite.cases {
        for target in &targets {
            if stop_flag.load(Ordering::Relaxed) {
                stopped = true;
                break 'outer;
            }
            let cell = run_eval_cell(app, case, target, &active, &stop_flag);
            results.push(cell);
            let _ = mutate_store(app, |store| {
                if let Some(existing) = store.runs.iter_mut().find(|r| r.id == eval_run_id) {
                    existing.results = results.clone();
                    let _ = app.emit("agent-eval-changed", &*existing);
                }
                Ok(())
            });
            if stop_flag.load(Ordering::Relaxed) {
                stopped = true;
                break 'outer;
            }
        }
    }

    active_map()
        .lock()
        .expect("eval active lock")
        .remove(eval_run_id);

    let finished_at = now_ms();
    let final_status = if stopped { "stopped" } else { "done" };
    let _ = mutate_store(app, |store| {
        if let Some(existing) = store.runs.iter_mut().find(|r| r.id == eval_run_id) {
            existing.results = results;
            existing.status = final_status.into();
            existing.finished = finished_at;
            let _ = app.emit("agent-eval-changed", &*existing);
        }
        Ok(())
    });
}

fn run_eval_cell(
    app: &AppHandle,
    case: &EvalCase,
    target: &ModelTarget,
    active: &Arc<Mutex<ActiveEval>>,
    stop_flag: &AtomicBool,
) -> EvalCellResult {
    let started = Instant::now();
    let mut cell = EvalCellResult {
        case_id: case.id.clone(),
        target: target.clone(),
        ..EvalCellResult::default()
    };

    let start_url = case.start_url.trim();
    let url = if start_url.is_empty() {
        None
    } else {
        Some(start_url.to_string())
    };
    let window = tabs::focused_window(app);
    let tab = match tabs::create_tab_on(app, &window, url, true, None) {
        Ok(tab) => tab,
        Err(error) => {
            cell.status = "failed".into();
            cell.error = error;
            cell.latency_ms = started.elapsed().as_millis() as u64;
            return cell;
        }
    };

    let options = StartOptions {
        provider: target.provider.trim().to_string(),
        model: target.model.trim().to_string(),
        thinking: target.thinking.trim().to_string(),
        autonomy: "ask".into(),
        background: true,
        access: Some(eval_sandbox_access(case.access.clone())),
        max_steps: if case.max_steps > 0 {
            Some(case.max_steps)
        } else {
            None
        },
        hard_stop: true,
        assertions: case.checks.clone(),
        ..StartOptions::default()
    };

    let run_id = match runs::start_with(app, tab, &case.goal, options) {
        Ok(id) => id,
        Err(error) => {
            let _ = tabs::close_tab(app, tab);
            cell.status = "failed".into();
            cell.error = error;
            cell.latency_ms = started.elapsed().as_millis() as u64;
            return cell;
        }
    };

    cell.run_id = Some(run_id);
    active.lock().expect("eval state lock").active_agent_run = Some(run_id);

    let finished = runs::wait_for_finish(app, run_id, stop_flag, CELL_TIMEOUT);
    active.lock().expect("eval state lock").active_agent_run = None;
    cell.latency_ms = started.elapsed().as_millis() as u64;

    if let Some(run) = finished {
        cell.status = run.status.clone();
        cell.actions = run.actions;
        cell.tokens_in = run.tokens_in;
        cell.tokens_out = run.tokens_out;
        let current = settings::get(app);
        let effective = ai::settings_with_target(&current, target);
        let model = ai::model_of(&effective, &run.model);
        cell.cost_usd =
            run_loop::estimate_cost_usd(&effective, &model, run.tokens_in, run.tokens_out);
        if run.status != "done" && !run.result.is_empty() {
            cell.error = run.result.clone();
        }
        let rows = runs::latest_dataset_rows(app, &run.steps);
        let checks = if case.checks.is_empty() {
            Vec::new()
        } else {
            let ctx = EvalContext {
                app,
                tab,
                output: &run.result,
                rows: &rows,
            };
            assert::evaluate_all(&ctx, &case.checks)
        };
        cell.deterministic_pass = if case.checks.is_empty() {
            run.status == "done"
        } else {
            run.status == "done" && assert::all_hard_passed(&checks)
        };
        if !case.judge_rubric.trim().is_empty() && !stop_flag.load(Ordering::Relaxed) {
            let (score, rationale) = judge_cell(app, case, &run.status, &run.result, &checks);
            cell.judge_score = score;
            cell.judge_rationale = rationale;
        }
    } else {
        cell.status = "failed".into();
        cell.error = "Eval run vanished before finishing.".into();
    }

    let _ = tabs::close_tab(app, tab);
    cell
}

fn judge_cell(
    app: &AppHandle,
    case: &EvalCase,
    status: &str,
    result: &str,
    checks: &[assert::AssertionResult],
) -> (Option<u32>, String) {
    let check_summary = if checks.is_empty() {
        "none".to_string()
    } else {
        checks
            .iter()
            .map(|c| {
                format!(
                    "- {}: {} ({})",
                    c.label,
                    if c.passed { "PASS" } else { "FAIL" },
                    c.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let system = "You are grading an automated browser agent evaluation. Reply ONLY with a JSON object: {\"score\": <integer 1 to 5>, \"rationale\": \"<brief explanation>\"}.";
    let user = format!(
        "Goal:\n{}\n\nRubric:\n{}\n\nRun status: {status}\nDeterministic checks:\n{check_summary}\n\nAgent answer:\n{}",
        clip(&case.goal, 800),
        clip(&case.judge_rubric, 800),
        clip(result, 2000),
    );
    let current = settings::get(app);
    match ai::complete(
        app,
        &current,
        "",
        system,
        &user,
        true,
        Duration::from_secs(30),
    ) {
        Ok(raw) => parse_judge_reply(&raw),
        Err(error) => (None, format!("Judge unavailable: {}", clip(&error, 200))),
    }
}

fn parse_judge_reply(raw: &str) -> (Option<u32>, String) {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return (None, clip(raw, 300));
    };
    let score = value
        .get("score")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|n| n.round() as u64)))
        .map(|s| s.clamp(1, 5) as u32);
    let rationale = value
        .get("rationale")
        .and_then(|v| v.as_str())
        .map(|s| clip(s.trim(), 400))
        .unwrap_or_default();
    (score, rationale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_sandbox_access_locks_down_write_and_privileged_tools() {
        let default_sandbox = eval_sandbox_access(None);
        assert!(default_sandbox.read_only);
        assert!(!default_sandbox.scripts);
        assert!(!default_sandbox.desktop);
        assert!(!default_sandbox.password_autofill);
        assert!(!default_sandbox.files);
        assert!(!default_sandbox.helpers);

        let permissive = AgentAccess {
            sites: "site".into(),
            site: "example.com".into(),
            scripts: true,
            desktop: true,
            password_autofill: true,
            files: true,
            helpers: true,
            read_only: false,
            ..AgentAccess::default()
        };
        let locked = eval_sandbox_access(Some(permissive));
        assert_eq!(locked.sites, "site");
        assert_eq!(locked.site, "example.com");
        assert!(locked.read_only);
        assert!(!locked.scripts);
        assert!(!locked.desktop);
        assert!(!locked.password_autofill);
        assert!(!locked.files);
        assert!(!locked.helpers);
    }

    #[test]
    fn eval_suite_and_run_roundtrip_serde() {
        let suite = EvalSuite {
            id: "suite-1".into(),
            name: "Smoke".into(),
            description: "Check titles".into(),
            cases: vec![EvalCase {
                id: "case-1".into(),
                name: "Example".into(),
                goal: "Read title".into(),
                start_url: "https://example.com".into(),
                source_run_id: Some(42),
                access: Some(eval_sandbox_access(None)),
                max_steps: 10,
                checks: vec![AssertionSpec {
                    id: "a-1".into(),
                    kind: "textPresent".into(),
                    text: "Example Domain".into(),
                    ..AssertionSpec::default()
                }],
                judge_rubric: "Accurate".into(),
            }],
            created: 100,
            updated: 200,
        };
        let json = serde_json::to_string(&suite).expect("serialize suite");
        let parsed: EvalSuite = serde_json::from_str(&json).expect("deserialize suite");
        assert_eq!(parsed, suite);

        let eval_run = EvalRun {
            id: "eval-1".into(),
            suite_id: "suite-1".into(),
            targets: vec![ModelTarget {
                provider: "openai".into(),
                model: "gpt-4o-mini".into(),
                thinking: String::new(),
            }],
            status: "done".into(),
            started: 10,
            finished: 20,
            results: vec![EvalCellResult {
                case_id: "case-1".into(),
                target: ModelTarget {
                    provider: "openai".into(),
                    model: "gpt-4o-mini".into(),
                    thinking: String::new(),
                },
                run_id: Some(99),
                status: "done".into(),
                deterministic_pass: true,
                judge_score: Some(5),
                judge_rationale: "Correct".into(),
                actions: 2,
                latency_ms: 1500,
                tokens_in: 500,
                tokens_out: 100,
                cost_usd: 0.001,
                error: String::new(),
            }],
        };
        let run_json = serde_json::to_string(&eval_run).expect("serialize eval run");
        let run_parsed: EvalRun = serde_json::from_str(&run_json).expect("deserialize eval run");
        assert_eq!(run_parsed, eval_run);
    }
}
