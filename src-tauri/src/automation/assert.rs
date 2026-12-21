//! Post-run and step-level assertions for agent runs and deterministic flow replays.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::AppHandle;

use crate::{ai, settings, tabs};

use super::driver::{self, WaitQuery};
use super::flows::FlowTarget;
use super::{clip, extract, now_ms, scheduler, scrub};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AssertionSpec {
    pub id: String,
    pub label: String,
    /// `"urlMatch" | "textPresent" | "textAbsent" | "selectorCount" | "elementState" | "datasetSchema" | "outputJsonSchema" | "aiCheck"`
    pub kind: String,
    pub soft: bool,
    /// `"" | "fail" | "retry"`
    pub on_fail: String,
    pub pattern: String,
    pub mode: String,
    pub text: String,
    pub selector: String,
    pub min: Option<u32>,
    pub max: Option<u32>,
    pub target: Option<FlowTarget>,
    pub attr: String,
    pub expected: String,
    pub timeout_secs: f64,
    pub min_rows: u32,
    pub max_rows: Option<u32>,
    pub required_columns: Vec<String>,
    pub non_empty_columns: Vec<String>,
    pub required_keys: Vec<String>,
    pub condition: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AssertionResult {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub passed: bool,
    pub soft: bool,
    pub detail: String,
    pub actual: String,
    pub evaluated_at: u64,
}

pub struct EvalContext<'a> {
    pub app: &'a AppHandle,
    pub tab: u32,
    pub output: &'a str,
    pub rows: &'a [Map<String, Value>],
}

fn first_non_empty<'a>(candidates: &[&'a str]) -> &'a str {
    candidates
        .iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or("")
}

pub fn default_label(spec: &AssertionSpec) -> String {
    if !spec.label.trim().is_empty() {
        return spec.label.trim().to_string();
    }
    match spec.kind.as_str() {
        "urlMatch" => format!(
            "URL matches {}",
            clip(
                first_non_empty(&[&spec.pattern, &spec.expected, &spec.text]),
                60
            )
        ),
        "textPresent" => format!(
            "Page shows \"{}\"",
            clip(
                first_non_empty(&[&spec.text, &spec.expected, &spec.pattern]),
                60
            )
        ),
        "textAbsent" => format!(
            "Page hides \"{}\"",
            clip(
                first_non_empty(&[&spec.text, &spec.expected, &spec.pattern]),
                60
            )
        ),
        "selectorCount" => format!("Selector {} count", clip(&spec.selector, 50)),
        "elementState" => format!(
            "Element {} {}",
            if spec.attr.trim().is_empty() {
                "text"
            } else {
                spec.attr.trim()
            },
            clip(&spec.expected, 40)
        ),
        "datasetSchema" => "Dataset schema check".to_string(),
        "outputJsonSchema" => "Output JSON schema check".to_string(),
        "aiCheck" => format!(
            "AI check: {}",
            clip(first_non_empty(&[&spec.condition, &spec.text]), 60)
        ),
        other => format!("Assertion ({other})"),
    }
}

/// Evaluates all assertions in `specs` against `ctx`.
pub fn evaluate_all(ctx: &EvalContext, specs: &[AssertionSpec]) -> Vec<AssertionResult> {
    specs.iter().map(|spec| evaluate_one(ctx, spec)).collect()
}

/// Returns true when every hard (non-soft) assertion passed.
pub fn all_hard_passed(results: &[AssertionResult]) -> bool {
    results.iter().all(|result| result.passed || result.soft)
}

