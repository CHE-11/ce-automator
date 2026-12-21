//! Portable, sanitized `.ceplaybook.json` bundle export, integrity verification, and import.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::{files, secrets};

use super::assert::AssertionSpec;
use super::flows::{self, Flow, FlowStep};
use super::playbook::VariableSpec;
use super::{clip, now_ms, scrub};

pub const PLAYBOOK_VERSION: u64 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct SanitizeFinding {
    pub category: String,
    pub location: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookMetadata {
    pub name: String,
    pub description: String,
    pub source_host: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookBaseline {
    pub step_count: usize,
    pub assertion_count: usize,
    pub expected_columns: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookIntegrity {
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookBundle {
    pub ce_playbook: u64,
    pub exported_at: u64,
    pub min_app_version: String,
    pub kind: String,
    pub metadata: PlaybookMetadata,
    pub recipe: Map<String, Value>,
    pub baseline: Option<PlaybookBaseline>,
    pub integrity: PlaybookIntegrity,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookExportPreview {
    pub bundle: PlaybookBundle,
    pub findings: Vec<SanitizeFinding>,
    pub playwright_preview: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookImportPreview {
    pub bundle: PlaybookBundle,
    pub valid_integrity: bool,
    pub missing_secrets: Vec<String>,
    pub capability_warnings: Vec<String>,
    pub variable_specs: Vec<VariableSpec>,
}

fn canonicalize_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_value(v));
            }
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_value).collect()),
        _ => value.clone(),
    }
}

