use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::{files, history, paths, settings, tabs, webview2};

const FILE: &str = "history-text.json";
const MAX_CHARS: usize = 16_000;
const MAX_HITS: usize = 50;

const TEXT_SCRIPT: &str = r#"(() => {
  const text = document.body && document.body.innerText ? document.body.innerText : "";
  return text.slice(0, 16000);
})()"#;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryHit {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visited: u64,
    pub snippet: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextEntry {
    url: String,
    text: String,
    hash: String,
    indexed_at: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextIndex {
    entries: Vec<TextEntry>,
}

struct Job {
    app: AppHandle,
    tab_id: u32,
    url: String,
}

/// Page text kept in memory so a search does not re-read the file or lowercase every body.
struct CachedEntry {
    text: String,
    folded: String,
    hash: String,
    indexed_at: u64,
}

struct Cache {
    path: PathBuf,
    /// Newest first. The same order `history-text.json` is written in.
    order: Vec<String>,
    entries: HashMap<String, CachedEntry>,
}

static QUEUE: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());
static WORKER: Mutex<bool> = Mutex::new(false);
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub fn queue(app: &AppHandle, tab_id: u32, url: &str) {
    if !settings::get(app).index_page_text || !history::tracked(url) {
        return;
    }
    let url = url.to_string();
    {
        let mut queue = QUEUE.lock().unwrap_or_else(|error| error.into_inner());
        queue.retain(|job| job.tab_id != tab_id);
        queue.push_back(Job {
            app: app.clone(),
            tab_id,
            url,
        });
    }
    let mut started = WORKER.lock().unwrap_or_else(|error| error.into_inner());
    if *started {
        return;
    }
    *started = true;
    thread::Builder::new()
        .name("history-index".into())
        .spawn(|| {
            loop {
                let job = {
                    let mut queue = QUEUE.lock().unwrap_or_else(|error| error.into_inner());
                    queue.pop_front()
                };
                let Some(job) = job else {
                    thread::sleep(Duration::from_millis(300));
                    continue;
                };
                index_job(job);
            }
        })
        .ok();
}

fn index_job(job: Job) {
    if !settings::get(&job.app).index_page_text {
        return;
    }
    let still = tabs::snapshot(&job.app).tabs.into_iter().any(|tab| {
        tab.id == job.tab_id
            && !tab.ephemeral
            && paths::pin_key(&tab.url) == paths::pin_key(&job.url)
    });
    if !still {
        return;
    }
    let Some(webview) = tabs::page_view(&job.app, job.tab_id) else {
        return;
    };
    let Ok(value) = webview2::evaluate(
        &webview,
        TEXT_SCRIPT,
        Duration::from_secs(8),
        "Could not read the page text.",
    ) else {
        return;
    };
    let Value::String(text) = value else {
        return;
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.trim().is_empty() {
        return;
    }
    let text: String = text.chars().take(MAX_CHARS).collect();
    remember(&job.app, &job.url, &text);
}

fn remember(app: &AppHandle, url: &str, text: &str) {
    let key = paths::pin_key(url);
    let hash = digest(text);
    with_cache(app, |cache| {
        if let Some(entry) = cache.entries.get_mut(&key) {
            if entry.hash == hash {
                return;
            }
            entry.folded = text.to_lowercase();
            entry.text = text.to_string();
            entry.hash = hash;
            entry.indexed_at = now_ms();
        } else {
            cache.order.insert(0, key.clone());
            cache.entries.insert(
                key,
                CachedEntry {
                    folded: text.to_lowercase(),
                    text: text.to_string(),
                    hash,
                    indexed_at: now_ms(),
                },
            );
        }
        let live: HashSet<String> = history::list(app)
            .iter()
            .map(|item| paths::pin_key(&item.url))
            .collect();
        cache.order.retain(|item| live.contains(item));
        cache.order.truncate(2000);
        let kept: HashSet<&str> = cache.order.iter().map(String::as_str).collect();
        cache.entries.retain(|url, _| kept.contains(url.as_str()));
        let _ = save_cache(cache);
    });
}

pub fn forget(app: &AppHandle, url: &str) {
    let key = paths::pin_key(url);
    with_cache(app, |cache| {
        if cache.entries.remove(&key).is_none() {
            return;
        }
        cache.order.retain(|item| item != &key);
        let _ = save_cache(cache);
    });
}

pub fn clear(app: &AppHandle) {
    with_cache(app, |cache| {
        cache.entries.clear();
        cache.order.clear();
        let _ = save_cache(cache);
    });
}

pub fn search(app: &AppHandle, query: &str) -> Vec<HistoryHit> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    with_cache(app, |cache| {
        let mut hits = Vec::new();
        for item in history::list(app) {
            let page = cache.entries.get(&paths::pin_key(&item.url));
            let title_match = contains_folded(&item.title, &needle);
            let url_match = contains_folded(&item.url, &needle);
            let text_match = page.is_some_and(|entry| entry.folded.contains(&needle));
            if !title_match && !url_match && !text_match {
                continue;
            }
            let rank = if title_match {
                0
            } else if url_match {
                1
            } else {
                2
            };
            let excerpt = if text_match {
                page.map(|entry| snippet_from(entry, &needle))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            hits.push((
                rank,
                HistoryHit {
                    id: item.id,
                    url: item.url,
                    title: item.title,
                    visit_count: item.visit_count,
                    last_visited: item.last_visited,
                    snippet: excerpt,
                },
            ));
        }
        hits.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(right.1.last_visited.cmp(&left.1.last_visited))
        });
        hits.truncate(MAX_HITS);
        hits.into_iter().map(|(_, hit)| hit).collect()
    })
}