/// Evaluates a single assertion against `ctx`.
pub fn evaluate_one(ctx: &EvalContext, spec: &AssertionSpec) -> AssertionResult {
    let (passed, detail, actual) = match spec.kind.as_str() {
        "urlMatch" => eval_url_match(ctx, spec),
        "textPresent" => eval_text_presence(ctx, spec, true),
        "textAbsent" => eval_text_presence(ctx, spec, false),
        "selectorCount" => eval_selector_count(ctx, spec),
        "elementState" => eval_element_state(ctx, spec),
        "datasetSchema" => check_dataset_schema(ctx.rows, spec),
        "outputJsonSchema" => check_output_json_schema(ctx.output, spec),
        "aiCheck" => eval_ai_check(ctx, spec),
        other => (
            false,
            format!("Unknown assertion kind \"{other}\"."),
            String::new(),
        ),
    };

    AssertionResult {
        id: spec.id.clone(),
        label: default_label(spec),
        kind: spec.kind.clone(),
        passed,
        soft: spec.soft,
        detail,
        actual,
        evaluated_at: now_ms(),
    }
}

/// Pure URL matcher supporting `"exact"`, `"contains"`, and `"wildcard"` (default).
pub fn url_matches(actual: &str, pattern: &str, mode: &str) -> bool {
    let pat = pattern.trim();
    let url = actual.trim();
    if pat.is_empty() {
        return false;
    }
    match mode.trim() {
        "exact" => url == pat,
        "contains" => url.to_ascii_lowercase().contains(&pat.to_ascii_lowercase()),
        _ => scheduler::wildcard(pat, url),
    }
}