pub fn recipe_sha256(recipe: &Map<String, Value>) -> String {
    let canonical = canonicalize_value(&Value::Object(recipe.clone()));
    let json = serde_json::to_string(&canonical).unwrap_or_default();
    Sha256::digest(json.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn verify_bundle_integrity(bundle: &PlaybookBundle) -> bool {
    if bundle.ce_playbook != PLAYBOOK_VERSION || bundle.integrity.sha256.trim().is_empty() {
        return false;
    }
    let expected = recipe_sha256(&bundle.recipe);
    bundle
        .integrity
        .sha256
        .trim()
        .eq_ignore_ascii_case(&expected)
}

fn collect_vault_values(app: &AppHandle) -> Vec<String> {
    let mut values = Vec::new();
    for name in secrets::vault_names(app) {
        if let Ok(Some(value)) = secrets::vault_resolve(app, &name)
            && !value.is_empty()
        {
            values.push(value);
        }
    }
    values
}

fn scrub_field(
    raw: &str,
    location: &str,
    vault_values: &[String],
    findings: &mut Vec<SanitizeFinding>,
) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let (cleaned, report) = scrub::scrub_text(raw, vault_values);
    if report.redactions > 0 {
        findings.push(SanitizeFinding {
            category: report.categories.join(", "),
            location: location.to_string(),
            detail: format!("Redacted {} sensitive value(s).", report.redactions),
        });
    }
    cleaned
}

fn collect_secret_placeholders(text: &str, out: &mut BTreeSet<String>) {
    let mut rest = text;
    while let Some(start) = rest.find("{{secret:") {
        let after = &rest[start + 9..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let name = after[..end].trim();
        if !name.is_empty() {
            out.insert(name.to_string());
        }
        rest = &after[end + 2..];
    }
}

fn collect_secrets_from_assertion(spec: &AssertionSpec, out: &mut BTreeSet<String>) {
    collect_secret_placeholders(&spec.pattern, out);
    collect_secret_placeholders(&spec.text, out);
    collect_secret_placeholders(&spec.expected, out);
    collect_secret_placeholders(&spec.condition, out);
}

fn scrub_assertion(
    spec: &AssertionSpec,
    prefix: &str,
    vault_values: &[String],
    findings: &mut Vec<SanitizeFinding>,
) -> AssertionSpec {
    let mut next = spec.clone();
    next.pattern = scrub_field(
        &spec.pattern,
        &format!("{prefix}.pattern"),
        vault_values,
        findings,
    );
    next.text = scrub_field(
        &spec.text,
        &format!("{prefix}.text"),
        vault_values,
        findings,
    );
    next.expected = scrub_field(
        &spec.expected,
        &format!("{prefix}.expected"),
        vault_values,
        findings,
    );
    next.condition = scrub_field(
        &spec.condition,
        &format!("{prefix}.condition"),
        vault_values,
        findings,
    );
    next
}

fn looks_like_local_path(val: &str) -> bool {
    let trimmed = val.trim();
    if trimmed.is_empty() || (trimmed.starts_with("{{") && trimmed.ends_with("}}")) {
        return false;
    }
    trimmed.contains('/')
        || trimmed.contains('\\')
        || (trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':')
}

fn path_basename(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    Path::new(&normalized)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("upload.bin")
        .to_string()
}

fn infer_bundle_kind(flow: &Flow, requested: &str) -> String {
    match requested.trim() {
        k @ ("flow" | "agent-recipe" | "hybrid") => return k.to_string(),
        _ => {}
    }
    let active: Vec<&FlowStep> = flow.steps.iter().filter(|s| !s.disabled).collect();
    if active.is_empty() {
        return "flow".into();
    }
    let ai_count = active.iter().filter(|s| s.kind == "ai").count();
    if ai_count == 0 {
        "flow".into()
    } else if ai_count == active.len() {
        "agent-recipe".into()
    } else {
        "hybrid".into()
    }
}

fn extract_host(url: &str) -> String {
    let trimmed = url.trim();
    if let Ok(parsed) = url::Url::parse(trimmed)
        && let Some(host) = parsed.host_str()
    {
        return host.to_string();
    }
    String::new()
}

fn build_tags(flow: &Flow, kind: &str, requires_password_autofill: bool) -> Vec<String> {
    let mut tags = BTreeSet::new();
    tags.insert(kind.to_string());
    if !flow.triggers.is_empty() {
        tags.insert("scheduled".to_string());
    }
    if requires_password_autofill {
        tags.insert("autofill".to_string());
    }
    for step in flow.steps.iter().filter(|s| !s.disabled) {
        if matches!(
            step.kind.as_str(),
            "extract" | "upload" | "ai" | "desktopClick" | "desktopDrag" | "desktopType"
        ) {
            tags.insert(step.kind.clone());
        }
    }
    tags.into_iter().collect()
}

/// Sanitizes `flow` using the profile's vault secrets and turns it into a signed `PlaybookBundle`.
pub fn sanitize_flow_to_bundle(
    app: &AppHandle,
    flow: &Flow,
    kind: &str,
) -> (PlaybookBundle, Vec<SanitizeFinding>) {
    let vault_values = collect_vault_values(app);
    sanitize_flow_with_vault(flow, kind, &vault_values)
}

/// Pure sanitization entry point (used directly by unit tests without an `AppHandle`).
pub fn sanitize_flow_with_vault(
    flow: &Flow,
    kind: &str,
    vault_values: &[String],
) -> (PlaybookBundle, Vec<SanitizeFinding>) {
    let mut findings = Vec::new();
    let bundle_kind = infer_bundle_kind(flow, kind);

    let mut clean_flow = Flow {
        id: String::new(),
        name: scrub_field(&flow.name, "name", vault_values, &mut findings),
        description: scrub_field(
            &flow.description,
            "description",
            vault_values,
            &mut findings,
        ),
        start_url: scrub_field(&flow.start_url, "startUrl", vault_values, &mut findings),
        steps: Vec::new(),
        triggers: flow
            .triggers
            .iter()
            .map(|t| {
                let mut t = t.clone();
                t.pattern =
                    scrub_field(&t.pattern, "triggers.pattern", vault_values, &mut findings);
                t.extra.clear();
                t
            })
            .collect(),
        variables: BTreeMap::new(),
        background: flow.background,
        notify: flow.notify,
        notify_mode: flow.notify_mode.clone(),
        allow_password_autofill: flow.allow_password_autofill,
        variable_specs: Vec::new(),
        assertions: Vec::new(),
        monitor_prompt: scrub_field(
            &flow.monitor_prompt,
            "monitorPrompt",
            vault_values,
            &mut findings,
        ),
        paused: true,
        last_run: 0,
        last_status: String::new(),
        created: 0,
        updated: 0,
        extra: Map::new(),
    };

    let mut required_secrets = BTreeSet::new();
    let mut requires_password_autofill = flow.allow_password_autofill;
    let mut expected_columns = BTreeSet::new();

    collect_secret_placeholders(&clean_flow.start_url, &mut required_secrets);
    collect_secret_placeholders(&clean_flow.monitor_prompt, &mut required_secrets);

    for spec in &flow.variable_specs {
        let mut spec = spec.clone();
        if spec.kind == "secret" {
            if !spec.name.trim().is_empty() {
                required_secrets.insert(spec.name.trim().to_string());
            }
            if !spec.default_value.is_empty() {
                findings.push(SanitizeFinding {
                    category: "secret_default".into(),
                    location: format!("variableSpecs.{}", spec.name),
                    detail: "Cleared default value for secret variable.".into(),
                });
                spec.default_value.clear();
            }
        } else if spec.kind == "file" && looks_like_local_path(&spec.default_value) {
            let base = path_basename(&spec.default_value);
            findings.push(SanitizeFinding {
                category: "local_path".into(),
                location: format!("variableSpecs.{}", spec.name),
                detail: format!("Cleared local file default ({base})."),
            });
            spec.default_value.clear();
        } else {
            spec.default_value = scrub_field(
                &spec.default_value,
                &format!("variableSpecs.{}.defaultValue", spec.name),
                vault_values,
                &mut findings,
            );
            collect_secret_placeholders(&spec.default_value, &mut required_secrets);
        }
        spec.description = scrub_field(
            &spec.description,
            &format!("variableSpecs.{}.description", spec.name),
            vault_values,
            &mut findings,
        );
        clean_flow.variable_specs.push(spec);
    }

    for (key, val) in &flow.variables {
        let is_secret_var = clean_flow
            .variable_specs
            .iter()
            .any(|s| s.name == *key && s.kind == "secret");
        let is_file_var = clean_flow
            .variable_specs
            .iter()
            .any(|s| s.name == *key && s.kind == "file");
        if is_secret_var {
            if !val.is_empty() {
                findings.push(SanitizeFinding {
                    category: "secret_default".into(),
                    location: format!("variables.{key}"),
                    detail: "Cleared secret variable value.".into(),
                });
            }
            clean_flow.variables.insert(key.clone(), String::new());
            continue;
        }
        if is_file_var && looks_like_local_path(val) {
            clean_flow.variables.insert(key.clone(), String::new());
            continue;
        }
        let cleaned = scrub_field(
            val,
            &format!("variables.{key}"),
            vault_values,
            &mut findings,
        );
        collect_secret_placeholders(&cleaned, &mut required_secrets);
        clean_flow.variables.insert(key.clone(), cleaned);
    }

    let mut assertion_count = 0usize;
    for (idx, spec) in flow.assertions.iter().enumerate() {
        let cleaned = scrub_assertion(
            spec,
            &format!("assertions[{idx}]"),
            vault_values,
            &mut findings,
        );
        collect_secrets_from_assertion(&cleaned, &mut required_secrets);
        for col in cleaned
            .required_columns
            .iter()
            .chain(cleaned.non_empty_columns.iter())
        {
            if !col.trim().is_empty() {
                expected_columns.insert(col.trim().to_string());
            }
        }
        clean_flow.assertions.push(cleaned);
        assertion_count += 1;
    }

    let mut disabled_stripped = 0usize;
    let mut step_idx = 0usize;
    for raw_step in &flow.steps {
        if raw_step.disabled {
            disabled_stripped += 1;
            continue;
        }
        let mut step = raw_step.clone();
        step.id = String::new();
        step.extra.clear();

        if step.kind == "autofillPassword"
            || step.access.as_ref().is_some_and(|a| a.password_autofill)
        {
            requires_password_autofill = true;
        }

        step.url = scrub_field(
            &step.url,
            &format!("steps[{step_idx}].url"),
            vault_values,
            &mut findings,
        );
        step.text = scrub_field(
            &step.text,
            &format!("steps[{step_idx}].text"),
            vault_values,
            &mut findings,
        );
        step.prompt = scrub_field(
            &step.prompt,
            &format!("steps[{step_idx}].prompt"),
            vault_values,
            &mut findings,
        );
        step.note = scrub_field(
            &step.note,
            &format!("steps[{step_idx}].note"),
            vault_values,
            &mut findings,
        );

        collect_secret_placeholders(&step.url, &mut required_secrets);
        collect_secret_placeholders(&step.text, &mut required_secrets);
        collect_secret_placeholders(&step.prompt, &mut required_secrets);

        if step.kind == "upload" {
            for (v_idx, val) in step.values.iter_mut().enumerate() {
                if looks_like_local_path(val) {
                    let base = path_basename(val);
                    let placeholder = format!("{{{{file:{base}}}}}");
                    let var_name = format!("file:{base}");
                    findings.push(SanitizeFinding {
                        category: "local_path".into(),
                        location: format!("steps[{step_idx}].values[{v_idx}]"),
                        detail: format!("Converted local upload path to {placeholder}."),
                    });
                    *val = placeholder;
                    if !clean_flow.variable_specs.iter().any(|s| s.name == var_name) {
                        clean_flow.variable_specs.push(VariableSpec {
                            name: var_name.clone(),
                            label: format!("File ({base})"),
                            kind: "file".into(),
                            default_value: String::new(),
                            required: true,
                            description: format!("Local file matching {base}"),
                        });
                    }
                    clean_flow.variables.entry(var_name).or_default();
                } else {
                    *val = scrub_field(
                        val,
                        &format!("steps[{step_idx}].values[{v_idx}]"),
                        vault_values,
                        &mut findings,
                    );
                }
            }
        } else {
            for (v_idx, val) in step.values.iter_mut().enumerate() {
                *val = scrub_field(
                    val,
                    &format!("steps[{step_idx}].values[{v_idx}]"),
                    vault_values,
                    &mut findings,
                );
                collect_secret_placeholders(val, &mut required_secrets);
            }
        }

        if let Some(spec) = &step.spec {
            for field in &spec.fields {
                if !field.name.trim().is_empty() {
                    expected_columns.insert(field.name.trim().to_string());
                }
            }
        }
        if let Some(assertion) = &step.assertion {
            let cleaned = scrub_assertion(
                assertion,
                &format!("steps[{step_idx}].assertion"),
                vault_values,
                &mut findings,
            );
            collect_secrets_from_assertion(&cleaned, &mut required_secrets);
            step.assertion = Some(cleaned);
            assertion_count += 1;
        } else if step.kind == "assert" {
            assertion_count += 1;
        }

        clean_flow.steps.push(step);
        step_idx += 1;
    }

    if disabled_stripped > 0 {
        findings.push(SanitizeFinding {
            category: "stripped_disabled".into(),
            location: "steps".into(),
            detail: format!("Removed {disabled_stripped} disabled step(s)."),
        });
    }

    clean_flow.allow_password_autofill = requires_password_autofill;

    let mut recipe = match serde_json::to_value(&clean_flow) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    recipe.remove("id");
    recipe.remove("created");
    recipe.remove("updated");
    recipe.remove("lastRun");
    recipe.remove("lastStatus");
    recipe.insert(
        "requiredSecrets".into(),
        Value::Array(required_secrets.into_iter().map(Value::String).collect()),
    );
    recipe.insert(
        "requiresPasswordAutofill".into(),
        Value::Bool(requires_password_autofill),
    );

    let sha256 = recipe_sha256(&recipe);
    let source_host = extract_host(&clean_flow.start_url);
    let tags = build_tags(&clean_flow, &bundle_kind, requires_password_autofill);

    let bundle = PlaybookBundle {
        ce_playbook: PLAYBOOK_VERSION,
        exported_at: now_ms(),
        min_app_version: env!("CARGO_PKG_VERSION").to_string(),
        kind: bundle_kind,
        metadata: PlaybookMetadata {
            name: clip(&clean_flow.name, 120),
            description: clip(&clean_flow.description, 500),
            source_host,
            tags,
        },
        recipe,
        baseline: Some(PlaybookBaseline {
            step_count: clean_flow.steps.len(),
            assertion_count,
            expected_columns: expected_columns.into_iter().collect(),
        }),
        integrity: PlaybookIntegrity { sha256 },
    };

    (bundle, findings)
}

fn flow_from_recipe(recipe: &Map<String, Value>) -> Result<Flow, String> {
    let mut map = recipe.clone();
    map.remove("requiredSecrets");
    map.remove("requiresPasswordAutofill");
    let value = Value::Object(map);
    serde_json::from_value::<Flow>(value)
        .map_err(|error| format!("The playbook recipe is malformed: {error}"))
}

/// Builds a sanitized bundle, findings list, and Playwright preview for `flow`.
pub fn export_preview(app: &AppHandle, flow: &Flow) -> PlaybookExportPreview {
    let (bundle, findings) = sanitize_flow_to_bundle(app, flow, "");
    let playwright_preview = flow_from_recipe(&bundle.recipe)
        .map(|clean| flows::playwright_script(&clean))
        .unwrap_or_default();
    PlaybookExportPreview {
        bundle,
        findings,
        playwright_preview,
    }
}

/// Exports `flow` to `path` as `"ceplaybook"` (JSON bundle) or `"playwright"` (`.spec.ts`).
pub fn export_to_path(
    app: &AppHandle,
    flow: &Flow,
    path: &str,
    format: &str,
) -> Result<String, String> {
    let (bundle, _) = sanitize_flow_to_bundle(app, flow, "");
    let text = match format.trim() {
        "playwright" => {
            let clean = flow_from_recipe(&bundle.recipe)?;
            flows::playwright_script(&clean)
        }
        "" | "ceplaybook" => {
            serde_json::to_string_pretty(&bundle).map_err(|error| error.to_string())?
        }
        other => return Err(format!("Unknown export format \"{other}\".")),
    };
    files::write_text_file(Path::new(path), &text)?;
    Ok(path.to_string())
}

fn collect_capability_warnings(bundle: &PlaybookBundle, flow: &Flow) -> Vec<String> {
    let mut warnings = Vec::new();
    let requires_autofill = bundle
        .recipe
        .get("requiresPasswordAutofill")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || flow.allow_password_autofill
        || flow.steps.iter().any(|s| {
            s.kind == "autofillPassword" || s.access.as_ref().is_some_and(|a| a.password_autofill)
        });
    if requires_autofill {
        warnings
            .push("autofillPassword: This playbook can trigger password manager autofill.".into());
    }
    if flow
        .steps
        .iter()
        .any(|s| s.access.as_ref().is_some_and(|a| a.scripts))
    {
        warnings.push("scripts: Allows executing JavaScript inside pages.".into());
    }
    if flow
        .steps
        .iter()
        .any(|s| s.kind.starts_with("desktop") || s.access.as_ref().is_some_and(|a| a.desktop))
    {
        warnings.push("desktop: Uses mouse/keyboard automation outside the browser.".into());
    }
    if flow
        .steps
        .iter()
        .any(|s| s.kind == "upload" || s.access.as_ref().is_some_and(|a| a.files))
    {
        warnings.push("upload: Uploads local files to web pages.".into());
    }
    if flow.steps.iter().any(|s| s.kind == "ai") {
        warnings.push("ai: Runs autonomous AI agent steps.".into());
    }
    warnings
}

/// Inspects a parsed `PlaybookBundle` against `known_vault_secrets` without saving it.
pub fn import_preview_bundle(
    bundle: PlaybookBundle,
    known_vault_secrets: &[String],
) -> Result<PlaybookImportPreview, String> {
    if bundle.ce_playbook != PLAYBOOK_VERSION {
        return Err(format!(
            "Unsupported CE Playbook version ({}).",
            bundle.ce_playbook
        ));
    }
    let flow = flow_from_recipe(&bundle.recipe)?;
    let valid_integrity = verify_bundle_integrity(&bundle);

    let known: BTreeSet<&str> = known_vault_secrets.iter().map(String::as_str).collect();
    let mut missing_secrets = Vec::new();
    if let Some(arr) = bundle
        .recipe
        .get("requiredSecrets")
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(name) = item.as_str()
                && !name.trim().is_empty()
                && !known.contains(name.trim())
            {
                missing_secrets.push(name.trim().to_string());
            }
        }
    }

    let capability_warnings = collect_capability_warnings(&bundle, &flow);
    let variable_specs = flow.variable_specs.clone();

    Ok(PlaybookImportPreview {
        bundle,
        valid_integrity,
        missing_secrets,
        capability_warnings,
        variable_specs,
    })
}

