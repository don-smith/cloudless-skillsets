//! Sharing and publishing: capture a durable intent, then put, append, retain and release.
//!
//! Capture copies the folder's files into the content store (`content/sha256/<sha>` in the
//! Package Data Directory), so an edit made while a publication is in flight cannot change it.
//! Recovery then moves each intent forward: `captured` puts every file under
//! `publication:<operation>` and fixes the canonical bytes (`ready`); `ready` is appended only
//! once a qualified replay and the opening of every stored record show the record is not in the
//! log already, and never twice in one generation (`admitted`); `committed` retains the files
//! under `revision:<record id>`, releases the operation owner and makes the record the mapping's
//! base (`complete`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use cloudless_package_sdk::{BackendError, CancellationToken};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use super::{Inner, blocking, descriptors, operation_owner, retain};
use crate::folder::codec::hex;
use crate::revision::codec::{
    CodecError, MAX_CANONICAL_BYTES, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, colliding_path,
    collision_by, parse_hash, parse_hex, valid_path,
};
use crate::revision::{PURPOSE, Revision, RevisionFile};
use crate::service::{self, cancelled, lock, not_found, problem_codes, storage_error};
use crate::store::{Capture, CapturedFile, Intent, StoreError};

/// The folder in the Package Data Directory that holds captured file contents by SHA-256.
pub const CONTENT_DIRECTORY: &str = "content/sha256";

/// The skill set is shared already: publish instead.
pub const ALREADY_SHARED: &str = "skillsets.already_shared";
/// The skill set is not shared yet: share it first.
pub const NOT_SHARED: &str = "skillsets.not_shared";
/// The mapped folder is not based on the latest revision. Details: `latestNumber`,
/// `baseNumber`.
pub const NOT_ON_LATEST: &str = "skillsets.not_on_latest";
/// The skill set has a share or publish in progress already.
pub const PUBLICATION_PENDING: &str = "skillsets.publication_pending";
/// The pending publication is being appended and cannot be cancelled now.
pub const PUBLICATION_IN_PROGRESS: &str = "skillsets.publication_in_progress";
/// The skill set has no publication to cancel.
pub const NO_PUBLICATION: &str = "skillsets.no_publication";
/// The folder matches its base revision.
pub const NOTHING_TO_PUBLISH: &str = "skillsets.nothing_to_publish";
/// The summary is empty, longer than 280 characters, or has a control character.
pub const SUMMARY_INVALID: &str = "skillsets.summary_invalid";
/// More than 1,000 files. Details: `limit`, `count`.
pub const TOO_MANY_FILES: &str = "skillsets.too_many_files";
/// A file above 16 MiB. Details: `path`, `limit`.
pub const FILE_TOO_LARGE: &str = "skillsets.file_too_large";
/// More than 64 MiB in all. Details: `limit`, `bytes`.
pub const REVISION_TOO_LARGE: &str = "skillsets.revision_too_large";
/// The record would be larger than the record log accepts. Details: `limit`.
pub const RECORD_TOO_LARGE: &str = "skillsets.record_too_large";
/// A path a revision cannot carry (`revision::codec::valid_path`). Details: `path`.
pub const PATH_INVALID: &str = "skillsets.path_invalid";
/// Two paths that would be one file or folder on some file system: they differ only in case or
/// in Unicode normalization, or a file is named like a folder. Details: `path`, `other`.
pub const PATHS_COLLIDE: &str = "skillsets.paths_collide";
/// A file changed while it was being captured. Retryable.
pub const FOLDER_CHANGED: &str = "skillsets.folder_changed";
/// The folder cannot be published as it is. Details: `problem`.
pub const FOLDER_PROBLEM: &str = "skillsets.folder_problem";

/// Share (the first revision) or publish (a revision on the latest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Share,
    Publish,
}

impl Kind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Publish => "publish",
        }
    }
}

fn refuse(code: &str, details: serde_json::Value) -> BackendError {
    BackendError::new(code, false, details)
}

/// The path a captured file has in the content store, relative to the Package Data Directory.
#[must_use]
pub fn content_path(sha256: &str) -> String {
    format!("{CONTENT_DIRECTORY}/{sha256}")
}

