//! `agent-memory.json`: notes the agent keeps across runs, for a site or for everything.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::automation::{clip, now_ms};
use crate::settings::sleep_site_key;
use crate::{files, paths};

pub const FILE: &str = "agent-memory.json";
const MAX_ITEMS: usize = 500;
const MAX_TEXT: usize = 1000;
/// Characters of memory added to the agent's instructions each turn.
const PROMPT_BUDGET: usize = 4000;
const BUDGET_PINNED: usize = 1200;
const BUDGET_SKILLS: usize = 1600;
const BUDGET_NOTES: usize = 1200;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryItem {
    pub id: String,
    pub text: String,
    /// Host the note is about, such as `github.com`. Blank applies everywhere.
    pub site: String,
    /// Always shown to the agent.
    pub pinned: bool,
    pub created: u64,
    /// Last time the agent read it.
    pub used: u64,
    /// `preference`, `procedure`, `fact`, `correction`, `skill`, or blank for uncategorized older notes.
    pub category: String,
    /// Page URL the note came from, when known.
    pub source_url: String,
    /// Run id that created the note. Zero when the user added it.
    pub source_run: u32,
    /// Milliseconds since 1970 when the note should be reviewed or dropped. Zero never expires.
    pub expires: u64,
    /// Optional keywords or trigger conditions for matching tasks.
    pub trigger: String,
    /// Where this item came from, such as `agent`, `feedback`, or `user`.
    pub source: String,
    pub rating: i32,
    pub success_count: u32,
    pub fail_count: u32,
    pub disabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct InjectedMemoryRef {
    pub id: String,
    pub category: String,
    pub site: String,
    pub text: String,
    pub score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PromptMemorySelection {
    pub formatted: String,
    pub items: Vec<InjectedMemoryRef>,
    pub budget_used: usize,
    pub budget_max: usize,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Store {
    items: Vec<MemoryItem>,
}

struct Loaded {
    path: PathBuf,
    store: Store,
}

fn cache() -> &'static Mutex<Option<Loaded>> {
    static CACHE: OnceLock<Mutex<Option<Loaded>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn load(app: &AppHandle) -> MutexGuard<'static, Option<Loaded>> {
    let path = paths::data_file(app, FILE);
    let mut guard = cache().lock().expect("memory lock");
    if guard.as_ref().is_none_or(|loaded| loaded.path != path) {
        let store: Store = files::read_json(&path);
        *guard = Some(Loaded { path, store });
    }
    guard
}

fn change<T>(app: &AppHandle, edit: impl FnOnce(&mut Vec<MemoryItem>) -> T) -> T {
    let (out, items) = {
        let mut guard = load(app);
        let loaded = guard.as_mut().expect("loaded memory");
        let out = edit(&mut loaded.store.items);
        if let Err(error) = files::write_json(&loaded.path, &loaded.store) {
            eprintln!("agent memory: {error}");
        }
        (out, loaded.store.items.clone())
    };
    let _ = app.emit("agent-memory-changed", items);
    out
}

/// Every note, newest first.
pub fn list(app: &AppHandle) -> Vec<MemoryItem> {
    let guard = load(app);
    let mut items = guard
        .as_ref()
        .map(|loaded| loaded.store.items.clone())
        .unwrap_or_default();
    items.sort_by(|a, b| b.created.cmp(&a.created));
    items
}

fn new_id() -> String {
    format!("m{:x}{:04x}", now_ms(), rand::random::<u16>())
}

fn clean_site(site: &str) -> String {
    let site = site.trim();
    if site.is_empty() {
        return String::new();
    }
    let key = sleep_site_key(site);
    if key.is_empty() {
        clip(&site.to_ascii_lowercase(), 120)
    } else {
        key
    }
}

/// Adds a note, or changes the one with the same id.
pub fn save(app: &AppHandle, item: MemoryItem) -> Result<MemoryItem, String> {
    let text = clip(item.text.trim(), MAX_TEXT);
    if text.is_empty() {
        return Err("Write something to remember.".into());
    }
    let site = clean_site(&item.site);
    Ok(change(app, |items| {
        let category = match item.category.trim() {
            "preference" | "procedure" | "fact" | "correction" | "skill" => {
                item.category.trim().to_string()
            }
            _ => String::new(),
        };
        let source_url = clip(item.source_url.trim(), 500);
        let source_run = item.source_run;
        let expires = item.expires;
        let trigger = clip(item.trigger.trim(), 300);
        let source = clip(item.source.trim(), 80);
        if let Some(existing) = items
            .iter_mut()
            .find(|existing| !item.id.is_empty() && existing.id == item.id)
        {
            existing.text = text;
            existing.site = site;
            existing.pinned = item.pinned;
            existing.category = category;
            existing.source_url = source_url;
            existing.source_run = source_run;
            existing.expires = expires;
            existing.trigger = trigger;
            if !source.is_empty() {
                existing.source = source;
            }
            existing.rating = item.rating;
            existing.success_count = item.success_count;
            existing.fail_count = item.fail_count;
            existing.disabled = item.disabled;
            return existing.clone();
        }
        if let Some(same) = items
            .iter_mut()
            .find(|existing| existing.text == text && existing.site == site)
        {
            same.pinned |= item.pinned;
            if same.category.is_empty() {
                same.category = category;
            }
            if same.source_url.is_empty() {
                same.source_url = source_url;
            }
            if same.source_run == 0 {
                same.source_run = source_run;
            }
            if same.expires == 0 {
                same.expires = expires;
            }
            if same.trigger.is_empty() {
                same.trigger = trigger;
            }
            if same.source.is_empty() {
                same.source = source;
            }
            if item.rating != 0 {
                same.rating = item.rating;
            }
            same.disabled = item.disabled;
            return same.clone();
        }
        let saved = MemoryItem {
            id: new_id(),
            text,
            site,
            pinned: item.pinned,
            created: now_ms(),
            used: 0,
            category,
            source_url,
            source_run,
            expires,
            trigger,
            source: if source.is_empty() && source_run > 0 {
                "agent".into()
            } else {
                source
            },
            rating: item.rating,
            success_count: item.success_count,
            fail_count: item.fail_count,
            disabled: item.disabled,
        };
        items.push(saved.clone());
        while items.len() > MAX_ITEMS {
            let Some(index) = items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.pinned)
                .min_by_key(|(_, item)| item.used.max(item.created))
                .map(|(index, _)| index)
            else {
                break;
            };
            items.remove(index);
        }
        saved
    }))
}

pub fn delete(app: &AppHandle, id: &str) -> bool {
    change(app, |items| {
        let before = items.len();
        items.retain(|item| item.id != id);
        items.len() != before
    })
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() > 2)
        .map(str::to_string)
        .collect()
}