pub(crate) fn snippet(text: &str, needle: &str) -> String {
    let lower = text.to_lowercase();
    let needle = needle.to_lowercase();
    let Some(pos) = lower.find(&needle) else {
        return String::new();
    };
    excerpt(text, pos, needle.len())
}

fn snippet_from(entry: &CachedEntry, needle_lower: &str) -> String {
    if entry.folded.len() == entry.text.len() {
        let Some(pos) = entry.folded.find(needle_lower) else {
            return String::new();
        };
        return excerpt(&entry.text, pos, needle_lower.len());
    }
    snippet(&entry.text, needle_lower)
}

fn excerpt(text: &str, pos: usize, needle_len: usize) -> String {
    let start = text.floor_char_boundary(pos.saturating_sub(60));
    let end = text.ceil_char_boundary((pos + needle_len + 80).min(text.len()));
    let mut excerpt = text[start..end].replace(['\n', '\r', '\t'], " ");
    if start > 0 {
        excerpt.insert(0, '…');
    }
    if end < text.len() {
        excerpt.push('…');
    }
    excerpt
}

/// Title and address matching. Page bodies use the folded text stored on the entry.
fn contains_folded(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return false;
    }
    if haystack.is_ascii() {
        return find_ascii(haystack.as_bytes(), needle_lower.as_bytes()).is_some();
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn find_ascii(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    'next: for start in 0..=last {
        for (offset, expected) in needle.iter().enumerate() {
            let found = haystack[start + offset];
            let folded = if found.is_ascii_uppercase() {
                found.to_ascii_lowercase()
            } else {
                found
            };
            if folded != *expected {
                continue 'next;
            }
        }
        return Some(start);
    }
    None
}

fn with_cache<T>(app: &AppHandle, body: impl FnOnce(&mut Cache) -> T) -> T {
    let path = paths::data_file(app, FILE);
    let mut guard = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if guard.as_ref().is_none_or(|cache| cache.path != path) {
        *guard = Some(read_cache(&path));
    }
    let cache = guard.as_mut().expect("history text cache");
    body(cache)
}

fn read_cache(path: &std::path::Path) -> Cache {
    let index: TextIndex = files::read_json(path);
    let mut cache = Cache {
        path: path.to_path_buf(),
        order: Vec::new(),
        entries: HashMap::new(),
    };
    for entry in index.entries {
        if cache.entries.contains_key(&entry.url) {
            continue;
        }
        cache.order.push(entry.url.clone());
        cache.entries.insert(
            entry.url,
            CachedEntry {
                folded: entry.text.to_lowercase(),
                text: entry.text,
                hash: entry.hash,
                indexed_at: entry.indexed_at,
            },
        );
    }
    cache
}

/// Folds the other computer's page text into this profile's index. The newer `indexed_at` wins.
pub fn merge_copy(app: &AppHandle, canonical: &Path, copy: &Path) -> Result<(), String> {
    let incoming = read_index(copy)?;
    write_index(app, canonical, incoming, true)
}

/// Replaces the profile index with the numbered copy, including the copy kept in memory.
pub fn replace_copy(app: &AppHandle, canonical: &Path, copy: &Path) -> Result<(), String> {
    let incoming = read_index(copy)?;
    write_index(app, canonical, incoming, false)
}

/// The numbered file was renamed onto the real path. Reload it so the next index does not
/// write an empty cache over that file.
pub fn reload_text(app: &AppHandle, canonical: &Path) {
    if !same_text_file(app, canonical) {
        return;
    }
    let mut guard = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    *guard = Some(read_cache(canonical));
}