/// Checks a summary and returns it trimmed.
///
/// # Errors
///
/// Returns `skillsets.summary_invalid`.
pub fn summary(text: &str, required: bool) -> Result<String, BackendError> {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if (required && count == 0)
        || count > crate::revision::codec::MAX_SUMMARY_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return Err(refuse(SUMMARY_INVALID, json!({ "limit": 280 })));
    }
    Ok(trimmed.to_owned())
}

/// The stricter fold a publisher applies before sending: NFC, Unicode lowercase, then NFC again,
/// so names that differ only in case or in how an accented letter is composed (NFC and NFD)
/// count as one, as they do on macOS. Its refusal is local, so its Unicode tables never decide
/// whether a received revision is valid; the format folds ASCII only.
fn publish_fold(part: &str) -> String {
    part.nfc()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// The limit errors, each with its own code, for a set of files.
fn check_limits(files: &[CapturedFile], name: &str, summary: &str) -> Result<(), BackendError> {
    if files.len() > MAX_FILES {
        return Err(refuse(
            TOO_MANY_FILES,
            json!({ "limit": MAX_FILES, "count": files.len() }),
        ));
    }
    let mut total = 0_u64;
    for file in files {
        if !valid_path(&file.path) {
            return Err(refuse(PATH_INVALID, json!({ "path": file.path })));
        }
        if file.size > MAX_FILE_BYTES {
            return Err(refuse(
                FILE_TOO_LARGE,
                json!({ "path": file.path, "limit": MAX_FILE_BYTES }),
            ));
        }
        total += file.size;
    }
    if let Some(found) = colliding_path(files.iter().map(|file| file.path.as_str()))
        .or_else(|| collision_by(files.iter().map(|file| file.path.as_str()), publish_fold))
    {
        return Err(refuse(
            PATHS_COLLIDE,
            json!({ "path": found.path, "other": found.other }),
        ));
    }
    if total > MAX_TOTAL_BYTES {
        return Err(refuse(
            REVISION_TOO_LARGE,
            json!({ "limit": MAX_TOTAL_BYTES, "bytes": total }),
        ));
    }
    // The record's size does not depend on the blob IDs, so placeholders measure it exactly.
    let probe = Revision {
        author: [0; 32],
        nonce: [0; 16],
        skill_set_id: [0; 16],
        sent_at: 0,
        parent: Some([0; 32]),
        closes: Vec::new(),
        name: name.to_owned(),
        summary: summary.to_owned(),
        files: files
            .iter()
            .enumerate()
            .map(|(index, file)| RevisionFile {
                path: file.path.clone(),
                // Distinct placeholders, so no two files seem to share a blob.
                blob_id: {
                    let mut id = [0; 32];
                    id[..8].copy_from_slice(&(index as u64).to_be_bytes());
                    id
                },
                sha256: [0; 32],
                size: file.size,
                executable: file.executable,
            })
            .collect(),
    };
    match probe.encode() {
        Ok(_) => Ok(()),
        Err(CodecError::RecordTooLarge) => Err(refuse(
            RECORD_TOO_LARGE,
            json!({ "limit": MAX_CANONICAL_BYTES }),
        )),
        Err(_) => Err(refuse(FOLDER_PROBLEM, json!({ "problem": "invalid" }))),
    }
}

/// Copies one file into the content store, checking it is still the file the scan hashed.
fn copy_into_content(
    data_directory: &Path,
    root: &Path,
    file: &CapturedFile,
) -> Result<(), BackendError> {
    let directory = data_directory.join(CONTENT_DIRECTORY);
    let target = directory.join(&file.sha256);
    if target.is_file() {
        return Ok(());
    }
    let storage = |_: std::io::Error| BackendError::new(service::STORAGE_FAILED, true, json!({}));
    fs::create_dir_all(&directory).map_err(storage)?;
    let changed = || BackendError::new(FOLDER_CHANGED, true, json!({ "path": file.path }));
    // Never follow a link someone put in place of the scanned file.
    let (folder, name) =
        crate::folder::codec::resolve(root, Path::new(&file.path)).map_err(|_| changed())?;
    let source_path = folder.join(name);
    if fs::symlink_metadata(&source_path)
        .map_err(|_| changed())?
        .file_type()
        .is_symlink()
    {
        return Err(changed());
    }
    let mut source = File::open(&source_path).map_err(|_| changed())?;
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce)
        .map_err(|_| BackendError::new(service::STORAGE_FAILED, true, json!({})))?;
    let temp = directory.join(format!(".{}.{}.tmp", file.sha256, hex(&nonce)));
    let written = (|| -> Result<(), BackendError> {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(storage)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut size = 0_u64;
        loop {
            let read = source.read(&mut buffer).map_err(|_| changed())?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            out.write_all(&buffer[..read]).map_err(storage)?;
            size += read as u64;
            if size > file.size {
                return Err(changed());
            }
        }
        if size != file.size || hex(&hasher.finalize()) != file.sha256 {
            return Err(changed());
        }
        out.sync_all().map_err(storage)?;
        fs::rename(&temp, &target).map_err(storage)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Removes content-store files no unfinished intent needs. Best effort.
fn sweep_content(inner: &Inner, candidates: &[String]) {
    let Ok(needed) = lock(&inner.shared.store).captured_content() else {
        return;
    };
    let directory = inner.data_directory.join(CONTENT_DIRECTORY);
    for sha in candidates {
        if !needed.contains(sha) && parse_hash(sha).is_some() {
            let _ = fs::remove_file(directory.join(sha));
        }
    }
}

/// Captures a share or publish of a mapped skill set and returns its operation ID.
///
/// # Errors
///
/// Returns the refusal that applies: not found, not mapped, a folder problem, not shared or
/// shared already, not on the latest revision, a pending publication, nothing to publish, a
/// limit, a changed file, `cancelled`, or a storage error.
#[allow(clippy::too_many_lines)]
pub fn capture(
    inner: &Inner,
    skill_set_id: &str,
    kind: Kind,
    summary_text: &str,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    let summary = summary(summary_text, kind == Kind::Publish)?;
    let (row, base, previous) = {
        let store = lock(&inner.shared.store);
        let row = store
            .skill_set(skill_set_id)
            .map_err(|error| storage_error(&error))?
            .ok_or_else(not_found)?;
        let base = store
            .base_revision(skill_set_id)
            .map_err(|error| storage_error(&error))?;
        let previous: HashMap<_, _> = store
            .files(skill_set_id)
            .map_err(|error| storage_error(&error))?
            .into_iter()
            .map(|file| (file.path, (file.sha256, file.secrets)))
            .collect();
        if store
            .pending_intent(skill_set_id)
            .map_err(|error| storage_error(&error))?
            .is_some()
        {
            return Err(refuse(PUBLICATION_PENDING, json!({})));
        }
        (row, base, previous)
    };
    let mapping = row
        .mapping
        .ok_or_else(|| refuse(service::NOT_MAPPED, json!({})))?;
    if let Some(problem) = mapping.problem {
        return Err(refuse(FOLDER_PROBLEM, json!({ "problem": problem })));
    }
    let (latest, closes) = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let history = projection.history(skill_set_id);
        (history.latest().cloned(), history.closes())
    };
    let parent = match (kind, &latest) {
        (Kind::Share, Some(_)) => return Err(refuse(ALREADY_SHARED, json!({}))),
        (Kind::Share, None) => None,
        (Kind::Publish, None) => return Err(refuse(NOT_SHARED, json!({}))),
        (Kind::Publish, Some(latest)) => {
            if base.as_deref() != Some(latest.id.as_str()) {
                let base_number = base.as_ref().and_then(|base| {
                    inner
                        .projection
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .revisions
                        .get(base)
                        .map(|revision| revision.number)
                });
                return Err(refuse(
                    NOT_ON_LATEST,
                    json!({ "latestNumber": latest.number, "baseNumber": base_number }),
                ));
            }
            Some(latest.clone())
        }
    };

    let root = PathBuf::from(&mapping.folder);
    let inspection = service::inspect(&root, &previous, cancel).map_err(|_| {
        if cancel.is_cancelled() {
            cancelled()
        } else {
            refuse(FOLDER_PROBLEM, json!({ "problem": "unreadable" }))
        }
    })?;
    let manifest = inspection.manifest.map_err(|problems| {
        BackendError::new(
            service::MANIFEST_INVALID,
            false,
            json!({ "problems": problem_codes(&problems) }),
        )
    })?;
    if inspection.scan.truncated {
        return Err(refuse(
            TOO_MANY_FILES,
            json!({ "limit": MAX_FILES, "count": inspection.files.len() }),
        ));
    }
    let files: Vec<CapturedFile> = inspection
        .files
        .iter()
        .map(|file| CapturedFile {
            path: file.path.clone(),
            sha256: hex(&file.sha256),
            size: file.size,
            executable: file.executable,
        })
        .collect();
    check_limits(&files, &manifest.name, &summary)?;
    if let Some(parent) = &parent {
        let unchanged = parent.revision.files.len() == files.len()
            && parent.revision.files.iter().zip(&files).all(|(old, new)| {
                old.path == new.path
                    && hex(&old.sha256) == new.sha256
                    && old.executable == new.executable
            });
        if unchanged {
            return Err(refuse(NOTHING_TO_PUBLISH, json!({})));
        }
    }
    for file in &files {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        copy_into_content(&inner.data_directory, &root, file)?;
    }
    let operation_id = service::new_id()?;
    let nonce = service::new_id()?;
    let capture = Capture {
        name: manifest.name,
        summary,
        parent: parent.map(|parent| parent.id),
        // Publishing on the latest closes every other tip known here (up to 16).
        closes,
        nonce,
        sent_at: u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis()),
        )
        .unwrap_or(0),
        files,
    };
    lock(&inner.shared.store)
        .capture_intent(
            &operation_id,
            skill_set_id,
            kind.as_str(),
            &inner.installation,
            &capture,
        )
        .map_err(|error| match error {
            StoreError::Conflict => refuse(PUBLICATION_PENDING, json!({})),
            other => storage_error(&other),
        })?;
    Ok(operation_id)
}