fn score(item: &MemoryItem, query: &[String], site: &str) -> usize {
    let text = item.text.to_lowercase();
    let hits = query
        .iter()
        .filter(|word| text.contains(word.as_str()))
        .count();
    let here = !site.is_empty() && item.site == site;
    hits * 2 + usize::from(here) + usize::from(item.pinned)
}

/// Notes that match `query`, best first. A blank query lists the newest.
pub fn recall(app: &AppHandle, query: &str, url: &str, limit: usize) -> Vec<MemoryItem> {
    let site = sleep_site_key(url);
    let query = words(query);
    let now = now_ms();
    let mut items: Vec<MemoryItem> = list(app)
        .into_iter()
        .filter(|item| !item.disabled && (item.expires == 0 || item.expires > now))
        .collect();
    if !query.is_empty() {
        items.retain(|item| score(item, &query, &site) > usize::from(item.pinned));
        items.sort_by_key(|item| std::cmp::Reverse(score(item, &query, &site)));
    }
    items.truncate(limit);
    touch(app, &items);
    items
}

fn touch(app: &AppHandle, items: &[MemoryItem]) {
    if items.is_empty() {
        return;
    }
    let now = now_ms();
    let mut guard = load(app);
    if let Some(loaded) = guard.as_mut() {
        for stored in &mut loaded.store.items {
            if items.iter().any(|item| item.id == stored.id) {
                stored.used = now;
            }
        }
        let _ = files::write_json(&loaded.path, &loaded.store);
    }
}

