use crate::desktop::{CaptureSource, NormPoint, Observation, Rect};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub ocr: bool,
    pub automation_ms: u64,
    pub endpoint: String,
    pub model: String,
    pub allow_remote: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            ocr: true,
            automation_ms: 300,
            endpoint: String::new(),
            model: String::new(),
            allow_remote: false,
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Description {
    #[serde(alias = "query")]
    pub label: String,
    pub description: String,
    pub role: String,
    pub region: String,
    pub relation: String,
    pub anchor: String,
    pub expected_effect: String,
    pub point: Option<NormPoint>,
}
impl Description {
    pub fn valid(&self) -> bool {
        (!self.label.trim().is_empty() || !self.description.trim().is_empty())
            && [
                &self.label,
                &self.description,
                &self.role,
                &self.region,
                &self.relation,
                &self.anchor,
                &self.expected_effect,
            ]
            .iter()
            .all(|s| s.len() <= 512)
            && (self.role != "editor text"
                || (!self.label.trim().is_empty() && !self.label.contains(['\r', '\n'])))
            && matches!(
                self.role.as_str(),
                "" | "button"
                    | "tab"
                    | "link"
                    | "text field"
                    | "editor text"
                    | "menu"
                    | "checkbox"
                    | "input"
                    | "menu item"
            )
            && match self.relation.as_str() {
                "" => self.anchor.is_empty(),
                "beside" | "below" | "inside" => !self.anchor.trim().is_empty(),
                _ => false,
            }
    }
    pub(crate) fn text_field(&self) -> bool {
        matches!(self.role.as_str(), "text field" | "input")
    }

    // Live can put a field label, its role and a positional hint into one
    // description. Only accept a complete, bounded phrase as a search term.
    fn recover_field(&mut self) {
        if !self.text_field() || !self.label.is_empty() || self.description.len() > 512 {
            return;
        }
        let text = self
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let lower = text.to_ascii_lowercase();
        let mut end = lower.len();
        let mut region = "";
        for side in ["bottom", "top", "left", "right"] {
            for prefix in [
                " towards the ",
                " toward the ",
                " at the ",
                " near the ",
                " on the ",
            ] {
                if let Some((base, suffix)) = lower.rsplit_once(&format!("{prefix}{side}"))
                    && matches!(
                        suffix,
                        "" | " of the page" | " of the screen" | " of the window" | " pane"
                    )
                {
                    if !self.region.is_empty()
                        && !self
                            .region
                            .split_whitespace()
                            .any(|word| word.eq_ignore_ascii_case(side))
                    {
                        return;
                    }
                    end = base.len();
                    region = side;
                }
            }
        }
        let Some(base) = [
            " input field",
            " text field",
            " input box",
            " text box",
            " field",
            " input",
        ]
        .iter()
        .find_map(|suffix| lower[..end].strip_suffix(suffix)) else {
            return;
        };
        let start = if base.starts_with("the ") { 4 } else { 0 };
        let Some(label) = text.get(start..base.len()) else {
            return;
        };
        if label.is_empty()
            || label.split_whitespace().count() > 6
            || !label
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            || base[start..].split_whitespace().any(|word| {
                matches!(
                    word,
                    "or" | "and"
                        | "below"
                        | "above"
                        | "beside"
                        | "near"
                        | "first"
                        | "last"
                        | "empty"
                        | "unnamed"
                        | "input"
                        | "text"
                        | "field"
                        | "the"
                        | "a"
                        | "an"
                )
            })
        {
            return;
        }
        self.label = label.into();
        if self.region.is_empty() {
            self.region = region.into();
        }
    }

    pub fn normalized(mut self, original: &str) -> Self {
        self.label = self.label.trim().into();
        self.recover_field();
        let lower = self.label.to_lowercase();
        if lower == "new tab" && self.role.is_empty() {
            self.role = "button".into();
        }
        for role in ["tab", "button", "checkbox", "link", "text field", "menu"] {
            if lower.ends_with(&format!(" {role}")) && self.role.is_empty() {
                self.role = role.into();
                self.label.truncate(self.label.len() - role.len() - 1);
                break;
            }
        }
        let original = original.to_lowercase();
        // Older clients often send only the label. Recover a role only when
        // it immediately follows that label in the actual request.
        if self.role.is_empty() && !lower.is_empty() {
            for role in ["tab", "button", "checkbox", "link", "text field", "menu"] {
                if original.contains(&format!("{lower} {role}")) {
                    self.role = role.into();
                    break;
                }
            }
        }
        for side in ["left", "right", "top", "bottom"] {
            if original.contains(&format!("{side} pane"))
                || original.contains(&format!("{side} side pane"))
            {
                self.region = format!("{side} pane");
            }
        }
        self
    }
}
pub struct TargetRequest<'a> {
    pub action: &'static str,
    pub original: &'a str,
    pub target: Description,
    pub observation: &'a Observation,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TargetCandidate {
    pub bounds: Rect,
    pub physical: (i32, i32),
    pub method: &'static str,
    pub evidence: &'static str,
    pub quality: u8,
}
#[derive(Clone, Debug)]
pub struct ResolvedTarget {
    pub candidate: TargetCandidate,
    pub observation_id: u64,
    pub capture: CaptureSource,
    pub bounds: Rect,
    pub window: Option<String>,
    pub expected_effect: String,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    Ambiguous,
    Unavailable,
    Stale,
    Blocked,
    Unresolved,
}
impl Failure {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Ambiguous => {
                "Several controls match. Which pane or nearby control identifies the one you want?"
            }
            Self::Unavailable => {
                "Targeting unavailable. Check Windows OCR and the grounding connection."
            }
            Self::Stale => "The target view changed. Inspect the current window before continuing.",
            Self::Blocked => {
                "Target is outside the active area, unsafe or unsupported. No input sent."
            }
            Self::Unresolved => "No verified control. What is its exact label or nearby landmark?",
        }
    }
}