/// Cancels the pending publication of a skill set, unless it is being appended.
///
/// # Errors
///
/// Returns `skillsets.no_publication`, `skillsets.publication_in_progress`, or a storage
/// error.
pub fn cancel(inner: &Inner, skill_set_id: &str) -> Result<(), BackendError> {
    let store = lock(&inner.shared.store);
    let intent = store
        .pending_intent(skill_set_id)
        .map_err(|error| storage_error(&error))?
        .ok_or_else(|| refuse(NO_PUBLICATION, json!({})))?;
    if store
        .cancel_intent(&intent.operation_id)
        .map_err(|error| storage_error(&error))?
    {
        Ok(())
    } else {
        Err(refuse(PUBLICATION_IN_PROGRESS, json!({})))
    }
}

/// What the page shows of a pending publication.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicationView {
    pub operation_id: String,
    pub kind: String,
    pub state: String,
    pub error_code: Option<String>,
    /// Sharing waits for the Workspace creator's Installation to install the Package: the last
    /// attempt failed with `capability_unavailable` while the record log waits for history
    /// access.
    pub waiting_for_creator: bool,
}

/// The view of an intent.
#[must_use]
pub fn view(inner: &Inner, intent: &Intent) -> PublicationView {
    let waiting_for_creator = intent.error_code.as_deref() == Some("capability_unavailable")
        && inner.availability()
            == Some(cloudless_package_sdk::capabilities::record_log::Availability::WaitingForHistoryAccess);
    PublicationView {
        operation_id: intent.operation_id.clone(),
        kind: intent.kind.clone(),
        state: intent.state.clone(),
        error_code: intent.error_code.clone(),
        waiting_for_creator,
    }
}