pub fn record_outcome(app: &AppHandle, ids: &[String], succeeded: bool) {
    if ids.is_empty() {
        return;
    }
    let now = now_ms();
    change(app, |items| {
        for stored in items.iter_mut() {
            if ids.iter().any(|id| id == &stored.id) {
                if succeeded {
                    stored.success_count = stored.success_count.saturating_add(1);
                } else {
                    stored.fail_count = stored.fail_count.saturating_add(1);
                }
                stored.used = now;
            }
        }
    });
}

fn is_stop_word(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "and"
            | "for"
            | "are"
            | "but"
            | "not"
            | "you"
            | "all"
            | "can"
            | "had"
            | "her"
            | "was"
            | "one"
            | "our"
            | "out"
            | "has"
            | "his"
            | "how"
            | "its"
            | "may"
            | "new"
            | "now"
            | "old"
            | "see"
            | "way"
            | "who"
            | "did"
            | "get"
            | "let"
            | "put"
            | "say"
            | "she"
            | "too"
            | "use"
            | "with"
            | "from"
            | "this"
            | "that"
            | "into"
            | "to"
            | "in"
            | "of"
            | "on"
            | "at"
            | "by"
            | "an"
            | "as"
            | "is"
            | "it"
            | "or"
            | "be"
    )
}

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2 && !is_stop_word(word))
        .map(str::to_string)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Pinned,
    Skills,
    Notes,
}

impl Bucket {
    fn of(item: &MemoryItem) -> Self {
        if item.pinned {
            Self::Pinned
        } else if matches!(item.category.as_str(), "skill" | "procedure") {
            Self::Skills
        } else {
            Self::Notes
        }
    }

    fn header(self) -> &'static str {
        match self {
            Self::Pinned => "### Pinned",
            Self::Skills => "### Skills & Procedures",
            Self::Notes => "### Corrections & Notes",
        }
    }

    fn cap(self) -> usize {
        match self {
            Self::Pinned => BUDGET_PINNED,
            Self::Skills => BUDGET_SKILLS,
            Self::Notes => BUDGET_NOTES,
        }
    }
}

fn format_line(item: &MemoryItem) -> String {
    let mut prefix = String::new();
    if !item.category.is_empty() {
        prefix.push_str(&format!("[{}] ", item.category));
    }
    if item.site.is_empty() {
        format!("- {prefix}{}", item.text)
    } else {
        format!("- {prefix}({}) {}", item.site, item.text)
    }
}