fn write_index(
    app: &AppHandle,
    canonical: &Path,
    incoming: TextIndex,
    merge: bool,
) -> Result<(), String> {
    if same_text_file(app, canonical) {
        return with_cache(app, |cache| {
            let mut entries = if merge {
                cache_entries(cache)
            } else {
                Vec::new()
            };
            if merge {
                merge_text_entries(&mut entries, &incoming.entries);
            } else {
                entries = incoming.entries;
            }
            replace_cache_entries(cache, entries);
            save_cache(cache)
        });
    }
    let mut entries = if merge {
        read_index(canonical)?.entries
    } else {
        Vec::new()
    };
    if merge {
        merge_text_entries(&mut entries, &incoming.entries);
    } else {
        entries = incoming.entries;
    }
    files::write_json(canonical, &TextIndex { entries })
}

fn same_text_file(app: &AppHandle, canonical: &Path) -> bool {
    let active = paths::data_file(app, FILE);
    active == canonical
        || active
            .to_string_lossy()
            .eq_ignore_ascii_case(&canonical.to_string_lossy())
}

fn read_index(path: &Path) -> Result<TextIndex, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))
}

fn cache_entries(cache: &Cache) -> Vec<TextEntry> {
    cache
        .order
        .iter()
        .filter_map(|url| {
            let entry = cache.entries.get(url)?;
            Some(TextEntry {
                url: url.clone(),
                text: entry.text.clone(),
                hash: entry.hash.clone(),
                indexed_at: entry.indexed_at,
            })
        })
        .collect()
}

fn replace_cache_entries(cache: &mut Cache, entries: Vec<TextEntry>) {
    cache.order.clear();
    cache.entries.clear();
    for entry in entries {
        if cache.entries.contains_key(&entry.url) {
            continue;
        }
        cache.order.push(entry.url.clone());
        cache.entries.insert(
            entry.url,
            CachedEntry {
                folded: entry.text.to_lowercase(),
                text: entry.text,
                hash: entry.hash,
                indexed_at: entry.indexed_at,
            },
        );
    }
}

/// Keeps the newer page text for each address. The result is newest first.
fn merge_text_entries(current: &mut Vec<TextEntry>, incoming: &[TextEntry]) {
    for entry in incoming {
        if let Some(slot) = current.iter_mut().find(|item| item.url == entry.url) {
            if entry.indexed_at > slot.indexed_at {
                *slot = entry.clone();
            }
        } else {
            current.push(entry.clone());
        }
    }
    current.sort_by(|left, right| {
        right
            .indexed_at
            .cmp(&left.indexed_at)
            .then_with(|| left.url.cmp(&right.url))
    });
}

fn save_cache(cache: &Cache) -> Result<(), String> {
    let index = TextIndex {
        entries: cache
            .order
            .iter()
            .filter_map(|url| {
                let entry = cache.entries.get(url)?;
                Some(TextEntry {
                    url: url.clone(),
                    text: entry.text.clone(),
                    hash: entry.hash.clone(),
                    indexed_at: entry.indexed_at,
                })
            })
            .collect(),
    };
    files::write_json(&cache.path, &index)
}

fn digest(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippet_shows_the_words_around_the_match() {
        let text = "The quick brown fox jumps over the lazy dog near the river bank.";
        let excerpt = snippet(text, "lazy");
        assert!(excerpt.contains("lazy"));
        assert!(excerpt.starts_with('…') || excerpt.contains("quick"));
    }

    #[test]
    fn a_missing_word_has_no_snippet() {
        assert!(snippet("nothing to see", "zebra").is_empty());
    }

    #[test]
    fn ascii_search_ignores_case() {
        assert_eq!(find_ascii(b"Hello World", b"world"), Some(6));
        assert_eq!(find_ascii(b"Hello", b"world"), None);
        assert!(contains_folded("GitHub", "github"));
        assert!(!contains_folded("GitHub", "zebra"));
    }

    #[test]
    fn a_folded_body_matches_without_folding_it_again() {
        let entry = CachedEntry {
            text: "The Lazy fox".into(),
            folded: "the lazy fox".into(),
            hash: String::new(),
            indexed_at: 0,
        };
        assert_eq!(snippet_from(&entry, "lazy"), "The Lazy fox");
        assert!(entry.folded.contains("lazy"));
    }

    fn entry(url: &str, text: &str, indexed_at: u64) -> TextEntry {
        TextEntry {
            url: url.into(),
            text: text.into(),
            hash: url.into(),
            indexed_at,
        }
    }

    #[test]
    fn merged_page_text_keeps_the_newer_copy_of_each_address() {
        let mut current = vec![
            entry("https://example.com/a", "older", 10),
            entry("https://example.com/b", "local", 40),
        ];
        let incoming = vec![
            entry("https://example.com/a", "newer", 30),
            entry("https://example.com/c", "other", 20),
        ];
        merge_text_entries(&mut current, &incoming);
        assert_eq!(current[0].url, "https://example.com/b");
        assert_eq!(current[1].text, "newer");
        assert_eq!(current[2].url, "https://example.com/c");
    }
}
