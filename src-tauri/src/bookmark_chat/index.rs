use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::bookmarks::{BookmarkNode, BookmarkTree};

struct Link<'a> {
    title: &'a str,
    url: &'a str,
    folder: usize,
    title_lower: String,
    url_lower: String,
}

struct Folder<'a> {
    id: &'a str,
    path: String,
    lower: String,
    links: std::ops::Range<usize>,
}

#[derive(Default)]
pub(super) struct Index<'a> {
    links: Vec<Link<'a>>,
    folders: Vec<Folder<'a>>,
    seen: HashSet<usize>,
}

impl<'a> Index<'a> {
    pub fn new(tree: &'a BookmarkTree) -> Self {
        let mut index = Self::default();
        for root in [&tree.bar, &tree.other] {
            index.visit(root, root.title.clone());
        }
        index
    }

    fn visit(&mut self, node: &'a BookmarkNode, path: String) {
        let folder = self.folders.len();
        self.folders.push(Folder {
            id: &node.id,
            lower: path.to_lowercase(),
            path,
            links: self.links.len()..self.links.len(),
        });
        for child in node.children.iter().flatten().filter(|c| !c.separator) {
            if let Some(url) = &child.url {
                self.links.push(Link {
                    title: &child.title,
                    url,
                    folder,
                    title_lower: child.title.to_lowercase(),
                    url_lower: url.to_lowercase(),
                });
            } else {
                self.visit(
                    child,
                    format!("{} / {}", self.folders[folder].path, child.title),
                );
            }
        }
        self.folders[folder].links.end = self.links.len();
    }

    pub fn result_count(&self) -> usize {
        self.seen.len()
    }

    pub fn fallback(&mut self, question: &str) -> Value {
        let lower = question.to_lowercase();
        let words: Vec<_> = lower
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|word| {
                !matches!(
                    *word,
                    "" | "i"
                        | "a"
                        | "an"
                        | "my"
                        | "me"
                        | "the"
                        | "for"
                        | "and"
                        | "or"
                        | "of"
                        | "in"
                        | "on"
                        | "do"
                        | "to"
                        | "have"
                        | "can"
                        | "you"
                        | "find"
                        | "show"
                        | "where"
                        | "what"
                        | "is"
                        | "are"
                        | "about"
                        | "bookmarks"
                        | "bookmark"
                )
            })
            .take(16)
            .collect();
        let matches = if words.contains(&"duplicates") {
            self.run("find_duplicates", &Value::Null)
        } else if words.is_empty() {
            Value::Null
        } else {
            self.run("search_bookmarks", &json!({"query":words.join(" ")}))
        };
        json!({"stats": self.stats(), "matches":matches})
    }

    pub fn stats(&self) -> Value {
        let domains: HashSet<_> = self
            .links
            .iter()
            .filter_map(|link| {
                url::Url::parse(link.url)
                    .ok()?
                    .host_str()
                    .map(str::to_owned)
            })
            .collect();
        json!({"bookmarks": self.links.len(), "folders": self.folders.len() - 2, "domains": domains.len()})
    }

    fn search(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let terms: HashSet<_> = query.split_whitespace().take(16).collect();
        let mut ranked = Vec::new();
        for (i, link) in self.links.iter().enumerate() {
            let folder = &self.folders[link.folder].lower;
            let mut score = 0;
            for &term in &terms {
                score += if link.title_lower == term {
                    12
                } else if link.title_lower.contains(term) {
                    8
                } else if link.url_lower.contains(term) {
                    6
                } else if folder.contains(term) {
                    5
                } else if term.chars().count() >= 5
                    && link
                        .title_lower
                        .split_whitespace()
                        .any(|word| one_edit_apart(word, term))
                {
                    2
                } else {
                    0
                };
            }
            if score > 0 {
                if link.title_lower.contains(&query) || link.url_lower.contains(&query) {
                    score += 20;
                }
                ranked.push((std::cmp::Reverse(score), i));
            }
        }
        ranked.sort_unstable();
        ranked.into_iter().map(|(_, i)| i).collect()
    }

    pub fn run(&mut self, name: &str, args: &Value) -> Value {
        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        let indices = match name {
            "get_bookmark_stats" => return self.stats(),
            "list_folders" => {
                let folders = self.folders.iter().skip(offset).map(
                    |f| json!({"id": f.id, "path": clip(&f.path, 300), "bookmarks": f.links.len()}),
                );
                return page(folders, offset, self.folders.len());
            }
            "get_folder" => {
                let Some(folder) = self
                    .folders
                    .iter()
                    .find(|f| Some(f.id) == args["id"].as_str())
                else {
                    return json!({"error":"Unknown folder id. Use list_folders."});
                };
                folder.links.clone().collect()
            }
            "find_duplicates" => {
                let mut counts = HashMap::new();
                for link in &self.links {
                    *counts.entry(link.url).or_insert(0usize) += 1;
                }
                self.links
                    .iter()
                    .enumerate()
                    .filter_map(|(i, link)| (counts[link.url] > 1).then_some(i))
                    .collect()
            }
            "search_bookmarks" => {
                let query = args["query"].as_str().unwrap_or("").trim();
                if query.is_empty() || query.len() > 512 {
                    return json!({"error":"Provide a short, nonempty query."});
                }
                self.search(query)
            }
            _ => return json!({"error":"Unknown bookmark tool"}),
        };
        let rows = indices.iter().skip(offset).map(|&i| {
            let link = &self.links[i];
            json!({"title": clip(link.title, 200), "url": clip(link.url, 768),
                   "folder": clip(&self.folders[link.folder].path, 300)})
        });
        let result = page(rows, offset, indices.len());
        let returned = result["items"].as_array().unwrap().len();
        self.seen.extend(indices.iter().skip(offset).take(returned));
        result
    }
}

fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn page(rows: impl Iterator<Item = Value>, offset: usize, total: usize) -> Value {
    let mut items = Vec::new();
    let mut bytes = 0;
    for row in rows.take(20) {
        bytes += row.to_string().len();
        if bytes > 6000 && !items.is_empty() {
            break;
        }
        items.push(row);
    }
    let next = offset + items.len();
    json!({"total": total, "items": items, "nextOffset": (next < total).then_some(next)})
}

// One insertion, deletion or substitution in a title word.
fn one_edit_apart(a: &str, b: &str) -> bool {
    let mut left = a.chars();
    let mut right = b.chars();
    loop {
        let (x, y) = (left.next(), right.next());
        if x != y {
            return left.clone().eq(right.clone())
                || left.clone().eq(y.into_iter().chain(right.clone()))
                || right.eq(x.into_iter().chain(left));
        }
        if x.is_none() {
            return true;
        }
    }
}