fn render_sections(buckets: &[(&'static str, &[String])]) -> String {
    let mut sections = Vec::new();
    for (header, lines) in buckets {
        if lines.is_empty() {
            continue;
        }
        let mut section = String::from(*header);
        section.push('\n');
        for line in *lines {
            section.push_str(line);
            section.push('\n');
        }
        sections.push(section);
    }
    sections.join("\n")
}

struct Candidate<'a> {
    item: &'a MemoryItem,
    score: f64,
    reason: String,
    bucket: Bucket,
    line: String,
}

pub fn select_for_prompt(
    all: &[MemoryItem],
    url: &str,
    goal: &str,
    now: u64,
) -> PromptMemorySelection {
    let page_host = sleep_site_key(url);
    let page_site = {
        let site = paths::site_of(url);
        if site.is_empty() && !page_host.is_empty() {
            paths::registrable_domain(&page_host)
        } else {
            site
        }
    };

    struct Eligible<'a> {
        item: &'a MemoryItem,
        domain_score: f64,
        domain_reason: &'static str,
        tf: HashMap<String, f64>,
        dl: f64,
    }

    let mut eligible = Vec::new();
    let mut total_dl = 0.0f64;

    for item in all {
        if item.disabled || (item.expires > 0 && item.expires <= now) {
            continue;
        }
        let item_site = clean_site(&item.site);
        let item_reg = paths::registrable_domain(&item_site);
        let (domain_score, domain_reason) = if item_site.is_empty() {
            (0.5, "global")
        } else if !page_host.is_empty() && item_site == page_host {
            (4.0, "exact host")
        } else if !page_site.is_empty() && (item_site == page_site || item_reg == page_site) {
            (2.5, "site match")
        } else if item.pinned {
            (0.0, "pinned")
        } else {
            continue;
        };

        let text_tokens = tokenize(&item.text);
        let trigger_tokens = tokenize(&item.trigger);
        let dl = text_tokens.len() as f64 + 2.0 * trigger_tokens.len() as f64;
        let mut tf: HashMap<String, f64> = HashMap::new();
        for tok in text_tokens {
            *tf.entry(tok).or_insert(0.0) += 1.0;
        }
        for tok in trigger_tokens {
            *tf.entry(tok).or_insert(0.0) += 2.0;
        }
        total_dl += dl;
        eligible.push(Eligible {
            item,
            domain_score,
            domain_reason,
            tf,
            dl,
        });
    }

    if eligible.is_empty() {
        return PromptMemorySelection {
            formatted: String::new(),
            items: Vec::new(),
            budget_used: 0,
            budget_max: PROMPT_BUDGET,
        };
    }

    let n = eligible.len() as f64;
    let avgdl = (total_dl / n).max(1.0);
    let query_tokens: Vec<String> = {
        let mut seen = HashSet::new();
        tokenize(goal)
            .into_iter()
            .filter(|tok| seen.insert(tok.clone()))
            .collect()
    };

    let mut df: HashMap<&str, f64> = HashMap::new();
    for q in &query_tokens {
        let count = eligible
            .iter()
            .filter(|doc| doc.tf.get(q.as_str()).copied().unwrap_or(0.0) > 0.0)
            .count() as f64;
        df.insert(q.as_str(), count);
    }

    const K1: f64 = 1.2;
    const B: f64 = 0.75;

    let mut candidates: Vec<Candidate<'_>> = eligible
        .into_iter()
        .map(|doc| {
            let mut bm25 = 0.0f64;
            for q in &query_tokens {
                let tf = doc.tf.get(q.as_str()).copied().unwrap_or(0.0);
                if tf <= 0.0 {
                    continue;
                }
                let doc_freq = df.get(q.as_str()).copied().unwrap_or(0.0);
                let idf = ((n - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0)
                    .ln()
                    .max(0.0);
                let norm = 1.0 - B + B * (doc.dl / avgdl);
                bm25 += idf * (tf * (K1 + 1.0)) / (tf + K1 * norm);
            }
            let bm25_weighted = bm25 * 2.5;
            let pin_bonus = if doc.item.pinned { 6.0 } else { 0.0 };
            let rating_bonus = (doc.item.rating as f64).clamp(-5.0, 5.0) * 0.6;
            let outcomes = doc.item.success_count + doc.item.fail_count;
            let win_bonus = if outcomes > 0 {
                let win_rate = (doc.item.success_count as f64 + 1.0) / (outcomes as f64 + 2.0);
                (win_rate - 0.5) * 3.0
            } else {
                0.0
            };
            let total_score =
                doc.domain_score + bm25_weighted + pin_bonus + rating_bonus + win_bonus;

            let mut reasons = Vec::new();
            if doc.item.pinned {
                reasons.push("pinned");
            }
            if doc.domain_reason != "pinned" {
                reasons.push(doc.domain_reason);
            }
            if bm25_weighted > 0.0 {
                reasons.push("goal match");
            }
            if rating_bonus > 0.0 || win_bonus > 0.2 {
                reasons.push("high quality");
            }

            Candidate {
                item: doc.item,
                score: total_score,
                reason: reasons.join(" + "),
                bucket: Bucket::of(doc.item),
                line: format_line(doc.item),
            }
        })
        .collect();

    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.item.created.cmp(&a.item.created))
            .then_with(|| a.item.id.cmp(&b.item.id))
    });

    let mut chosen = vec![false; candidates.len()];
    let mut pinned_lines: Vec<String> = Vec::new();
    let mut skill_lines: Vec<String> = Vec::new();
    let mut note_lines: Vec<String> = Vec::new();

    let bucket_section_len = |bucket: Bucket, lines: &[String]| -> usize {
        if lines.is_empty() {
            0
        } else {
            bucket.header().len() + 1 + lines.iter().map(|line| line.len() + 1).sum::<usize>()
        }
    };

    // Pass 1: allocate within each partition's dedicated budget.
    for (idx, candidate) in candidates.iter().enumerate() {
        let lines = match candidate.bucket {
            Bucket::Pinned => &mut pinned_lines,
            Bucket::Skills => &mut skill_lines,
            Bucket::Notes => &mut note_lines,
        };
        let extra = if lines.is_empty() {
            candidate.bucket.header().len() + 1 + candidate.line.len() + 1
        } else {
            candidate.line.len() + 1
        };
        if bucket_section_len(candidate.bucket, lines) + extra <= candidate.bucket.cap() {
            lines.push(candidate.line.clone());
            chosen[idx] = true;
        }
    }

    // Pass 2: roll over remaining PROMPT_BUDGET across unselected candidates by score.
    for (idx, candidate) in candidates.iter().enumerate() {
        if chosen[idx] {
            continue;
        }
        let mut test_pinned = pinned_lines.clone();
        let mut test_skills = skill_lines.clone();
        let mut test_notes = note_lines.clone();
        match candidate.bucket {
            Bucket::Pinned => test_pinned.push(candidate.line.clone()),
            Bucket::Skills => test_skills.push(candidate.line.clone()),
            Bucket::Notes => test_notes.push(candidate.line.clone()),
        }
        let rendered = render_sections(&[
            (Bucket::Pinned.header(), &test_pinned),
            (Bucket::Skills.header(), &test_skills),
            (Bucket::Notes.header(), &test_notes),
        ]);
        if rendered.len() <= PROMPT_BUDGET {
            pinned_lines = test_pinned;
            skill_lines = test_skills;
            note_lines = test_notes;
            chosen[idx] = true;
        }
    }

    let formatted = render_sections(&[
        (Bucket::Pinned.header(), &pinned_lines),
        (Bucket::Skills.header(), &skill_lines),
        (Bucket::Notes.header(), &note_lines),
    ]);
    let budget_used = formatted.len();

    let items = candidates
        .into_iter()
        .enumerate()
        .filter(|(idx, _)| chosen[*idx])
        .map(|(_, candidate)| InjectedMemoryRef {
            id: candidate.item.id.clone(),
            category: candidate.item.category.clone(),
            site: candidate.item.site.clone(),
            text: candidate.item.text.clone(),
            score: (candidate.score * 100.0).round() / 100.0,
            reason: candidate.reason,
        })
        .collect();

    PromptMemorySelection {
        formatted,
        items,
        budget_used,
        budget_max: PROMPT_BUDGET,
    }
}