/// Codes an append fails with only before anything is committed: the Host refused it, or the
/// call never left this process. Any other failure may have committed, so the intent stays
/// admitted until a qualified replay settles it.
const REFUSED_BEFORE_COMMIT: [&str; 5] = [
    "capability_unavailable",
    "capability_request_invalid",
    "host_unavailable",
    "package.invalid_capability_request",
    "package.capability_not_granted",
];

fn refused_before_commit(error: &BackendError) -> bool {
    !error.outcome_uncertain() && REFUSED_BEFORE_COMMIT.contains(&error.code())
}

async fn store<T: Send + 'static>(
    inner: &Arc<Inner>,
    work: impl FnOnce(&mut crate::store::Store) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, BackendError> {
    let shared = inner.shared.clone();
    blocking(move || {
        let mut store = lock(&shared.store);
        work(&mut store).map_err(|error| storage_error(&error))
    })
    .await
}

async fn reload(inner: &Arc<Inner>, operation_id: &str) -> Result<Intent, BackendError> {
    let id = operation_id.to_owned();
    store(inner, move |store| store.intent(&id))
        .await?
        .ok_or_else(not_found)
}

/// Moves every unfinished intent forward. Returns whether any is still unfinished.
///
/// # Errors
///
/// Returns the first error; every intent is still attempted, and each remembers its own error.
pub async fn recover_intents(inner: &Arc<Inner>) -> Result<bool, BackendError> {
    let mut after = String::new();
    let mut first_error = None;
    let mut unfinished = false;
    loop {
        let cursor = after.clone();
        let intents = store(inner, move |store| store.unfinished_intents(&cursor)).await?;
        if intents.is_empty() {
            break;
        }
        for intent in intents {
            after = intent.operation_id.clone();
            let operation_id = intent.operation_id.clone();
            match recover(inner, intent).await {
                Ok(done) => unfinished |= !done,
                Err(error) => {
                    unfinished = true;
                    let code = error.code().to_owned();
                    let id = operation_id.clone();
                    store(inner, move |store| store.intent_error(&id, &code)).await?;
                    inner.notify();
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
    }
    first_error.map_or(Ok(unfinished), Err)
}

/// Builds the record of a captured intent from the descriptors its puts returned.
fn build(
    inner: &Inner,
    intent: &Intent,
    capture: &Capture,
    imported: &BTreeMap<String, (String, u64)>,
) -> Result<Vec<u8>, BackendError> {
    let invalid = || BackendError::new(service::STORAGE_FAILED, false, json!({}));
    let files = capture
        .files
        .iter()
        .map(|file| {
            let (blob_id, size) = imported.get(&file.sha256).ok_or_else(invalid)?;
            if *size != file.size {
                return Err(invalid());
            }
            Ok(RevisionFile {
                path: file.path.clone(),
                blob_id: parse_hash(blob_id).ok_or_else(invalid)?,
                sha256: parse_hash(&file.sha256).ok_or_else(invalid)?,
                size: file.size,
                executable: file.executable,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let revision = Revision {
        author: parse_hash(&inner.installation).ok_or_else(invalid)?,
        nonce: parse_hex::<16>(&capture.nonce).ok_or_else(invalid)?,
        skill_set_id: parse_hex::<16>(&intent.skill_set_id).ok_or_else(invalid)?,
        sent_at: capture.sent_at,
        parent: match &capture.parent {
            None => None,
            Some(parent) => Some(parse_hash(parent).ok_or_else(invalid)?),
        },
        closes: capture
            .closes
            .iter()
            .map(|close| parse_hash(close).ok_or_else(invalid))
            .collect::<Result<_, _>>()?,
        name: capture.name.clone(),
        summary: capture.summary.clone(),
        files,
    };
    revision.encode().map_err(|error| match error {
        CodecError::RecordTooLarge => {
            refuse(RECORD_TOO_LARGE, json!({ "limit": MAX_CANONICAL_BYTES }))
        }
        _ => invalid(),
    })
}

/// Moves one intent forward. Returns whether it is finished.
#[allow(clippy::too_many_lines)]
async fn recover(inner: &Arc<Inner>, mut intent: Intent) -> Result<bool, BackendError> {
    let operation_id = intent.operation_id.clone();
    if intent.state == "captured" {
        let capture = intent.capture.clone().ok_or_else(not_found)?;
        let mut seen = BTreeSet::new();
        for file in &capture.files {
            if !seen.insert(file.sha256.clone()) {
                continue;
            }
            let id = operation_id.clone();
            let imported = store(inner, move |store| store.imported_blobs(&id)).await?;
            if !imported.contains_key(&file.sha256) {
                let blob = inner
                    .blobs
                    .put(
                        &operation_owner(&operation_id),
                        &content_path(&file.sha256),
                        &file.sha256,
                        file.size,
                    )
                    .await?;
                let id = operation_id.clone();
                store(inner, move |store| {
                    store.save_import(&id, &blob.sha256, &blob.blob_id, blob.size)
                })
                .await?;
            }
            if reload(inner, &operation_id).await?.state == "cancelled" {
                break;
            }
        }
        intent = reload(inner, &operation_id).await?;
        if intent.state == "captured" {
            let id = operation_id.clone();
            let imported = store(inner, move |store| store.imported_blobs(&id)).await?;
            let canonical = build(inner, &intent, &capture, &imported)?;
            let id = operation_id.clone();
            store(inner, move |store| store.ready_intent(&id, &canonical)).await?;
            inner.notify();
            intent = reload(inner, &operation_id).await?;
        }
    }

    if matches!(intent.state.as_str(), "ready" | "admitted") {
        let canonical = intent.canonical.clone().ok_or_else(not_found)?;
        let revision = Revision::decode(&canonical)
            .map_err(|_| BackendError::new(service::STORAGE_FAILED, false, json!({})))?;
        let found = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .inputs
            .values()
            .find(|input| {
                input.author == intent.author
                    && input.purpose == PURPOSE
                    && input.revision.as_ref() == Ok(&revision)
            })
            .map(|input| input.id.clone());
        if let Some(record_id) = found {
            let id = operation_id.clone();
            store(inner, move |store| store.committed_intent(&id, &record_id)).await?;
        } else {
            // An append whose outcome is unknown is settled only by a complete, gap-free replay
            // from the start with every stored record opened, and never retried in the
            // generation that admitted it.
            if !inner.qualified.load(Ordering::Acquire)
                || !inner.opened.load(Ordering::Acquire)
                || (intent.state == "admitted"
                    && intent.admitted_generation.as_deref() == Some(&inner.generation))
            {
                return Ok(false);
            }
            let id = operation_id.clone();
            let generation = inner.generation.clone();
            store(inner, move |store| store.admit_intent(&id, &generation)).await?;
            if reload(inner, &operation_id).await?.state == "cancelled" {
                return Ok(false);
            }
            match inner.log.append(PURPOSE, &canonical).await {
                Ok(appended) => {
                    if appended.author != intent.author {
                        return Err(BackendError::new(
                            "skillsets.author_mismatch",
                            false,
                            json!({}),
                        ));
                    }
                    let id = operation_id.clone();
                    let record_id = appended.record_id.to_string();
                    store(inner, move |store| store.committed_intent(&id, &record_id)).await?;
                }
                Err(error) if refused_before_commit(&error) => {
                    // Nothing was appended: the intent may be offered again.
                    let id = operation_id.clone();
                    let code = error.code().to_owned();
                    store(inner, move |store| store.refused_intent(&id, &code)).await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        }
        inner.notify();
        intent = reload(inner, &operation_id).await?;
    }

    if intent.state == "committed" {
        let record_id = intent.record_id.clone().ok_or_else(not_found)?;
        if let Some(canonical) = &intent.canonical {
            let revision = Revision::decode(canonical)
                .map_err(|_| BackendError::new(service::STORAGE_FAILED, false, json!({})))?;
            retain(inner, &record_id, &revision, true).await?;
        }
        inner.blobs.release(&operation_owner(&operation_id)).await?;
        finish(inner, &operation_id).await?;
        return Ok(true);
    }
    if intent.state == "cancelled" {
        inner.blobs.release(&operation_owner(&operation_id)).await?;
        finish(inner, &operation_id).await?;
        return Ok(true);
    }
    Ok(intent.state == "complete")
}

async fn finish(inner: &Arc<Inner>, operation_id: &str) -> Result<(), BackendError> {
    let id = operation_id.to_owned();
    let worker = inner.clone();
    blocking(move || {
        let candidates = lock(&worker.shared.store)
            .finish_intent(&id)
            .map_err(|error| storage_error(&error))?;
        sweep_content(&worker, &candidates);
        Ok(())
    })
    .await?;
    inner.notify();
    Ok(())
}

/// The descriptors of a revision as `retain` takes them. Re-exported for tests.
#[must_use]
pub fn revision_descriptors(
    revision: &Revision,
) -> Vec<cloudless_package_sdk::capabilities::blobs::BlobDescriptor> {
    descriptors(revision)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(count: usize, path_bytes: usize, size: u64) -> Vec<CapturedFile> {
        (0..count)
            .map(|index| {
                let stem = format!("{index:05}");
                CapturedFile {
                    path: format!("{stem}{}", "p".repeat(path_bytes - stem.len())),
                    sha256: "a".repeat(64),
                    size,
                    executable: false,
                }
            })
            .collect()
    }

    fn code(result: Result<(), BackendError>) -> String {
        result.unwrap_err().code().to_owned()
    }

    #[test]
    fn each_limit_has_its_own_refusal() {
        assert!(check_limits(&files(MAX_FILES, 8, 1), "Kit", "").is_ok());
        assert_eq!(
            code(check_limits(&files(MAX_FILES + 1, 8, 1), "Kit", "")),
            TOO_MANY_FILES
        );
        assert_eq!(
            code(check_limits(&files(1, 8, MAX_FILE_BYTES + 1), "Kit", "")),
            FILE_TOO_LARGE
        );
        assert_eq!(
            code(check_limits(&files(5, 8, MAX_FILE_BYTES), "Kit", "")),
            REVISION_TOO_LARGE
        );
        let refused = check_limits(&files(900, 255, 1), "Kit", "").unwrap_err();
        assert_eq!(refused.code(), RECORD_TOO_LARGE);
        assert_eq!(refused.details()["limit"], MAX_CANONICAL_BYTES);
        let mut bad = files(1, 8, 1);
        bad[0].path = "a\\b".to_owned();
        assert_eq!(code(check_limits(&bad, "Kit", "")), PATH_INVALID);
    }

    fn named(paths: &[&str]) -> Vec<CapturedFile> {
        let mut sorted = paths.to_vec();
        sorted.sort_unstable();
        sorted
            .into_iter()
            .map(|path| CapturedFile {
                path: path.to_owned(),
                sha256: "a".repeat(64),
                size: 1,
                executable: false,
            })
            .collect()
    }

    #[test]
    fn colliding_paths_have_their_own_refusal_naming_both() {
        for (pair, path, other) in [
            (["README.md", "readme.md"], "readme.md", "README.md"),
            (["x/A/y", "x/a/z"], "x/a/z", "x/A/y"),
            (["a", "a/b"], "a/b", "a"),
            // Valid in the format, which folds ASCII only, but one name on macOS.
            (["\u{c9}.md", "\u{e9}.md"], "\u{e9}.md", "\u{c9}.md"),
            (["e\u{301}.md", "\u{e9}.md"], "\u{e9}.md", "e\u{301}.md"),
            (["Caf\u{c9}/a", "caf\u{e9}/b"], "caf\u{e9}/b", "Caf\u{c9}/a"),
        ] {
            let refused = check_limits(&named(&pair), "Kit", "").unwrap_err();
            assert_eq!(refused.code(), PATHS_COLLIDE, "{pair:?}");
            assert_eq!(refused.details()["path"], path, "{pair:?}");
            assert_eq!(refused.details()["other"], other, "{pair:?}");
        }
        assert!(check_limits(&named(&["\u{e9}.md", "e.md", "x/A/y", "x/A/z"]), "Kit", "").is_ok());
        assert_eq!(
            code(check_limits(&named(&[".g\u{200C}it/config"]), "Kit", "")),
            PATH_INVALID
        );
    }

    #[test]
    fn a_summary_is_trimmed_and_bounded() {
        assert_eq!(summary("  Clearer  ", true).unwrap(), "Clearer");
        assert_eq!(summary("", false).unwrap(), "");
        assert_eq!(summary("   ", true).unwrap_err().code(), SUMMARY_INVALID);
        assert!(summary(&"é".repeat(280), true).is_ok());
        assert_eq!(
            summary(&"é".repeat(281), true).unwrap_err().code(),
            SUMMARY_INVALID
        );
        assert_eq!(
            summary("a\u{7}b", true).unwrap_err().code(),
            SUMMARY_INVALID
        );
    }
}