fn eval_url_match(ctx: &EvalContext, spec: &AssertionSpec) -> (bool, String, String) {
    let pattern = first_non_empty(&[&spec.pattern, &spec.expected, &spec.text]);
    if pattern.is_empty() {
        return (false, "No URL pattern specified.".into(), String::new());
    }
    let timeout = if spec.timeout_secs > 0.0 {
        Duration::from_secs_f64(spec.timeout_secs.min(120.0))
    } else {
        Duration::from_millis(0)
    };
    let start = Instant::now();
    loop {
        let Some(info) = tabs::tab_info(ctx.app, ctx.tab) else {
            return (false, "Tab is closed.".into(), String::new());
        };
        if url_matches(&info.url, pattern, &spec.mode) {
            return (
                true,
                format!("URL matched \"{}\".", clip(pattern, 80)),
                info.url,
            );
        }
        if start.elapsed() >= timeout {
            return (
                false,
                format!(
                    "URL \"{}\" did not match \"{}\".",
                    clip(&info.url, 120),
                    clip(pattern, 80)
                ),
                info.url,
            );
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn eval_text_presence(
    ctx: &EvalContext,
    spec: &AssertionSpec,
    expect_present: bool,
) -> (bool, String, String) {
    let text = first_non_empty(&[&spec.text, &spec.expected, &spec.pattern]).to_string();
    if text.is_empty() {
        return (
            false,
            "No text specified for assertion.".into(),
            String::new(),
        );
    }
    let timeout = if spec.timeout_secs > 0.0 {
        Duration::from_secs_f64(spec.timeout_secs.min(120.0))
    } else {
        Duration::from_millis(0)
    };
    let query = if expect_present {
        WaitQuery {
            text: text.clone(),
            ..WaitQuery::default()
        }
    } else {
        WaitQuery {
            gone: text.clone(),
            ..WaitQuery::default()
        }
    };
    match driver::wait_for(ctx.app, ctx.tab, &query, timeout) {
        Ok(true) => {
            let detail = if expect_present {
                format!("Found \"{}\" on the page.", clip(&text, 80))
            } else {
                format!("Confirmed \"{}\" is absent.", clip(&text, 80))
            };
            (true, detail, String::new())
        }
        Ok(false) => {
            let snippet = driver::text(ctx.app, ctx.tab, 300, false).unwrap_or_default();
            let detail = if expect_present {
                format!("Page does not contain \"{}\".", clip(&text, 80))
            } else {
                format!("Page still contains \"{}\".", clip(&text, 80))
            };
            (false, detail, clip(&snippet, 240))
        }
        Err(error) => (false, error, String::new()),
    }
}

fn eval_selector_count(ctx: &EvalContext, spec: &AssertionSpec) -> (bool, String, String) {
    let selector = first_non_empty(&[&spec.selector, &spec.pattern]);
    if selector.is_empty() {
        return (false, "No CSS selector specified.".into(), String::new());
    }
    let min = spec.min.unwrap_or(if spec.max.is_some() { 0 } else { 1 });
    let max = spec.max;
    let timeout = if spec.timeout_secs > 0.0 {
        Duration::from_secs_f64(spec.timeout_secs.min(120.0))
    } else {
        Duration::from_millis(0)
    };
    let start = Instant::now();
    loop {
        match driver::assert_dom(ctx.app, ctx.tab, selector) {
            Ok(count) => {
                let passed = count >= min && max.is_none_or(|m| count <= m);
                if passed || start.elapsed() >= timeout {
                    let range = match max {
                        Some(m) => format!("{min}..={m}"),
                        None => format!(">= {min}"),
                    };
                    let detail = if passed {
                        format!("Matched {count} visible element(s) for `{selector}` ({range}).")
                    } else {
                        format!(
                            "Matched {count} visible element(s) for `{selector}`, expected {range}."
                        )
                    };
                    return (passed, detail, count.to_string());
                }
            }
            Err(error) => {
                if start.elapsed() >= timeout {
                    return (false, error, String::new());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn match_state_value(actual: &str, expected: &str, mode: &str, attr: &str) -> bool {
    let actual_trim = actual.trim();
    let expected_trim = expected.trim();
    match mode.trim() {
        "exact" => actual_trim == expected_trim,
        "contains" => actual
            .to_ascii_lowercase()
            .contains(&expected.to_ascii_lowercase()),
        "wildcard" => scheduler::wildcard(expected_trim, actual_trim),
        "notEmpty" => !actual_trim.is_empty(),
        _ => {
            if expected_trim.is_empty() {
                if matches!(
                    attr.trim().to_ascii_lowercase().as_str(),
                    "visible" | "checked" | "disabled" | "selected" | "exists"
                ) {
                    actual_trim == "true"
                } else {
                    !actual_trim.is_empty()
                }
            } else {
                actual_trim == expected_trim
            }
        }
    }
}

fn eval_element_state(ctx: &EvalContext, spec: &AssertionSpec) -> (bool, String, String) {
    let target = match &spec.target {
        Some(target) => target.clone(),
        None if !spec.selector.trim().is_empty() => FlowTarget {
            css: spec.selector.trim().to_string(),
            ..FlowTarget::default()
        },
        None => {
            return (
                false,
                "No target or selector specified for elementState.".into(),
                String::new(),
            );
        }
    };
    let target_value = match serde_json::to_value(&target) {
        Ok(value) => value,
        Err(error) => return (false, error.to_string(), String::new()),
    };
    let attr = if spec.attr.trim().is_empty() {
        "text"
    } else {
        spec.attr.trim()
    };
    let timeout = if spec.timeout_secs > 0.0 {
        Duration::from_secs_f64(spec.timeout_secs.min(120.0))
    } else {
        Duration::from_millis(0)
    };
    let start = Instant::now();
    loop {
        let located = match driver::locate(ctx.app, ctx.tab, &target_value) {
            Ok(found) => found,
            Err(error) => {
                if start.elapsed() >= timeout {
                    return (false, error, String::new());
                }
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        let Some((elem, _by)) = located else {
            if matches!(attr.to_ascii_lowercase().as_str(), "exists" | "visible")
                && spec.expected.trim().eq_ignore_ascii_case("false")
            {
                return (
                    true,
                    format!("Element is absent ({attr}=false)."),
                    "false".into(),
                );
            }
            if start.elapsed() >= timeout {
                return (
                    false,
                    "Target element was not found on the page.".into(),
                    "missing".into(),
                );
            }
            std::thread::sleep(Duration::from_millis(250));
            continue;
        };

        let actual = if attr.eq_ignore_ascii_case("exists") {
            "true".to_string()
        } else {
            match driver::element_attr(ctx.app, ctx.tab, elem, attr) {
                Ok(value) => value,
                Err(error) => {
                    if start.elapsed() >= timeout {
                        return (false, error, String::new());
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
            }
        };
        let passed = match_state_value(&actual, &spec.expected, &spec.mode, attr);
        if passed || start.elapsed() >= timeout {
            let detail = if passed {
                format!("Element {attr} matched \"{}\".", clip(&actual, 80))
            } else {
                format!(
                    "Element {attr} was \"{}\", expected \"{}\".",
                    clip(&actual, 80),
                    clip(&spec.expected, 80)
                )
            };
            return (passed, detail, clip(&actual, 240));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn value_is_blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        Some(Value::Object(map)) => map.is_empty(),
        Some(Value::Bool(_)) | Some(Value::Number(_)) => false,
    }
}

/// Pure validator for extracted dataset rows (`min_rows`, `max_rows`, `required_columns`, `non_empty_columns`).
pub fn check_dataset_schema(
    rows: &[Map<String, Value>],
    spec: &AssertionSpec,
) -> (bool, String, String) {
    let count = rows.len();
    let actual_summary = format!("{count} row(s)");

    if count < spec.min_rows as usize {
        return (
            false,
            format!("Expected at least {} row(s), found {count}.", spec.min_rows),
            actual_summary,
        );
    }
    if let Some(max_rows) = spec.max_rows
        && count > max_rows as usize
    {
        return (
            false,
            format!("Expected at most {max_rows} row(s), found {count}."),
            actual_summary,
        );
    }

    let mut present_columns: HashSet<&str> = HashSet::new();
    for row in rows {
        for key in row.keys() {
            present_columns.insert(key.as_str());
        }
    }

    let missing_cols: Vec<String> = spec
        .required_columns
        .iter()
        .map(|col| col.trim())
        .filter(|col| !col.is_empty() && !present_columns.contains(col))
        .map(String::from)
        .collect();
    if !missing_cols.is_empty() {
        return (
            false,
            format!("Missing required column(s): {}.", missing_cols.join(", ")),
            present_columns.into_iter().collect::<Vec<_>>().join(", "),
        );
    }

    let non_empty_cols: Vec<&str> = spec
        .non_empty_columns
        .iter()
        .map(|col| col.trim())
        .filter(|col| !col.is_empty())
        .collect();
    if !non_empty_cols.is_empty() {
        if rows.is_empty() {
            return (
                false,
                format!(
                    "No rows to satisfy non-empty column(s): {}.",
                    non_empty_cols.join(", ")
                ),
                actual_summary,
            );
        }
        for (idx, row) in rows.iter().enumerate() {
            for col in &non_empty_cols {
                if value_is_blank(row.get(*col)) {
                    return (
                        false,
                        format!("Row {} has empty value for column \"{col}\".", idx + 1),
                        actual_summary,
                    );
                }
            }
        }
    }

    (
        true,
        format!("Dataset schema valid ({count} row(s))."),
        actual_summary,
    )
}

/// Pure validator for JSON output (`required_keys` checked on a JSON object).
pub fn check_output_json_schema(output: &str, spec: &AssertionSpec) -> (bool, String, String) {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return (
            false,
            "Output is empty; expected JSON.".into(),
            String::new(),
        );
    }
    let block = extract::json_block(trimmed);
    let Ok(parsed) = serde_json::from_str::<Value>(block) else {
        return (
            false,
            "Output does not contain valid JSON.".into(),
            clip(trimmed, 160),
        );
    };

    let required: Vec<&str> = spec
        .required_keys
        .iter()
        .map(|key| key.trim())
        .filter(|key| !key.is_empty())
        .collect();
    if required.is_empty() {
        return (true, "Output is valid JSON.".into(), clip(block, 160));
    }

    let Some(obj) = parsed.as_object() else {
        let kind = match parsed {
            Value::Array(_) => "array",
            Value::String(_) => "string",
            Value::Number(_) => "number",
            Value::Bool(_) => "boolean",
            Value::Null => "null",
            Value::Object(_) => "object",
        };
        return (
            false,
            format!(
                "Expected a JSON object with keys [{}], got {kind}.",
                required.join(", ")
            ),
            clip(block, 160),
        );
    };

    let missing: Vec<&str> = required
        .into_iter()
        .filter(|key| !obj.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return (
            false,
            format!(
                "JSON output missing required key(s): {}.",
                missing.join(", ")
            ),
            clip(block, 160),
        );
    }

    (
        true,
        "Output JSON matches required keys.".into(),
        clip(block, 160),
    )
}

fn eval_ai_check(ctx: &EvalContext, spec: &AssertionSpec) -> (bool, String, String) {
    let condition = first_non_empty(&[&spec.condition, &spec.text, &spec.label]);
    if condition.is_empty() {
        return (
            false,
            "No condition specified for aiCheck.".into(),
            String::new(),
        );
    }
    let current = settings::get(ctx.app);
    if !ai::available(ctx.app, &current) {
        return (
            false,
            "AI provider is not configured for aiCheck.".into(),
            String::new(),
        );
    }
    let url = tabs::tab_info(ctx.app, ctx.tab)
        .map(|info| info.url)
        .unwrap_or_default();
    let page_text = driver::text(ctx.app, ctx.tab, 6000, false).unwrap_or_default();
    let rows_preview = if ctx.rows.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&ctx.rows.iter().take(10).collect::<Vec<_>>()).unwrap_or_default()
    };

    let raw_prompt = format!(
        "Condition to verify:\n{condition}\n\nCurrent tab URL: {url}\n\nVisible page text:\n{}\n\nRun output:\n{}\n\nExtracted rows preview ({} total):\n{}",
        clip(&page_text, 4000),
        clip(ctx.output, 2500),
        ctx.rows.len(),
        clip(&rows_preview, 1500),
    );
    let (prompt, _) = scrub::scrub_with_app(ctx.app, &raw_prompt);
    let system = "You are a strict verification judge for browser automation. Evaluate whether the condition holds based on the provided URL, page text, output, and rows. Reply ONLY with a JSON object: {\"passed\": true|false, \"detail\": \"short explanation\", \"actual\": \"observed value or summary\"}.";

    let reply = match ai::complete(
        ctx.app,
        &current,
        &current.automation.agent_model,
        system,
        &prompt,
        true,
        Duration::from_secs(45),
    ) {
        Ok(reply) => reply,
        Err(error) => return (false, format!("aiCheck failed: {error}"), String::new()),
    };

    let parsed: Value = match serde_json::from_str(extract::json_block(&reply)) {
        Ok(value) => value,
        Err(_) => {
            return (
                false,
                "aiCheck returned invalid JSON.".into(),
                clip(&reply, 200),
            );
        }
    };
    let passed = parsed
        .get("passed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let detail = parsed
        .get("detail")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if passed {
            "Condition satisfied."
        } else {
            "Condition not satisfied."
        })
        .to_string();
    let actual = parsed
        .get("actual")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (passed, clip(&detail, 400), clip(&actual, 240))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn url_match_modes() {
        assert!(url_matches(
            "https://shop.example.com/checkout/done",
            "https://shop.example.com/checkout/done",
            "exact"
        ));
        assert!(!url_matches(
            "https://shop.example.com/checkout/done?x=1",
            "https://shop.example.com/checkout/done",
            "exact"
        ));

        assert!(url_matches(
            "https://shop.example.com/checkout/done?id=42",
            "https://*.example.com/checkout/*",
            "wildcard"
        ));
        assert!(!url_matches(
            "https://other.org/checkout/done",
            "https://*.example.com/checkout/*",
            "wildcard"
        ));

        assert!(url_matches(
            "https://Example.com/Success",
            "example.com/success",
            "contains"
        ));
        assert!(!url_matches(
            "https://example.com/home",
            "checkout",
            "contains"
        ));
        assert!(!url_matches("https://example.com", "", "wildcard"));
    }

    #[test]
    fn dataset_schema_validation() {
        let rows = vec![
            row(&[("title", json!("Widget")), ("price", json!("$12"))]),
            row(&[("title", json!("Gadget")), ("price", json!("$20"))]),
        ];
        let ok_spec = AssertionSpec {
            kind: "datasetSchema".into(),
            min_rows: 2,
            max_rows: Some(5),
            required_columns: vec!["title".into(), "price".into()],
            non_empty_columns: vec!["title".into()],
            ..AssertionSpec::default()
        };
        assert!(check_dataset_schema(&rows, &ok_spec).0);

        let too_few = AssertionSpec {
            min_rows: 3,
            ..ok_spec.clone()
        };
        assert!(!check_dataset_schema(&rows, &too_few).0);

        let too_many = AssertionSpec {
            max_rows: Some(1),
            ..ok_spec.clone()
        };
        assert!(!check_dataset_schema(&rows, &too_many).0);

        let missing_col = AssertionSpec {
            required_columns: vec!["title".into(), "sku".into()],
            ..ok_spec.clone()
        };
        let res = check_dataset_schema(&rows, &missing_col);
        assert!(!res.0);
        assert!(res.1.contains("sku"));

        let blank_rows = vec![
            row(&[("title", json!("Widget")), ("price", json!("$12"))]),
            row(&[("title", json!("   ")), ("price", json!("$20"))]),
        ];
        assert!(!check_dataset_schema(&blank_rows, &ok_spec).0);

        let empty_rows: Vec<Map<String, Value>> = Vec::new();
        assert!(!check_dataset_schema(&empty_rows, &ok_spec).0);
    }

    #[test]
    fn output_json_schema_validation() {
        let spec = AssertionSpec {
            kind: "outputJsonSchema".into(),
            required_keys: vec!["status".into(), "total".into()],
            ..AssertionSpec::default()
        };
        assert!(check_output_json_schema(r#"{"status":"ok","total":42}"#, &spec).0);
        assert!(
            check_output_json_schema(
                "Here is the JSON:\n```json\n{\"status\":\"ok\",\"total\":0}\n```",
                &spec
            )
            .0
        );
        assert!(!check_output_json_schema(r#"{"status":"ok"}"#, &spec).0);
        assert!(!check_output_json_schema(r#"[{"status":"ok","total":1}]"#, &spec).0);
        assert!(!check_output_json_schema("not json at all", &spec).0);

        let any_json = AssertionSpec {
            kind: "outputJsonSchema".into(),
            ..AssertionSpec::default()
        };
        assert!(check_output_json_schema("[1, 2, 3]", &any_json).0);
    }

    #[test]
    fn soft_vs_hard_and_serde_roundtrip() {
        let results = vec![
            AssertionResult {
                id: "1".into(),
                passed: true,
                soft: false,
                ..AssertionResult::default()
            },
            AssertionResult {
                id: "2".into(),
                passed: false,
                soft: true,
                ..AssertionResult::default()
            },
        ];
        assert!(all_hard_passed(&results));

        let with_hard_fail = vec![
            results[0].clone(),
            results[1].clone(),
            AssertionResult {
                id: "3".into(),
                passed: false,
                soft: false,
                ..AssertionResult::default()
            },
        ];
        assert!(!all_hard_passed(&with_hard_fail));

        let spec = AssertionSpec {
            id: "a1".into(),
            label: "Check URL".into(),
            kind: "urlMatch".into(),
            soft: true,
            on_fail: "retry".into(),
            pattern: "https://example.com/*".into(),
            timeout_secs: 5.0,
            min_rows: 1,
            max_rows: Some(10),
            required_columns: vec!["title".into()],
            non_empty_columns: vec!["title".into()],
            required_keys: vec!["ok".into()],
            ..AssertionSpec::default()
        };
        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(json["onFail"], "retry");
        assert_eq!(json["timeoutSecs"], 5.0);
        assert_eq!(json["minRows"], 1);
        assert_eq!(json["maxRows"], 10);
        let back: AssertionSpec = serde_json::from_value(json).unwrap();
        assert_eq!(back, spec);
    }
}
