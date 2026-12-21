use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::{bookmarks, file_lock, files, history, history_index, paths, profiles, settings};

const WATCHED: &[&str] = &[
    "bookmarks.json",
    "history.json",
    "settings.json",
    "profiles.json",
];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflict {
    pub id: String,
    pub path: String,
    pub label: String,
    pub time: u64,
    pub summary: String,
    pub can_merge: bool,
    /// Numbered extra such as `history-text(1).json`. Empty for an edit conflict.
    pub copy: String,
    /// True when the extra file matches the real file, so cleanup only deletes the extra.
    pub identical: bool,
    /// False when the numbered file is the only copy left.
    pub canonical_present: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncStamp {
    revision: u64,
    machine_id: String,
    base_revision: u64,
    /// When this computer wrote the file. A shared folder's revision counters diverge, so a
    /// later edit from the other computer is recognized by this time.
    #[serde(default)]
    written_at: u64,
}

impl Default for SyncStamp {
    fn default() -> Self {
        Self {
            revision: 0,
            machine_id: String::new(),
            base_revision: 0,
            written_at: 0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerRow {
    hash: String,
    revision: u64,
    machine_id: String,
    base_revision: u64,
    #[serde(default)]
    written_at: u64,
    #[serde(default)]
    inflight: bool,
}

/// What `store` did with the shared file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncWrite {
    /// The file now contains this save.
    Stored,
    /// A newer copy from the other computer was kept. Read the file back.
    KeptDisk,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct LedgerFile {
    files: BTreeMap<String, LedgerRow>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConflictItem {
    id: String,
    /// Profile file this conflict is about, relative to the data root.
    path: String,
    /// Cloud conflict copy, relative to the data root. Empty when this computer detected the edit.
    cloud: String,
    ours: Value,
    theirs: Value,
    base: Value,
    time: u64,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ConflictStore {
    items: Vec<ConflictItem>,
}

struct DiskDoc {
    bytes: Vec<u8>,
    content: Value,
    stamp: SyncStamp,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryDoc {
    items: Vec<history::HistoryItem>,
}

static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Last extra-copy set published to the UI. A scan emits again only when this changes.
static OVERLAP_SIGNATURE: Mutex<String> = Mutex::new(String::new());

/// Held while the ledger, the conflict list or `sync-base` is read or written. Every profile
/// process on this computer shares those files, so the gate is machine-wide.
struct Gate {
    _machine: Option<file_lock::FileLock>,
    _local: std::sync::MutexGuard<'static, ()>,
}

fn gate() -> Gate {
    static LOCK: Mutex<()> = Mutex::new(());
    let local = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let machine = file_lock::named("sync-gate")
        .inspect_err(|error| eprintln!("sync gate: {error}"))
        .ok();
    Gate {
        _machine: machine,
        _local: local,
    }
}

/// A reload that did not finish should not keep blocking the next save.
pub fn prepare(app: &AppHandle) {
    let _guard = gate();
    let mut ledger = load_ledger(app);
    let mut changed = false;
    for row in ledger.files.values_mut() {
        if row.inflight {
            row.inflight = false;
            changed = true;
        }
    }
    if changed {
        let _ = save_ledger(app, &ledger);
    }
    pending().clear();
}

/// Records the file currently on disk as this computer's base. A later edit from that base is not a conflict.
pub fn note(app: &AppHandle, path: &Path) {
    let Some(key) = relative_key(app, path) else {
        return;
    };
    let _guard = gate();
    let mut ledger = load_ledger(app);
    if ledger.files.contains_key(&key) {
        return;
    }
    if let Some(disk) = read_doc(path) {
        let machine = machine_id(app);
        save_base(app, &key, &disk.bytes);
        ledger.files.insert(key, row_from(&disk, &machine));
        let _ = save_ledger(app, &ledger);
    }
}

/// The sync folder changed. The files now on disk are the base, and earlier conflicts no longer apply.
pub fn rebase(app: &AppHandle) {
    let _guard = gate();
    let mut ledger = LedgerFile::default();
    let machine = machine_id(app);
    for path in watched_paths(app) {
        let Some(key) = relative_key(app, &path) else {
            continue;
        };
        if let Some(disk) = read_doc(&path) {
            save_base(app, &key, &disk.bytes);
            ledger.files.insert(key, row_from(&disk, &machine));
        }
    }
    let _ = save_ledger(app, &ledger);
    let _ = save_conflicts(app, &ConflictStore::default());
    pending().clear();
    publish(app, &[]);
}

/// Writes a watched profile file, or folds this save onto a newer copy from the other computer.
pub fn store(app: &AppHandle, path: &Path, value: &impl Serialize) -> Result<SyncWrite, String> {
    let Some(key) = relative_key(app, path) else {
        return files::write_json(path, value).map(|_| SyncWrite::Stored);
    };
    let content = content_of(value)?;
    let new_hash = content_hash(&content);
    let _guard = gate();
    let syncing = paths::storage_root().is_some();
    let machine = machine_id(app);
    let mut ledger = load_ledger(app);
    let mut conflicts = load_conflicts(app);
    let disk = read_doc_checked(path)?;

    let settings_file = key.ends_with("settings.json");
    if let Some(index) = conflicts
        .items
        .iter()
        .position(|item| item.path == key && item.cloud.is_empty())
    {
        if syncing {
            if settings_file && let Some(disk) = &disk {
                let base = conflicts.items[index].base.clone();
                conflicts.items.remove(index);
                save_conflicts(app, &conflicts)?;
                publish(app, &conflicts.items);
                return finish_merge(
                    app,
                    path,
                    &key,
                    &content,
                    disk,
                    &base,
                    &mut ledger,
                    &machine,
                );
            }
            if let Some(item) = conflicts.items.get_mut(index) {
                item.ours = content;
                item.time = now_ms();
            }
            save_conflicts(app, &conflicts)?;
            publish(app, &conflicts.items);
            return Ok(SyncWrite::Stored);
        }
        conflicts
            .items
            .retain(|item| item.path != key || !item.cloud.is_empty());
        save_conflicts(app, &conflicts)?;
    }

    if syncing && ledger.files.get(&key).is_some_and(|row| row.inflight) {
        hold(
            &mut conflicts,
            app,
            &key,
            "",
            &content,
            disk.as_ref(),
            &ledger,
        )?;
        if let Some(row) = ledger.files.get_mut(&key) {
            row.inflight = false;
        }
        let _ = save_ledger(app, &ledger);
        pending().retain(|item| item != &key);
        save_conflicts(app, &conflicts)?;
        publish(app, &conflicts.items);
        return Ok(SyncWrite::Stored);
    }

    let disk_hash = disk.as_ref().map(|doc| content_hash(&doc.content));
    if disk_hash.as_deref() == Some(new_hash.as_str()) {
        if let Some(disk) = disk {
            ledger.files.insert(key, row_from(&disk, &machine));
            let _ = save_ledger(app, &ledger);
        }
        return Ok(SyncWrite::Stored);
    }

    let row = ledger.files.get(&key).cloned();
    let disk_rev = disk.as_ref().map(|doc| doc.stamp.revision).unwrap_or(0);
    let newer_disk = disk.as_ref().is_some_and(|disk| {
        disk.stamp.revision > row.as_ref().map(|row| row.revision).unwrap_or(0)
            || row.as_ref().is_some_and(|row| remote_is_newer(disk, row))
    });
    if syncing
        && settings_file
        && newer_disk
        && let Some(disk) = &disk
    {
        let base = read_base_value(app, &key).unwrap_or_else(|| disk.content.clone());
        return finish_merge(
            app,
            path,
            &key,
            &content,
            disk,
            &base,
            &mut ledger,
            &machine,
        );
    }
    let diverged = syncing
        && disk.is_some()
        && match &row {
            Some(row) => {
                disk_hash.as_deref() != Some(row.hash.as_str()) && disk_rev >= row.revision
            }
            None => true,
        };
    if diverged {
        hold(
            &mut conflicts,
            app,
            &key,
            "",
            &content,
            disk.as_ref(),
            &ledger,
        )?;
        save_conflicts(app, &conflicts)?;
        publish(app, &conflicts.items);
        return Ok(SyncWrite::Stored);
    }

    let parent = row.as_ref().map(|row| row.revision).unwrap_or(disk_rev);
    let stamp = SyncStamp {
        revision: parent.saturating_add(1).max(1),
        machine_id: machine,
        base_revision: disk_rev,
        written_at: now_ms(),
    };
    let bytes = write_stamped(path, &content, &stamp)?;
    save_base(app, &key, &bytes);
    ledger.files.insert(
        key,
        LedgerRow {
            hash: new_hash,
            revision: stamp.revision,
            machine_id: stamp.machine_id.clone(),
            base_revision: stamp.base_revision,
            written_at: stamp.written_at,
            inflight: false,
        },
    );
    save_ledger(app, &ledger)?;
    Ok(SyncWrite::Stored)
}

/// Folds this computer's edits onto a newer shared file. Fields it did not change, including
/// theme, stay as the other computer wrote them.
fn finish_merge(
    app: &AppHandle,
    path: &Path,
    key: &str,
    content: &Value,
    disk: &DiskDoc,
    base: &Value,
    ledger: &mut LedgerFile,
    machine: &str,
) -> Result<SyncWrite, String> {
    if shared_eq(content, base) {
        ledger
            .files
            .insert(key.to_string(), row_from(disk, machine));
        save_ledger(app, ledger)?;
        return Ok(SyncWrite::KeptDisk);
    }
    let mut merged = disk.content.clone();
    overlay_shared_edits(base, content, &mut merged);
    copy_machine_local(content, &mut merged);
    if shared_eq(&merged, &disk.content) {
        ledger
            .files
            .insert(key.to_string(), row_from(disk, machine));
        save_ledger(app, ledger)?;
        return Ok(SyncWrite::KeptDisk);
    }
    let parent = disk
        .stamp
        .revision
        .max(ledger.files.get(key).map(|row| row.revision).unwrap_or(0));
    let stamp = SyncStamp {
        revision: parent.saturating_add(1).max(1),
        machine_id: machine.to_string(),
        base_revision: disk.stamp.revision,
        written_at: now_ms(),
    };
    let bytes = write_stamped(path, &merged, &stamp)?;
    save_base(app, key, &bytes);
    ledger.files.insert(
        key.to_string(),
        LedgerRow {
            hash: content_hash(&merged),
            revision: stamp.revision,
            machine_id: stamp.machine_id,
            base_revision: stamp.base_revision,
            written_at: stamp.written_at,
            inflight: false,
        },
    );
    save_ledger(app, ledger)?;
    Ok(SyncWrite::Stored)
}

fn hold(
    conflicts: &mut ConflictStore,
    app: &AppHandle,
    key: &str,
    cloud: &str,
    ours: &Value,
    disk: Option<&DiskDoc>,
    ledger: &LedgerFile,
) -> Result<(), String> {
    let id = if cloud.is_empty() {
        format!("stamp:{key}")
    } else {
        format!("cloud:{cloud}")
    };
    let theirs = disk.map(|doc| doc.content.clone()).unwrap_or(Value::Null);
    let base = read_base_value(app, key).unwrap_or_else(|| {
        ledger
            .files
            .get(key)
            .and_then(|_| read_base_value(app, key))
            .unwrap_or(Value::Null)
    });
    if let Some(item) = conflicts.items.iter_mut().find(|item| item.id == id) {
        item.ours = ours.clone();
        item.theirs = theirs;
        item.time = now_ms();
        return Ok(());
    }
    conflicts.items.push(ConflictItem {
        id,
        path: key.to_string(),
        cloud: cloud.to_string(),
        ours: ours.clone(),
        theirs,
        base,
        time: now_ms(),
    });
    Ok(())
}

/// The copy this computer is keeping while a conflict is open. Profile loading uses it so a held
/// edit is still what this window shows.
/// Reads a profile file. While a conflict is open, this returns the copy this computer is keeping.
pub fn read_json<T: DeserializeOwned + Default>(app: &AppHandle, path: &Path) -> T {
    if let Some(value) = local_document(app, path)
        && let Ok(parsed) = serde_json::from_value(value)
    {
        return parsed;
    }
    files::read_json(path)
}

pub fn local_document(app: &AppHandle, path: &Path) -> Option<Value> {
    let key = relative_key(app, path)?;
    let _guard = gate();
    load_conflicts(app)
        .items
        .into_iter()
        .find(|item| item.path == key && item.cloud.is_empty())
        .map(|item| item.ours)
}

pub fn list(app: &AppHandle) -> Vec<SyncConflict> {
    let stored = {
        let _guard = gate();
        views(&load_conflicts(app).items)
    };
    let mut items = stored;
    items.extend(overlap_views(&paths::data_root(app)));
    items
}

/// Deletes every numbered copy that currently matches its real file.
pub fn clean(app: &AppHandle) -> Result<(), String> {
    let root = paths::data_root(app);
    let mut error = None;
    for item in overlap_views(&root) {
        if !item.identical || !item.canonical_present {
            continue;
        }
        let path = resolve_relative(&root, &item.copy);
        if let Err(remove_error) = fs::remove_file(&path) {
            error = Some(format!(
                "Could not remove {}: {remove_error}",
                path.display()
            ));
            break;
        }
    }
    let _guard = gate();
    let conflicts = load_conflicts(app);
    publish(app, &conflicts.items);
    match error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub fn scan(app: &AppHandle) {
    if paths::storage_root().is_none() {
        return;
    }
    let _guard = gate();
    let mut ledger = load_ledger(app);
    let mut conflicts = load_conflicts(app);
    let machine = machine_id(app);
    let mut changed = false;
    for path in watched_paths(app) {
        let Some(key) = relative_key(app, &path) else {
            continue;
        };
        if conflicts
            .items
            .iter()
            .any(|item| item.path == key && item.cloud.is_empty())
        {
            if let Some(disk) = read_doc(&path) {
                let row = ledger.files.get(&key).cloned();
                let newer = row.as_ref().is_some_and(|row| {
                    disk.stamp.revision > row.revision || remote_is_newer(&disk, row)
                });
                if newer && key.ends_with("settings.json") {
                    if let Some(index) = conflicts
                        .items
                        .iter()
                        .position(|item| item.path == key && item.cloud.is_empty())
                    {
                        let item = conflicts.items.remove(index);
                        let mut merged = disk.content.clone();
                        overlay_shared_edits(&item.base, &item.ours, &mut merged);
                        copy_machine_local(&item.ours, &mut merged);
                        if shared_eq(&merged, &disk.content) {
                            ledger.files.insert(key.clone(), row_from(&disk, &machine));
                        } else {
                            let parent = disk
                                .stamp
                                .revision
                                .max(row.as_ref().map(|row| row.revision).unwrap_or(0));
                            let stamp = SyncStamp {
                                revision: parent.saturating_add(1).max(1),
                                machine_id: machine.clone(),
                                base_revision: disk.stamp.revision,
                                written_at: now_ms(),
                            };
                            if let Ok(bytes) = write_stamped(&path, &merged, &stamp) {
                                save_base(app, &key, &bytes);
                                if let Some(written) = read_doc(&path) {
                                    ledger
                                        .files
                                        .insert(key.clone(), row_from(&written, &machine));
                                }
                            }
                        }
                        if let Some(slot) = ledger.files.get_mut(&key) {
                            slot.inflight = true;
                        }
                        let mut waiting = pending();
                        if !waiting.iter().any(|item| item == &key) {
                            waiting.push(key.clone());
                        }
                        changed = true;
                        continue;
                    }
                }
                if let Some(item) = conflicts
                    .items
                    .iter_mut()
                    .find(|item| item.path == key && item.cloud.is_empty())
                    && content_hash(&disk.content) != content_hash(&item.theirs)
                {
                    item.theirs = disk.content;
                    item.time = now_ms();
                    changed = true;
                }
            }
            continue;
        }
        let Some(disk) = read_doc(&path) else {
            continue;
        };
        let Some(row) = ledger.files.get(&key).cloned() else {
            save_base(app, &key, &disk.bytes);
            ledger.files.insert(key, row_from(&disk, &machine));
            changed = true;
            continue;
        };
        if row.inflight {
            continue;
        }
        let hash = content_hash(&disk.content);
        if hash != row.hash
            && read_base_value(app, &key).is_some_and(|base| shared_eq(&disk.content, &base))
        {
            ledger.files.insert(key, row_from(&disk, &machine));
            changed = true;
            continue;
        }
        if hash == row.hash {
            if disk.stamp.revision > row.revision || disk.stamp.written_at > row.written_at {
                if let Some(slot) = ledger.files.get_mut(&key) {
                    if disk.stamp.revision > slot.revision {
                        slot.revision = disk.stamp.revision;
                        slot.machine_id = disk.stamp.machine_id.clone();
                        slot.base_revision = disk.stamp.base_revision;
                    }
                    if disk.stamp.written_at > slot.written_at {
                        slot.written_at = disk.stamp.written_at;
                    }
                }
                changed = true;
            } else if disk.stamp.revision < row.revision && !remote_is_newer(&disk, &row) {
                let stamp = SyncStamp {
                    revision: row.revision,
                    machine_id: row.machine_id.clone(),
                    base_revision: row.base_revision,
                    written_at: row.written_at.max(disk.stamp.written_at),
                };
                if let Ok(bytes) = write_stamped(&path, &disk.content, &stamp) {
                    save_base(app, &key, &bytes);
                }
            }
            continue;
        }
        if disk.stamp.revision > row.revision
            || (key.ends_with("settings.json") && remote_is_newer(&disk, &row))
        {
            if let Some(slot) = ledger.files.get_mut(&key) {
                slot.inflight = true;
            }
            let mut waiting = pending();
            if !waiting.iter().any(|item| item == &key) {
                waiting.push(key);
            }
            changed = true;
            continue;
        }
        if disk.stamp.revision < row.revision {
            if let Some(bytes) = read_base(app, &key) {
                let _ = write_bytes(&path, &bytes);
            } else {
                save_base(app, &key, &disk.bytes);
                ledger.files.insert(key, row_from(&disk, &machine));
                changed = true;
            }
            continue;
        }
        let ours = read_base_value(app, &key).unwrap_or_else(|| disk.content.clone());
        if content_hash(&ours) == hash {
            ledger.files.insert(key, row_from(&disk, &machine));
            changed = true;
            continue;
        }
        let _ = hold(&mut conflicts, app, &key, "", &ours, Some(&disk), &ledger);
        changed = true;
    }
    let root = paths::data_root(app);
    let copies = cloud_copies(&root);
    let mut live_clouds = BTreeSet::new();
    for (copy, original) in copies {
        live_clouds.insert(copy.clone());
        if conflicts.items.iter().any(|item| item.cloud == copy) {
            continue;
        }
        let Some(disk) = read_doc(&resolve_relative(&root, &copy)) else {
            continue;
        };
        let ours = read_doc(&resolve_relative(&root, &original))
            .map(|doc| doc.content)
            .unwrap_or(Value::Null);
        let base = read_base_value(app, &original).unwrap_or(Value::Null);
        conflicts.items.push(ConflictItem {
            id: format!("cloud:{copy}"),
            path: original,
            cloud: copy,
            ours,
            theirs: disk.content,
            base,
            time: now_ms(),
        });
        changed = true;
    }
    let before = conflicts.items.len();
    conflicts
        .items
        .retain(|item| item.cloud.is_empty() || live_clouds.contains(&item.cloud));
    changed |= conflicts.items.len() != before;
    if changed {
        let _ = save_ledger(app, &ledger);
        let _ = save_conflicts(app, &conflicts);
    }
    let overlap_changed = overlap_signature(&overlap_views(&root)) != published_overlaps();
    if changed || overlap_changed {
        publish(app, &conflicts.items);
    }
}

pub fn apply_pending(app: &AppHandle) {
    let waiting = {
        let _guard = gate();
        pending().clone()
    };
    for key in waiting {
        let conflicted = {
            let _guard = gate();
            load_conflicts(app)
                .items
                .iter()
                .any(|item| item.path == key && item.cloud.is_empty())
        };
        if conflicted {
            finish_reload(app, &key, true);
            continue;
        }
        reload_document(app, &key);
        let conflicted = {
            let _guard = gate();
            load_conflicts(app)
                .items
                .iter()
                .any(|item| item.path == key && item.cloud.is_empty())
        };
        finish_reload(app, &key, conflicted);
    }
}

fn finish_reload(app: &AppHandle, key: &str, conflicted: bool) {
    let _guard = gate();
    let mut ledger = load_ledger(app);
    if conflicted {
        if let Some(row) = ledger.files.get_mut(key) {
            row.inflight = false;
        }
    } else {
        let path = resolve_relative(&paths::data_root(app), key);
        if let Some(disk) = read_doc(&path) {
            let machine = machine_id(app);
            save_base(app, &key, &disk.bytes);
            ledger
                .files
                .insert(key.to_string(), row_from(&disk, &machine));
        } else if let Some(row) = ledger.files.get_mut(key) {
            row.inflight = false;
        }
    }
    let _ = save_ledger(app, &ledger);
    pending().retain(|item| item != key);
}

pub fn resolve(app: &AppHandle, id: &str, choice: &str) -> Result<(), String> {
    if id.starts_with("overlap:") {
        return resolve_overlap(app, id, choice);
    }
    let current = settings::get(app);
    let machine = machine_id(app);
    let (key, cloud, written) = {
        let _guard = gate();
        let mut conflicts = load_conflicts(app);
        let index = conflicts
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or("That conflict is already resolved.")?;
        let item = conflicts.items[index].clone();
        if !matches!(choice, "mine" | "theirs" | "merge") {
            return Err("Choose which copy to keep.".into());
        }
        if choice == "merge" && !can_merge(&item.path) {
            return Err("Choose one copy for this file.".into());
        }
        let root = paths::data_root(app);
        let target = resolve_relative(&root, &item.path);
        if choice == "mine" && !item.cloud.is_empty() {
            let _ = fs::remove_file(resolve_relative(&root, &item.cloud));
            if let Some(disk) = read_doc(&target) {
                let mut ledger = load_ledger(app);
                save_base(app, &item.path, &disk.bytes);
                ledger
                    .files
                    .insert(item.path.clone(), row_from(&disk, &machine));
                save_ledger(app, &ledger)?;
            }
            conflicts.items.remove(index);
            save_conflicts(app, &conflicts)?;
            publish(app, &conflicts.items);
            return Ok(());
        }
        let mut chosen = match choice {
            "mine" => item.ours.clone(),
            "theirs" => item.theirs.clone(),
            "merge" => merge_documents(&item.path, &item.base, &item.ours, &item.theirs)?,
            _ => return Err("Choose which copy to keep.".into()),
        };
        if item.path.ends_with("settings.json") {
            preserve_local(&mut chosen, &current);
        }
        let mut ledger = load_ledger(app);
        let disk_rev = read_doc(&target).map(|doc| doc.stamp.revision).unwrap_or(0);
        let parent = ledger
            .files
            .get(&item.path)
            .map(|row| row.revision)
            .unwrap_or(0)
            .max(disk_rev);
        let stamp = SyncStamp {
            revision: parent.saturating_add(1).max(1),
            machine_id: machine.clone(),
            base_revision: disk_rev,
            written_at: now_ms(),
        };
        let bytes = write_stamped(&target, &chosen, &stamp)?;
        save_base(app, &item.path, &bytes);
        ledger.files.insert(
            item.path.clone(),
            LedgerRow {
                hash: content_hash(&chosen),
                revision: stamp.revision,
                machine_id: stamp.machine_id,
                base_revision: stamp.base_revision,
                written_at: stamp.written_at,
                inflight: false,
            },
        );
        if !item.cloud.is_empty() {
            let _ = fs::remove_file(resolve_relative(&root, &item.cloud));
        }
        conflicts.items.remove(index);
        save_ledger(app, &ledger)?;
        save_conflicts(app, &conflicts)?;
        publish(app, &conflicts.items);
        (item.path, item.cloud, true)
    };
    let _ = (cloud, written);
    reload_document(app, &key);
    Ok(())
}

fn resolve_overlap(app: &AppHandle, id: &str, choice: &str) -> Result<(), String> {
    let root = paths::data_root(app);
    let item = overlap_views(&root)
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("That extra copy is already gone.")?;
    let copy_path = resolve_relative(&root, &item.copy);
    let canonical = resolve_relative(&root, &item.path);
    match choice {
        "mine" => {
            if !item.canonical_present {
                return Err("The original file is missing.".into());
            }
            remove_copy(&copy_path)?;
        }
        "adopt" => {
            if canonical.is_file() {
                return Err("The original file is already there.".into());
            }
            if let Some(parent) = canonical.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
            }
            fs::rename(&copy_path, &canonical)
                .map_err(|error| format!("Could not rename {}: {error}", copy_path.display()))?;
            if file_name(&item.path) == "history-text.json" {
                history_index::reload_text(app, &canonical);
            }
        }
        "theirs" => {
            let reload = replace_overlap(app, &item, &canonical, &copy_path)?;
            remove_copy(&copy_path)?;
            if reload {
                reload_document(app, &item.path);
            }
        }
        "merge" => {
            if !item.can_merge {
                return Err("Choose one copy for this file.".into());
            }
            let reload = merge_overlap(app, &item, &canonical, &copy_path)?;
            remove_copy(&copy_path)?;
            if reload {
                reload_document(app, &item.path);
            }
        }
        _ => return Err("Choose which copy to keep.".into()),
    }
    let _guard = gate();
    let conflicts = load_conflicts(app);
    publish(app, &conflicts.items);
    Ok(())
}

fn remove_copy(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|error| format!("Could not remove {}: {error}", path.display()))
}

fn replace_overlap(
    app: &AppHandle,
    item: &SyncConflict,
    canonical: &Path,
    copy: &Path,
) -> Result<bool, String> {
    if file_name(&item.path) == "history-text.json" {
        history_index::replace_copy(app, canonical, copy)?;
        return Ok(false);
    }
    if WATCHED.contains(&file_name(&item.path)) {
        let _guard = gate();
        let mut chosen = read_doc(copy)
            .ok_or("That extra copy could not be read.")?
            .content;
        if file_name(&item.path) == "settings.json" {
            preserve_local(&mut chosen, &settings::get(app));
        }
        commit_watched(app, &item.path, &chosen)?;
        return Ok(true);
    }
    copy_file_onto(copy, canonical)?;
    Ok(false)
}

fn merge_overlap(
    app: &AppHandle,
    item: &SyncConflict,
    canonical: &Path,
    copy: &Path,
) -> Result<bool, String> {
    if file_name(&item.path) == "history-text.json" {
        history_index::merge_copy(app, canonical, copy)?;
        return Ok(false);
    }
    let _guard = gate();
    let ours = read_doc(canonical)
        .map(|doc| doc.content)
        .unwrap_or(Value::Null);
    let theirs = read_doc(copy)
        .ok_or("That extra copy could not be read.")?
        .content;
    let merged = merge_documents(&item.path, &ours, &ours, &theirs)?;
    commit_watched(app, &item.path, &merged)?;
    Ok(true)
}

fn commit_watched(app: &AppHandle, key: &str, chosen: &Value) -> Result<(), String> {
    let machine = machine_id(app);
    let target = resolve_relative(&paths::data_root(app), key);
    let mut ledger = load_ledger(app);
    let disk_rev = read_doc(&target).map(|doc| doc.stamp.revision).unwrap_or(0);
    let parent = ledger
        .files
        .get(key)
        .map(|row| row.revision)
        .unwrap_or(0)
        .max(disk_rev);
    let stamp = SyncStamp {
        revision: parent.saturating_add(1).max(1),
        machine_id: machine,
        base_revision: disk_rev,
        written_at: now_ms(),
    };
    let bytes = write_stamped(&target, chosen, &stamp)?;
    save_base(app, key, &bytes);
    ledger.files.insert(
        key.to_string(),
        LedgerRow {
            hash: content_hash(chosen),
            revision: stamp.revision,
            machine_id: stamp.machine_id.clone(),
            base_revision: stamp.base_revision,
            written_at: stamp.written_at,
            inflight: false,
        },
    );
    save_ledger(app, &ledger)
}

fn copy_file_onto(from: &Path, to: &Path) -> Result<(), String> {
    let bytes =
        fs::read(from).map_err(|error| format!("Could not read {}: {error}", from.display()))?;
    if let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) {
        strip_stamp(&mut value);
        files::write_json(to, &value)
    } else {
        files::write_bytes_atomic(to, &bytes)
    }
}

fn reload_document(app: &AppHandle, relative: &str) {
    match file_name(relative) {
        "history.json" => history::reload(app),
        "bookmarks.json" => bookmarks::reload(app),
        "settings.json" => settings::reload(app),
        "profiles.json" => {
            let _ = app.emit("profiles-changed", profiles::list(app));
        }
        _ => {}
    }
}

fn preserve_local(value: &mut Value, settings: &settings::BrowserSettings) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    object.insert(
        "syncFolder".into(),
        Value::String(settings.sync_folder.clone()),
    );
    object.insert("syncRevision".into(), Value::from(settings.sync_revision));
    object.insert(
        "syncBookmarksRevision".into(),
        Value::from(settings.sync_bookmarks_revision),
    );
    object.insert(
        "syncSettingsRevision".into(),
        Value::from(settings.sync_settings_revision),
    );
    object.insert(
        "syncHistoryRevision".into(),
        Value::from(settings.sync_history_revision),
    );
    object.remove("assistantKey");
    object.remove("legacyAssistantKey");
    object.insert(
        "downloadDir".into(),
        Value::String(settings.download_dir.clone()),
    );
}

fn merge_documents(
    path: &str,
    base: &Value,
    ours: &Value,
    theirs: &Value,
) -> Result<Value, String> {
    if path.ends_with("history.json") {
        let merged = merge_history_items(&items_of(base), &items_of(ours), &items_of(theirs));
        return serde_json::to_value(HistoryDoc { items: merged })
            .map_err(|error| error.to_string());
    }
    if path.ends_with("bookmarks.json") {
        let base_tree: bookmarks::BookmarkTree =
            serde_json::from_value(base.clone()).unwrap_or_default();
        let our_tree: bookmarks::BookmarkTree =
            serde_json::from_value(ours.clone()).unwrap_or_default();
        let their_tree: bookmarks::BookmarkTree =
            serde_json::from_value(theirs.clone()).unwrap_or_default();
        let merged = merge_bookmark_trees(&base_tree, &our_tree, &their_tree);
        return serde_json::to_value(merged).map_err(|error| error.to_string());
    }
    Err("Choose one copy for this file.".into())
}

pub(crate) fn merge_history_items(
    base: &[history::HistoryItem],
    ours: &[history::HistoryItem],
    theirs: &[history::HistoryItem],
) -> Vec<history::HistoryItem> {
    fn keyed(items: &[history::HistoryItem]) -> BTreeMap<String, history::HistoryItem> {
        let mut map = BTreeMap::new();
        for item in items {
            map.insert(paths::pin_key(&item.url), item.clone());
        }
        map
    }
    let base = keyed(base);
    let ours = keyed(ours);
    let theirs = keyed(theirs);
    let mut keys = BTreeSet::new();
    keys.extend(ours.keys().cloned());
    keys.extend(theirs.keys().cloned());
    let mut next_id = base
        .values()
        .chain(ours.values())
        .chain(theirs.values())
        .map(|item| item.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut merged = Vec::new();
    for key in keys {
        let base_item = base.get(&key);
        let our_item = ours.get(&key);
        let their_item = theirs.get(&key);
        let our_count = our_item.map(|item| item.visit_count).unwrap_or(0);
        let their_count = their_item.map(|item| item.visit_count).unwrap_or(0);
        let visit = if let Some(base_item) = base_item {
            let our_delta = if our_item.is_some() {
                our_count.saturating_sub(base_item.visit_count)
            } else {
                0
            };
            let their_delta = if their_item.is_some() {
                their_count.saturating_sub(base_item.visit_count)
            } else {
                0
            };
            base_item
                .visit_count
                .saturating_add(our_delta)
                .saturating_add(their_delta)
        } else {
            our_count.max(their_count)
        };
        let newer = match (our_item, their_item) {
            (Some(our), Some(their)) if our.last_visited >= their.last_visited => our,
            (Some(_), Some(their)) => their,
            (Some(our), None) => our,
            (None, Some(their)) => their,
            (None, None) => continue,
        };
        let id = our_item
            .or(their_item)
            .map(|item| item.id)
            .unwrap_or_else(|| {
                let id = next_id;
                next_id = next_id.saturating_add(1);
                id
            });
        merged.push(history::HistoryItem {
            id,
            url: newer.url.clone(),
            title: newer.title.clone(),
            visit_count: visit.max(1),
            last_visited: newer.last_visited,
            typed_count: our_item
                .map(|item| item.typed_count)
                .unwrap_or(0)
                .max(their_item.map(|item| item.typed_count).unwrap_or(0)),
        });
    }
    merged.sort_by(|left, right| right.last_visited.cmp(&left.last_visited));
    merged.truncate(2000);
    merged
}

pub(crate) fn merge_bookmark_trees(
    base: &bookmarks::BookmarkTree,
    ours: &bookmarks::BookmarkTree,
    theirs: &bookmarks::BookmarkTree,
) -> bookmarks::BookmarkTree {
    bookmarks::BookmarkTree {
        bar: merge_bookmark_node(&base.bar, &ours.bar, &theirs.bar),
        other: merge_bookmark_node(&base.other, &ours.other, &theirs.other),
    }
}

fn merge_bookmark_node(
    base: &bookmarks::BookmarkNode,
    ours: &bookmarks::BookmarkNode,
    theirs: &bookmarks::BookmarkNode,
) -> bookmarks::BookmarkNode {
    let mut node = ours.clone();
    if bookmark_payload_eq(ours, base) && !bookmark_payload_eq(theirs, base) {
        node.title.clone_from(&theirs.title);
        node.url.clone_from(&theirs.url);
        node.separator = theirs.separator;
    }
    let empty = Vec::new();
    node.children = Some(merge_bookmark_children(
        base.children.as_deref().unwrap_or(&empty),
        ours.children.as_deref().unwrap_or(&empty),
        theirs.children.as_deref().unwrap_or(&empty),
    ));
    if node.url.is_some() {
        node.children = None;
    }
    node
}

fn merge_bookmark_children(
    base: &[bookmarks::BookmarkNode],
    ours: &[bookmarks::BookmarkNode],
    theirs: &[bookmarks::BookmarkNode],
) -> Vec<bookmarks::BookmarkNode> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for child in ours {
        seen.insert(child.id.clone());
        let their = theirs.iter().find(|item| item.id == child.id);
        let base_child = base.iter().find(|item| item.id == child.id);
        if let Some(their) = their {
            let both = base_child.is_some_and(|base_child| {
                !bookmark_payload_eq(child, base_child)
                    && !bookmark_payload_eq(their, base_child)
                    && !bookmark_payload_eq(child, their)
            });
            result.push(merge_bookmark_node(
                base_child.unwrap_or(child),
                child,
                their,
            ));
            if both && their.url.is_some() {
                let mut copy = their.clone();
                copy.id = fresh_bookmark_id(&their.id, &seen);
                seen.insert(copy.id.clone());
                copy.children = None;
                result.push(copy);
            }
        } else {
            result.push(child.clone());
        }
    }
    for child in theirs {
        if seen.contains(&child.id) {
            continue;
        }
        seen.insert(child.id.clone());
        result.push(child.clone());
    }
    result
}

fn fresh_bookmark_id(id: &str, seen: &HashSet<String>) -> String {
    let mut candidate = format!("{id}-other");
    let mut index = 2;
    while seen.contains(&candidate) {
        candidate = format!("{id}-other-{index}");
        index += 1;
    }
    candidate
}

fn bookmark_payload_eq(left: &bookmarks::BookmarkNode, right: &bookmarks::BookmarkNode) -> bool {
    left.title == right.title && left.url == right.url && left.separator == right.separator
}

pub(crate) fn summarize(path: &str, ours: &Value, theirs: &Value) -> String {
    if path.ends_with("history.json") {
        let ours = items_of(ours);
        let theirs = items_of(theirs);
        let our_keys: BTreeSet<_> = ours.iter().map(|item| paths::pin_key(&item.url)).collect();
        let their_keys: BTreeSet<_> = theirs
            .iter()
            .map(|item| paths::pin_key(&item.url))
            .collect();
        let only_ours = our_keys.difference(&their_keys).count();
        let only_theirs = their_keys.difference(&our_keys).count();
        return format!("{only_ours} pages only on this computer, {only_theirs} only on the other");
    }
    if path.ends_with("bookmarks.json") {
        let ours = bookmark_links(ours);
        let theirs = bookmark_links(theirs);
        let only_ours = ours.keys().filter(|id| !theirs.contains_key(*id)).count();
        let only_theirs = theirs.keys().filter(|id| !ours.contains_key(*id)).count();
        let edited = ours
            .iter()
            .filter(|(id, payload)| theirs.get(*id).is_some_and(|their| their != *payload))
            .count();
        return format!(
            "{only_ours} bookmarks only on this computer, {only_theirs} only on the other, {edited} edited on both"
        );
    }
    let keys = changed_keys(ours, theirs);
    if keys.is_empty() {
        "The copies match except for sync details".into()
    } else {
        format!("Changed: {}", keys.join(", "))
    }
}

fn bookmark_links(value: &Value) -> BTreeMap<String, String> {
    let Ok(tree) = serde_json::from_value::<bookmarks::BookmarkTree>(value.clone()) else {
        return BTreeMap::new();
    };
    let mut links = BTreeMap::new();
    fn walk(node: &bookmarks::BookmarkNode, links: &mut BTreeMap<String, String>) {
        if node.url.is_some() {
            links.insert(
                node.id.clone(),
                format!("{}|{}", node.title, node.url.as_deref().unwrap_or_default()),
            );
        }
        for child in node.children.as_deref().unwrap_or(&[]) {
            walk(child, links);
        }
    }
    walk(&tree.bar, &mut links);
    walk(&tree.other, &mut links);
    links
}

fn changed_keys(ours: &Value, theirs: &Value) -> Vec<String> {
    let (Some(our_object), Some(their_object)) = (ours.as_object(), theirs.as_object()) else {
        return vec!["the file".into()];
    };
    let mut keys: Vec<String> = our_object
        .keys()
        .chain(their_object.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();
    keys.retain(|key| key != "syncStamp" && our_object.get(key) != their_object.get(key));
    keys.truncate(8);
    keys
}

fn items_of(value: &Value) -> Vec<history::HistoryItem> {
    serde_json::from_value::<HistoryDoc>(value.clone())
        .map(|doc| doc.items)
        .unwrap_or_default()
}

fn views(items: &[ConflictItem]) -> Vec<SyncConflict> {
    items
        .iter()
        .map(|item| SyncConflict {
            id: item.id.clone(),
            path: item.path.clone(),
            label: label_for(&item.path),
            time: item.time,
            summary: summarize(&item.path, &item.ours, &item.theirs),
            can_merge: can_merge(&item.path),
            copy: String::new(),
            identical: false,
            canonical_present: true,
        })
        .collect()
}

fn publish(app: &AppHandle, items: &[ConflictItem]) {
    let overlaps = overlap_views(&paths::data_root(app));
    *published_overlaps_slot() = overlap_signature(&overlaps);
    let mut listed = views(items);
    listed.extend(overlaps);
    let _ = app.emit("sync-conflicts", listed);
}

fn can_merge(path: &str) -> bool {
    matches!(
        file_name(path),
        "bookmarks.json" | "history.json" | "history-text.json"
    )
}

fn label_for(path: &str) -> String {
    let name = match file_name(path) {
        "bookmarks.json" => "Bookmarks",
        "history.json" => "History",
        "settings.json" => "Settings",
        "profiles.json" => "Profiles",
        "history-text.json" => "History text",
        other => other,
    };
    match path.rsplit_once('/') {
        Some((dir, _)) => format!("{dir} / {name}"),
        None => name.to_string(),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn pending() -> std::sync::MutexGuard<'static, Vec<String>> {
    PENDING.lock().unwrap_or_else(|error| error.into_inner())
}

fn relative_key(app: &AppHandle, path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if !WATCHED.contains(&name) {
        return None;
    }
    let root = paths::data_root(app);
    let relative = path.strip_prefix(&root).ok()?;
    let parts = relative.components().count();
    if name == "profiles.json" {
        if parts != 1 {
            return None;
        }
    } else if parts != 2 {
        return None;
    }
    Some(relative.to_string_lossy().replace('\\', "/"))
}

fn watched_paths(app: &AppHandle) -> Vec<PathBuf> {
    let root = paths::data_root(app);
    let mut paths = Vec::new();
    let registry = root.join("profiles.json");
    if registry.is_file() {
        paths.push(registry);
    }
    let Ok(entries) = fs::read_dir(&root) else {
        return paths;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        for name in WATCHED {
            if *name == "profiles.json" {
                continue;
            }
            let path = entry.path().join(name);
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths
}

fn cloud_copies(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect_cloud(root, root, &mut found);
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                collect_cloud(root, &entry.path(), &mut found);
            }
        }
    }
    found
}

fn collect_cloud(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !is_conflict_name(&name) {
            continue;
        }
        let Some(original) = original_watched(&name) else {
            continue;
        };
        let copy = entry.path();
        let Some(relative) = copy.strip_prefix(root).ok() else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let original_path = if let Some((dir, _)) = relative.rsplit_once('/') {
            format!("{dir}/{original}")
        } else {
            original.to_string()
        };
        found.push((relative, original_path));
    }
}

pub(crate) fn is_conflict_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("sync-conflict")
        || lower.contains("conflicted copy")
        || lower.contains("(conflict")
}

fn original_watched(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".json") {
        return None;
    }
    let mut best: Option<&str> = None;
    for watched in WATCHED {
        let stem = watched.trim_end_matches(".json");
        if lower.contains(stem)
            && best.is_none_or(|current| stem.len() > current.trim_end_matches(".json").len())
        {
            best = Some(*watched);
        }
    }
    best
}

fn published_overlaps_slot() -> std::sync::MutexGuard<'static, String> {
    OVERLAP_SIGNATURE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn published_overlaps() -> String {
    published_overlaps_slot().clone()
}

fn overlap_signature(items: &[SyncConflict]) -> String {
    items
        .iter()
        .map(|item| {
            format!(
                "{}|{}|{}|{}",
                item.copy, item.identical, item.canonical_present, item.summary
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct OverlapSnap {
    key: String,
    items: Vec<SyncConflict>,
}

static OVERLAP_CACHE: Mutex<Option<OverlapSnap>> = Mutex::new(None);

fn overlap_views(root: &Path) -> Vec<SyncConflict> {
    let found = overlap_copies(root);
    let key = found
        .iter()
        .map(|(copy, original)| {
            format!(
                "{copy}:{}:{original}:{}",
                file_token(&resolve_relative(root, copy)),
                file_token(&resolve_relative(root, original))
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    {
        let cache = OVERLAP_CACHE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if cache.as_ref().is_some_and(|snap| snap.key == key) {
            return cache
                .as_ref()
                .map(|snap| snap.items.clone())
                .unwrap_or_default();
        }
    }
    let mut items = Vec::new();
    let mut skipped = false;
    for (copy, original) in found {
        let copy_path = resolve_relative(root, &copy);
        let canonical = resolve_relative(root, &original);
        let canonical_present = canonical.is_file();
        let identical = if canonical_present {
            match copies_match(&canonical, &copy_path) {
                Ok(same) => same,
                Err(_) => {
                    skipped = true;
                    continue;
                }
            }
        } else {
            false
        };
        let summary = overlap_summary(file_name(&original), identical, canonical_present);
        let can_merge = can_merge(&original);
        let label = label_for(&original);
        items.push(SyncConflict {
            id: format!("overlap:{copy}"),
            path: original,
            label,
            time: modified_ms(&copy_path),
            summary,
            can_merge,
            copy,
            identical,
            canonical_present,
        });
    }
    if !skipped {
        let mut cache = OVERLAP_CACHE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *cache = Some(OverlapSnap {
            key,
            items: items.clone(),
        });
    }
    items
}

fn overlap_summary(name: &str, identical: bool, present: bool) -> String {
    if !present {
        format!("The original {name} is missing.")
    } else if identical {
        format!("Same contents as {name}.")
    } else {
        format!("This copy differs from {name}.")
    }
}

fn file_token(path: &Path) -> String {
    let meta = fs::metadata(path).ok();
    let len = meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
    let modified = meta
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let present = path.is_file();
    format!("{present}:{len}:{modified}")
}

fn modified_ms(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_else(now_ms)
}

fn overlap_copies(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect_overlaps(root, root, &mut found);
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                collect_overlaps(root, &entry.path(), &mut found);
            }
        }
    }
    found
}

fn collect_overlaps(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let Some(original) = numbered_original(&name.to_string_lossy()) else {
            continue;
        };
        let path = entry.path();
        let Some(relative) = path.strip_prefix(root).ok() else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let original_path = if let Some((dir, _)) = relative.rsplit_once('/') {
            format!("{dir}/{original}")
        } else {
            original
        };
        found.push((relative, original_path));
    }
}

/// `history-text(1).json` and `history-text (2).json` map to `history-text.json` when that name
/// is a profile store. The stem must match exactly, so this does not pick `history.json`.
pub(crate) fn numbered_original(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    if extension.is_empty() || extension.contains('.') {
        return None;
    }
    let stem = strip_number_suffix(stem)?;
    let candidate = format!("{stem}.{extension}");
    store_file_name(&candidate).map(str::to_string)
}

fn strip_number_suffix(stem: &str) -> Option<&str> {
    if !stem.ends_with(')') {
        return None;
    }
    let open = stem.rfind('(')?;
    let inside = &stem[open + 1..stem.len() - 1];
    if inside.is_empty() || !inside.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u32 = inside.parse().ok()?;
    if number == 0 {
        return None;
    }
    let before = stem[..open].trim_end();
    if before.is_empty() {
        return None;
    }
    Some(before)
}

fn store_file_name(name: &str) -> Option<&'static str> {
    if name.eq_ignore_ascii_case("profiles.json") {
        return Some("profiles.json");
    }
    profiles::PROFILE_FILES
        .iter()
        .copied()
        .find(|file| file.eq_ignore_ascii_case(name))
}

fn copies_match(canonical: &Path, copy: &Path) -> Result<bool, String> {
    let left = fs::read(canonical).map_err(|error| error.to_string())?;
    let right = fs::read(copy).map_err(|error| error.to_string())?;
    if left == right {
        return Ok(true);
    }
    let (Ok(mut left_json), Ok(mut right_json)) = (
        serde_json::from_slice::<Value>(&left),
        serde_json::from_slice::<Value>(&right),
    ) else {
        return Ok(false);
    };
    strip_stamp(&mut left_json);
    strip_stamp(&mut right_json);
    Ok(left_json == right_json)
}

fn strip_stamp(value: &mut Value) {
    if let Some(object) = value.as_object_mut() {
        object.remove("syncStamp");
    }
}

fn resolve_relative(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

fn content_of(value: &impl Serialize) -> Result<Value, String> {
    let mut value = serde_json::to_value(value).map_err(|error| error.to_string())?;
    if let Some(object) = value.as_object_mut() {
        object.remove("syncStamp");
    }
    Ok(value)
}

/// Paths and counters that belong to one computer. They stay in the file, but a difference
/// here is not a settings change and must not push the other computer's theme aside.
const MACHINE_LOCAL: &[&str] = &[
    "syncFolder",
    "syncFile",
    "syncRevision",
    "syncBookmarksRevision",
    "syncSettingsRevision",
    "syncHistoryRevision",
    "downloadDir",
    "assistantKey",
    "legacyAssistantKey",
];

fn is_machine_local(key: &str) -> bool {
    MACHINE_LOCAL.contains(&key)
}

fn shared_value(value: &Value) -> Value {
    let mut value = value.clone();
    if let Some(object) = value.as_object_mut() {
        object.remove("syncStamp");
        for key in MACHINE_LOCAL {
            object.remove(*key);
        }
    }
    value
}

fn shared_eq(left: &Value, right: &Value) -> bool {
    shared_value(left) == shared_value(right)
}

/// Copies fields `edited` changed after `base` onto `onto`. Machine-local fields stay put.
fn overlay_shared_edits(base: &Value, edited: &Value, onto: &mut Value) {
    let (Some(base), Some(edited), Some(onto)) =
        (base.as_object(), edited.as_object(), onto.as_object_mut())
    else {
        return;
    };
    for (key, value) in edited {
        if key == "syncStamp" || is_machine_local(key) {
            continue;
        }
        if base.get(key) != Some(value) {
            onto.insert(key.clone(), value.clone());
        }
    }
}

fn copy_machine_local(from: &Value, onto: &mut Value) {
    let (Some(from), Some(onto)) = (from.as_object(), onto.as_object_mut()) else {
        return;
    };
    for key in MACHINE_LOCAL {
        if let Some(value) = from.get(*key) {
            onto.insert((*key).to_string(), value.clone());
        } else {
            onto.remove(*key);
        }
    }
}

/// The other computer wrote this file after the copy we remember. Revision counters on a
/// shared folder are not a single timeline, so the write time decides.
fn remote_is_newer(disk: &DiskDoc, row: &LedgerRow) -> bool {
    if disk.stamp.written_at == 0 {
        return false;
    }
    let same_machine = !disk.stamp.machine_id.is_empty() && disk.stamp.machine_id == row.machine_id;
    !same_machine && disk.stamp.written_at > row.written_at
}

fn content_hash(value: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical(&shared_value(value)).as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map
                .keys()
                .filter(|key| key.as_str() != "syncStamp")
                .collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                write_canonical(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_else(|_| "null".into())),
    }
}

fn read_doc(path: &Path) -> Option<DiskDoc> {
    read_doc_checked(path).ok().flatten()
}

/// `Err` while another program keeps the file open, so a save does not mistake a busy file
/// for a missing one and write over it.
fn read_doc_checked(path: &Path) -> Result<Option<DiskDoc>, String> {
    match files::read_settled(path) {
        Ok(files::Settled::Json(bytes)) => Ok(parse_doc(bytes)),
        Ok(files::Settled::Missing | files::Settled::Damaged) => Ok(None),
        Err(error) => Err(format!(
            "{} is in use by another program: {error}",
            path.display()
        )),
    }
}

fn parse_doc(bytes: Vec<u8>) -> Option<DiskDoc> {
    let mut value: Value = serde_json::from_slice(&bytes).ok()?;
    let stamp = value
        .as_object_mut()
        .and_then(|object| object.remove("syncStamp"))
        .and_then(|stamp| serde_json::from_value(stamp).ok())
        .unwrap_or_default();
    Some(DiskDoc {
        bytes,
        content: value,
        stamp,
    })
}

fn row_from(disk: &DiskDoc, machine: &str) -> LedgerRow {
    LedgerRow {
        hash: content_hash(&disk.content),
        revision: disk.stamp.revision,
        machine_id: if disk.stamp.machine_id.is_empty() {
            machine.to_string()
        } else {
            disk.stamp.machine_id.clone()
        },
        base_revision: disk.stamp.base_revision,
        written_at: disk.stamp.written_at,
        inflight: false,
    }
}

fn write_stamped(path: &Path, content: &Value, stamp: &SyncStamp) -> Result<Vec<u8>, String> {
    let mut value = content.clone();
    let Some(object) = value.as_object_mut() else {
        files::write_json(path, content)?;
        return serde_json::to_vec_pretty(content).map_err(|error| error.to_string());
    };
    object.insert(
        "syncStamp".into(),
        serde_json::to_value(stamp).map_err(|error| error.to_string())?,
    );
    files::write_json(path, &value)?;
    serde_json::to_vec_pretty(&value).map_err(|error| error.to_string())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    files::write_bytes_atomic(path, bytes)
}

fn ledger_path(app: &AppHandle) -> PathBuf {
    paths::root_data_dir(app).join("sync-ledger.json")
}

fn conflict_path(app: &AppHandle) -> PathBuf {
    paths::root_data_dir(app).join("sync-conflicts.json")
}

fn load_ledger(app: &AppHandle) -> LedgerFile {
    files::read_json(&ledger_path(app))
}

fn save_ledger(app: &AppHandle, ledger: &LedgerFile) -> Result<(), String> {
    files::write_json(&ledger_path(app), ledger)
}

fn load_conflicts(app: &AppHandle) -> ConflictStore {
    files::read_json(&conflict_path(app))
}

fn save_conflicts(app: &AppHandle, conflicts: &ConflictStore) -> Result<(), String> {
    files::write_json(&conflict_path(app), conflicts)
}

fn base_path(app: &AppHandle, key: &str) -> PathBuf {
    let safe = key.replace(['/', '\\'], "__");
    paths::root_data_dir(app).join("sync-base").join(safe)
}

fn save_base(app: &AppHandle, key: &str, bytes: &[u8]) {
    let _ = files::write_bytes_atomic(&base_path(app, key), bytes);
}

fn read_base(app: &AppHandle, key: &str) -> Option<Vec<u8>> {
    match files::read_settled(&base_path(app, key)) {
        Ok(files::Settled::Json(bytes)) => Some(bytes),
        _ => None,
    }
}

fn read_base_value(app: &AppHandle, key: &str) -> Option<Value> {
    let bytes = read_base(app, key)?;
    let mut value: Value = serde_json::from_slice(&bytes).ok()?;
    if let Some(object) = value.as_object_mut() {
        object.remove("syncStamp");
    }
    Some(value)
}

fn machine_id(app: &AppHandle) -> String {
    let path = paths::root_data_dir(app).join("machine-id.json");
    let _lock = file_lock::lock(&path);
    if let Ok(text) = fs::read_to_string(&path)
        && let Ok(value) = serde_json::from_str::<Value>(&text)
        && let Some(id) = value.get("id").and_then(|id| id.as_str())
        && !id.is_empty()
    {
        return id.to_string();
    }
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let id = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let _ = files::write_json(&path, &serde_json::json!({ "id": id }));
    id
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
    use bookmarks::BookmarkNode;
    use history::HistoryItem;

    fn item(id: u32, url: &str, title: &str, visits: u32, when: u64) -> HistoryItem {
        HistoryItem {
            id,
            url: url.into(),
            title: title.into(),
            visit_count: visits,
            last_visited: when,
            typed_count: 0,
        }
    }

    #[test]
    fn history_merge_adds_visits_from_both_sides_of_the_base() {
        let base = vec![item(1, "https://example.com/a", "A", 3, 10)];
        let ours = vec![
            item(1, "https://example.com/a", "A later", 4, 30),
            item(2, "https://example.com/ours", "Ours", 1, 40),
        ];
        let theirs = vec![
            item(1, "https://example.com/a/", "A other", 5, 20),
            item(3, "https://example.com/theirs", "Theirs", 2, 50),
        ];
        let merged = merge_history_items(&base, &ours, &theirs);
        let shared = merged.iter().find(|item| item.url.contains("/a")).unwrap();
        assert_eq!(shared.visit_count, 6);
        assert_eq!(shared.title, "A later");
        assert_eq!(merged.len(), 3);
        assert!(merged.iter().any(|item| item.url.contains("ours")));
        assert!(merged.iter().any(|item| item.url.contains("theirs")));
    }

    #[test]
    fn bookmark_merge_keeps_additions_and_both_edits() {
        let link = |id: &str, title: &str| BookmarkNode {
            id: id.into(),
            title: title.into(),
            url: Some(format!("https://example.com/{id}")),
            children: None,
            separator: false,
            added_at: 1,
        };
        let folder = |children: Vec<BookmarkNode>| BookmarkNode {
            id: "bar".into(),
            title: "Bookmarks bar".into(),
            url: None,
            children: Some(children),
            separator: false,
            added_at: 1,
        };
        let other = BookmarkNode {
            id: "other".into(),
            title: "Other bookmarks".into(),
            url: None,
            children: Some(Vec::new()),
            separator: false,
            added_at: 1,
        };
        let base = bookmarks::BookmarkTree {
            bar: folder(vec![link("a", "Alpha")]),
            other: other.clone(),
        };
        let ours = bookmarks::BookmarkTree {
            bar: folder(vec![link("a", "Alpha ours"), link("b", "Beta")]),
            other: other.clone(),
        };
        let theirs = bookmarks::BookmarkTree {
            bar: folder(vec![link("a", "Alpha theirs"), link("c", "Gamma")]),
            other,
        };
        let merged = merge_bookmark_trees(&base, &ours, &theirs);
        let children = merged.bar.children.unwrap();
        let titles: Vec<_> = children.iter().map(|node| node.title.as_str()).collect();
        assert!(titles.contains(&"Alpha ours"));
        assert!(titles.contains(&"Alpha theirs"));
        assert!(titles.contains(&"Beta"));
        assert!(titles.contains(&"Gamma"));
    }

    #[test]
    fn cloud_conflict_names_are_recognized() {
        assert!(is_conflict_name(
            "bookmarks.sync-conflict-20241031-120000-ABCDEF.json"
        ));
        assert!(is_conflict_name(
            "settings (conflicted copy 2024-10-31).json"
        ));
        assert!(is_conflict_name("history (Conflict from laptop).json"));
        assert!(!is_conflict_name("bookmarks.json"));
        assert!(!is_conflict_name("notes.txt"));
        assert!(!is_conflict_name("history-text(1).json"));
    }

    #[test]
    fn numbered_overlap_names_map_to_the_store_file() {
        assert_eq!(
            numbered_original("history-text(1).json").as_deref(),
            Some("history-text.json")
        );
        assert_eq!(
            numbered_original("history-text (2).json").as_deref(),
            Some("history-text.json")
        );
        assert_eq!(
            numbered_original("settings(12).json").as_deref(),
            Some("settings.json")
        );
        assert_eq!(
            numbered_original("window-icon(1).png").as_deref(),
            Some("window-icon.png")
        );
        assert!(numbered_original("history-text.json").is_none());
        assert!(numbered_original("notes(1).txt").is_none());
        assert!(numbered_original("history-text(0).json").is_none());
        assert_eq!(
            numbered_original("history(1).json").as_deref(),
            Some("history.json")
        );
    }

    #[test]
    fn a_sync_stamp_does_not_make_an_overlap_different() {
        let dir = std::env::temp_dir().join(format!("ce-overlap-match-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let left = dir.join("a.json");
        let right = dir.join("b.json");
        fs::write(&left, r#"{"theme":"zinc","syncStamp":{"revision":1}}"#).unwrap();
        fs::write(&right, r#"{"syncStamp":{"revision":9},"theme":"zinc"}"#).unwrap();
        assert_eq!(copies_match(&left, &right).unwrap(), true);
        fs::write(&right, r#"{"theme":"nord"}"#).unwrap();
        assert_eq!(copies_match(&left, &right).unwrap(), false);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbered_copies_of_store_files_are_overlaps() {
        let root = std::env::temp_dir().join(format!("ce-overlap-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let profile = root.join("Default");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("history-text.json"), "{}").unwrap();
        fs::write(profile.join("history-text(1).json"), "{\"entries\":[]}").unwrap();
        fs::write(profile.join("history-text (2).json"), "{}").unwrap();
        fs::write(profile.join("notes(1).txt"), "x").unwrap();
        fs::write(profile.join("settings (conflicted copy).json"), "{}").unwrap();
        let found = overlap_copies(&root);
        let copies: Vec<_> = found.iter().map(|(copy, _)| copy.clone()).collect();
        assert!(
            copies
                .iter()
                .any(|path| path.ends_with("history-text(1).json"))
        );
        assert!(
            copies
                .iter()
                .any(|path| path.ends_with("history-text (2).json"))
        );
        assert!(copies.iter().all(|path| path.starts_with("Default/")));
        assert!(!copies.iter().any(|path| path.contains("notes")));
        assert!(!copies.iter().any(|path| path.contains("conflicted")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_settings_summary_names_the_changed_fields() {
        let ours = serde_json::json!({"theme": "zinc", "homePage": "ce://newtab"});
        let theirs = serde_json::json!({"theme": "nord", "homePage": "ce://newtab"});
        assert_eq!(
            summarize("Default/settings.json", &ours, &theirs),
            "Changed: theme"
        );
    }

    #[test]
    fn a_resolved_settings_document_keeps_no_key() {
        let mut chosen = serde_json::json!({
            "theme": "zinc",
            "assistantKey": "sk-secret-value",
            "aiProvider": "openai"
        });
        let settings = settings::BrowserSettings::default();
        preserve_local(&mut chosen, &settings);
        let text = chosen.to_string();
        assert!(!text.contains("sk-secret"));
        assert!(chosen.get("assistantKey").is_none());
        assert_eq!(chosen["theme"], "zinc");
        assert_eq!(chosen["aiProvider"], "openai");
    }

    #[test]
    fn a_download_folder_does_not_count_as_a_different_theme() {
        let here = serde_json::json!({"theme": "graphite", "downloadDir": "C:\\mine"});
        let there = serde_json::json!({"theme": "graphite", "downloadDir": "D:\\theirs"});
        assert_eq!(content_hash(&here), content_hash(&there));
        let changed = serde_json::json!({"theme": "nord", "downloadDir": "D:\\theirs"});
        assert_ne!(content_hash(&here), content_hash(&changed));
    }

    #[test]
    fn a_theme_from_the_other_computer_survives_a_local_edit() {
        let base = serde_json::json!({"theme": "zinc", "homePage": "ce://newtab", "downloadDir": "C:\\mine"});
        let edited = serde_json::json!({"theme": "zinc", "homePage": "https://example.com", "downloadDir": "C:\\mine"});
        let mut disk = serde_json::json!({"theme": "nord", "homePage": "ce://newtab", "downloadDir": "D:\\theirs"});
        overlay_shared_edits(&base, &edited, &mut disk);
        copy_machine_local(&edited, &mut disk);
        assert_eq!(disk["theme"], "nord");
        assert_eq!(disk["homePage"], "https://example.com");
        assert_eq!(disk["downloadDir"], "C:\\mine");
    }

    #[test]
    fn a_local_theme_change_replaces_the_other_computers_theme() {
        let base = serde_json::json!({"theme": "zinc", "homePage": "ce://newtab"});
        let edited = serde_json::json!({"theme": "graphite", "homePage": "ce://newtab"});
        let mut disk = serde_json::json!({"theme": "nord", "homePage": "https://example.com"});
        overlay_shared_edits(&base, &edited, &mut disk);
        assert_eq!(disk["theme"], "graphite");
        assert_eq!(disk["homePage"], "https://example.com");
    }

    #[test]
    fn a_later_write_from_another_computer_is_newer_than_a_higher_revision() {
        let disk = DiskDoc {
            bytes: Vec::new(),
            content: serde_json::json!({"theme": "nord"}),
            stamp: SyncStamp {
                revision: 12,
                machine_id: "other".into(),
                base_revision: 11,
                written_at: 200,
            },
        };
        let row = LedgerRow {
            hash: String::new(),
            revision: 400,
            machine_id: "this".into(),
            base_revision: 399,
            written_at: 100,
            inflight: false,
        };
        assert!(remote_is_newer(&disk, &row));
        let echo = DiskDoc {
            stamp: SyncStamp {
                revision: 12,
                machine_id: "this".into(),
                base_revision: 11,
                written_at: 500,
            },
            ..disk
        };
        assert!(!remote_is_newer(&echo, &row));
    }
}