/// Reads a `.ceplaybook.json` file at `path` and returns its integrity verdict, missing secrets,
/// capability warnings, and variable specs for the import confirmation modal.
pub fn import_preview(app: &AppHandle, path: &str) -> Result<PlaybookImportPreview, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("Couldn't read {path}: {error}"))?;
    let bundle: PlaybookBundle = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "That file isn't a valid CE Playbook bundle.".to_string())?;
    let vault = secrets::vault_names(app);
    import_preview_bundle(bundle, &vault)
}

/// Validates `bundle`, builds a fresh `Flow` with overrides applied and triggers paused unless
/// `enable_triggers` is explicitly `true`.
pub fn build_imported_flow(
    bundle: PlaybookBundle,
    variable_overrides: BTreeMap<String, String>,
    enable_triggers: bool,
) -> Result<Flow, String> {
    if bundle.ce_playbook != PLAYBOOK_VERSION {
        return Err(format!(
            "Unsupported CE Playbook version ({}).",
            bundle.ce_playbook
        ));
    }
    if !verify_bundle_integrity(&bundle) {
        return Err("Playbook integrity check failed: SHA-256 hash does not match.".into());
    }
    let mut flow = flow_from_recipe(&bundle.recipe)?;
    flow.id = String::new();
    flow.created = 0;
    flow.updated = 0;
    flow.last_run = 0;
    flow.last_status = String::new();
    for step in &mut flow.steps {
        step.id = String::new();
    }
    if flow.name.trim().is_empty() && !bundle.metadata.name.trim().is_empty() {
        flow.name = bundle.metadata.name.clone();
    }
    for (k, v) in variable_overrides {
        flow.variables.insert(k, v);
    }
    flow.paused = !enable_triggers;
    Ok(flow)
}