pub fn retrieve_for_prompt(app: &AppHandle, url: &str, goal: &str) -> PromptMemorySelection {
    let all = list(app);
    select_for_prompt(&all, url, goal, now_ms())
}

/// Pinned notes and notes for the page's site, for the agent's instructions.
pub fn for_prompt(app: &AppHandle, url: &str) -> String {
    retrieve_for_prompt(app, url, "").formatted
}

pub fn describe(item: &MemoryItem) -> String {
    let mut out = format!("[{}] {}", item.id, item.text);
    if !item.category.is_empty() {
        out.push_str(&format!(" ({})", item.category));
    }
    if !item.site.is_empty() {
        out.push_str(&format!(" (site: {})", item.site));
    }
    if !item.source_url.is_empty() {
        out.push_str(&format!(" (from: {})", item.source_url));
    }
    if item.pinned {
        out.push_str(" (pinned)");
    }
    if item.expires > 0 {
        out.push_str(&format!(" (expires: {})", item.expires));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(id: &str, category: &str, site: &str, text: &str) -> MemoryItem {
        MemoryItem {
            id: id.into(),
            category: category.into(),
            site: site.into(),
            text: text.into(),
            created: 1_000,
            ..MemoryItem::default()
        }
    }

    #[test]
    fn scores_prefer_matching_words() {
        let item = MemoryItem {
            text: "The user's shoe size is 44".into(),
            ..MemoryItem::default()
        };
        assert!(score(&item, &words("shoe size"), "") > score(&item, &words("hotel"), ""));
        let empty: Store = serde_json::from_str("{}").expect("parse");
        assert!(empty.items.is_empty());
    }

    #[test]
    fn bm25_matches_goal_and_weights_triggers_higher() {
        let mut trigger_match = mem("m1", "skill", "github.com", "Use the keyboard shortcut");
        trigger_match.trigger = "pull request review".into();
        let text_only = mem(
            "m2",
            "skill",
            "github.com",
            "Open the pull request review tab",
        );
        let unrelated = mem(
            "m3",
            "skill",
            "github.com",
            "Check billing invoice settings",
        );
        let all = vec![unrelated, text_only, trigger_match];
        let sel = select_for_prompt(
            &all,
            "https://github.com/org/repo",
            "review pull request",
            2_000,
        );
        assert_eq!(sel.items.len(), 3);
        assert_eq!(sel.items[0].id, "m1");
        assert!(sel.items[0].score > sel.items[1].score);
        assert!(sel.items[1].score > sel.items[2].score);
    }

    #[test]
    fn domain_hierarchy_and_exclusion() {
        let exact = mem("exact", "fact", "gist.github.com", "Gist host note");
        let site = mem("site", "fact", "github.com", "GitHub registrable site note");
        let global = mem("global", "fact", "", "Global note");
        let other = mem("other", "fact", "amazon.com", "Amazon note");
        let mut other_pinned = mem("pinned_other", "fact", "amazon.com", "Pinned Amazon note");
        other_pinned.pinned = true;

        let all = vec![other, global, site, exact, other_pinned];
        let sel = select_for_prompt(&all, "https://gist.github.com/user/123", "", 2_000);
        let ids: Vec<&str> = sel.items.iter().map(|i| i.id.as_str()).collect();
        assert!(!ids.contains(&"other"));
        assert!(ids.contains(&"pinned_other"));
        assert_eq!(ids, vec!["pinned_other", "exact", "site", "global"]);
    }

    #[test]
    fn filters_disabled_and_expired_items() {
        let mut disabled = mem("d", "fact", "", "Disabled note");
        disabled.disabled = true;
        let mut expired = mem("e", "fact", "", "Expired note");
        expired.expires = 1_500;
        let active = mem("a", "fact", "", "Active note");
        let sel = select_for_prompt(
            &[disabled, expired, active],
            "https://example.com",
            "",
            2_000,
        );
        assert_eq!(sel.items.len(), 1);
        assert_eq!(sel.items[0].id, "a");
    }

    #[test]
    fn partitioned_budget_and_rollover() {
        let mut all = Vec::new();
        for i in 0..8 {
            let mut p = mem(&format!("p{i}"), "fact", "", &"p".repeat(300));
            p.pinned = true;
            p.created = 100 + i as u64;
            all.push(p);
        }
        for i in 0..8 {
            let mut s = mem(&format!("s{i}"), "skill", "", &"s".repeat(300));
            s.created = 100 + i as u64;
            all.push(s);
        }
        for i in 0..8 {
            let mut c = mem(&format!("c{i}"), "correction", "", &"c".repeat(300));
            c.created = 100 + i as u64;
            all.push(c);
        }
        let sel = select_for_prompt(&all, "https://example.com", "", 2_000);
        assert!(sel.budget_used <= PROMPT_BUDGET);
        assert_eq!(sel.budget_max, PROMPT_BUDGET);
        assert!(sel.formatted.contains("### Pinned"));
        assert!(sel.formatted.contains("### Skills & Procedures"));
        assert!(sel.formatted.contains("### Corrections & Notes"));
        assert!(sel.items.iter().any(|i| i.id.starts_with('p')));
        assert!(sel.items.iter().any(|i| i.id.starts_with('s')));
        assert!(sel.items.iter().any(|i| i.id.starts_with('c')));
    }

    #[test]
    fn legacy_memory_json_deserializes_cleanly() {
        let json = r#"{"items":[{"id":"m1","text":"Dark mode","site":"example.com","pinned":true,"created":42,"category":"preference"}]}"#;
        let store: Store = serde_json::from_str(json).expect("legacy parse");
        assert_eq!(store.items.len(), 1);
        let item = &store.items[0];
        assert_eq!(item.id, "m1");
        assert!(item.pinned);
        assert!(!item.disabled);
        assert_eq!(item.rating, 0);
        assert_eq!(item.success_count, 0);
        assert_eq!(item.fail_count, 0);
        assert!(item.trigger.is_empty());
        assert!(item.source.is_empty());
    }
}