/// Verifies integrity, assigns fresh IDs, applies overrides, and saves the imported `Flow`.
pub fn import_commit(
    app: &AppHandle,
    bundle: PlaybookBundle,
    variable_overrides: BTreeMap<String, String>,
    enable_triggers: bool,
) -> Result<Flow, String> {
    let flow = build_imported_flow(bundle, variable_overrides, enable_triggers)?;
    flows::save(app, flow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::flows::{FlowTarget, FlowTrigger};

    #[test]
    fn sanitizes_secrets_jwts_and_local_paths() {
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let vault = vec!["super-secret-value".to_string()];
        let flow = Flow {
            id: "orig-flow".into(),
            name: "Deploy Check".into(),
            start_url: format!("https://user:pass@example.com/app?token={jwt}"),
            variables: BTreeMap::from([
                ("apiKey".into(), "super-secret-value".into()),
                ("env".into(), "prod".into()),
            ]),
            variable_specs: vec![VariableSpec {
                name: "apiKey".into(),
                label: "API Key".into(),
                kind: "secret".into(),
                default_value: "super-secret-value".into(),
                required: true,
                description: "Key".into(),
            }],
            steps: vec![
                FlowStep {
                    id: "disabled-1".into(),
                    kind: "click".into(),
                    disabled: true,
                    ..FlowStep::default()
                },
                FlowStep {
                    id: "step-1".into(),
                    kind: "type".into(),
                    text: "Bearer super-secret-value".into(),
                    target: Some(FlowTarget {
                        css: "#token".into(),
                        ..FlowTarget::default()
                    }),
                    ..FlowStep::default()
                },
                FlowStep {
                    id: "step-2".into(),
                    kind: "upload".into(),
                    values: vec![r"C:\Users\alice\Documents\invoice.pdf".into()],
                    ..FlowStep::default()
                },
                FlowStep {
                    id: "step-3".into(),
                    kind: "type".into(),
                    text: "{{secret:vault-login}}".into(),
                    ..FlowStep::default()
                },
            ],
            triggers: vec![FlowTrigger::default()],
            paused: false,
            last_run: 999,
            last_status: "done".into(),
            ..Flow::default()
        };

        let (bundle, findings) = sanitize_flow_with_vault(&flow, "", &vault);
        assert_eq!(bundle.ce_playbook, 1);
        assert_eq!(bundle.kind, "flow");
        assert!(verify_bundle_integrity(&bundle));
        assert!(!findings.is_empty());

        let serialized = serde_json::to_string(&bundle).unwrap();
        assert!(!serialized.contains("super-secret-value"));
        assert!(!serialized.contains(jwt));
        assert!(!serialized.contains("user:pass"));
        assert!(!serialized.contains(r"C:\Users\alice"));
        assert!(!serialized.contains("disabled-1"));

        let imported_flow = flow_from_recipe(&bundle.recipe).unwrap();
        assert_eq!(imported_flow.steps.len(), 3);
        assert_eq!(imported_flow.steps[1].values, vec!["{{file:invoice.pdf}}"]);
        assert!(
            imported_flow
                .variable_specs
                .iter()
                .any(|s| s.name == "file:invoice.pdf" && s.kind == "file")
        );
        assert_eq!(
            bundle.recipe.get("requiredSecrets"),
            Some(&serde_json::json!(["apiKey", "vault-login"]))
        );
    }

    #[test]
    fn rejects_tampered_sha256_and_forces_triggers_paused() {
        let flow = Flow {
            id: "f1".into(),
            name: "Daily Monitor".into(),
            start_url: "https://example.com".into(),
            steps: vec![FlowStep {
                id: "s1".into(),
                kind: "ai".into(),
                prompt: "Check price".into(),
                ..FlowStep::default()
            }],
            triggers: vec![FlowTrigger {
                kind: "cron".into(),
                cron: "0 9 * * 1-5".into(),
                enabled: true,
                ..FlowTrigger::default()
            }],
            allow_password_autofill: true,
            paused: false,
            ..Flow::default()
        };

        let (mut bundle, _) = sanitize_flow_with_vault(&flow, "", &[]);
        assert_eq!(bundle.kind, "agent-recipe");
        assert!(verify_bundle_integrity(&bundle));

        let imported = build_imported_flow(
            bundle.clone(),
            BTreeMap::from([("region".into(), "eu".into())]),
            false,
        )
        .unwrap();
        assert!(imported.id.is_empty());
        assert!(imported.steps[0].id.is_empty());
        assert!(imported.paused);
        assert_eq!(
            imported.variables.get("region").map(String::as_str),
            Some("eu")
        );

        // Tamper with recipe without updating SHA-256.
        bundle
            .recipe
            .insert("startUrl".into(), Value::String("https://evil.test".into()));
        let preview = import_preview_bundle(bundle.clone(), &[]).unwrap();
        assert!(!preview.valid_integrity);
        assert!(
            preview
                .capability_warnings
                .iter()
                .any(|w| w.contains("autofillPassword"))
        );
        assert!(
            preview
                .capability_warnings
                .iter()
                .any(|w| w.contains("ai:"))
        );

        let err = build_imported_flow(bundle, BTreeMap::new(), false).unwrap_err();
        assert!(err.contains("SHA-256"));
    }
}
