//! Joining a shared skill set: map it to an empty or new folder and download its latest
//! revision there.
//!
//! The review lists every file, marks the scripts, and shows possible secrets in the files
//! this Installation already holds. Confirming the review is the acknowledgement for the first
//! download (ADR 0059). The download retains the revision's files with fetch, asks for them
//! ahead of background work (`prefer_fetch`), waits until every one is present, reads each,
//! checks its SHA-256 and size, and writes it atomically with its executable flag. A path the
//! revision's own `skillset.json` rules ignore (a `.git` folder always) is never written. Only
//! then does the folder become a mapping, based on that revision.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cloudless_package_sdk::capabilities::blobs::{BlobDescriptor, BlobState};
use cloudless_package_sdk::{BackendError, CancellationToken};
use serde::Serialize;
use serde_json::json;

use super::{Inner, blocking, descriptors, retain, revision_owner};
use crate::folder::codec::{WriteRefused, hex, sha256};
use crate::folder::mapping::{self, Refusal};
use crate::folder::{Ignore, Mode, write_atomic};
use crate::revision::{Projected, Revision};
use crate::scripts::is_script;
use crate::secrets::{self, Finding};
use crate::service::{self, lock, refused, storage_error};
use crate::store::{JoinRow, StoreError};

/// The skill set is not shared, or is mapped on this Installation already.
pub const NOT_AVAILABLE: &str = "skillsets.not_available";
/// The latest revision changed since the review. Details: `revisionId`, the latest now.
pub const REVISION_CHANGED: &str = "skillsets.revision_changed";
/// The skill set is being joined already.
pub const JOIN_PENDING: &str = "skillsets.join_pending";
/// There is no join of this skill set to cancel.
pub const NO_JOIN: &str = "skillsets.no_join";

/// The most bytes the review reads to look for possible secrets.
const REVIEW_READ_BUDGET: u64 = 8 * 1024 * 1024;
/// The most bytes one read call returns.
const READ_CHUNK: usize = 512 * 1024;

/// One file of the review.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFile {
    pub path: String,
    pub size: u64,
    pub executable: bool,
    pub script: bool,
    pub secrets: Vec<Finding>,
    /// Whether this Installation held the file, so it could be checked for possible secrets.
    pub checked: bool,
}

/// What joining would download.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub folder: String,
    pub folder_exists: bool,
    pub git_root: Option<String>,
    pub revision_id: String,
    pub number: u64,
    pub name: String,
    pub files: Vec<ReviewFile>,
    pub scripts: u64,
    pub bytes: u64,
}

fn reserved(inner: &Inner) -> Result<Vec<String>, BackendError> {
    Ok(lock(&inner.shared.store)
        .reserved_folders()
        .map_err(|error| storage_error(&error))?
        .into_iter()
        .map(|(_, folder)| folder)
        .collect())
}

/// The latest revision of a skill set this Installation can join: shared, and neither mapped
/// nor being joined here.
fn available(inner: &Inner, skill_set_id: &str) -> Result<Projected, BackendError> {
    let latest = inner
        .latest(skill_set_id)
        .ok_or_else(|| BackendError::new(NOT_AVAILABLE, false, json!({})))?;
    let store = lock(&inner.shared.store);
    let mapped = store
        .skill_set(skill_set_id)
        .map_err(|error| storage_error(&error))?
        .is_some_and(|row| row.mapping.is_some());
    if mapped {
        return Err(BackendError::new(NOT_AVAILABLE, false, json!({})));
    }
    if store
        .joins()
        .map_err(|error| storage_error(&error))?
        .iter()
        .any(|join| join.skill_set_id == skill_set_id)
    {
        return Err(BackendError::new(JOIN_PENDING, false, json!({})));
    }
    Ok(latest)
}

/// Checks a folder and describes what joining would download into it, storing nothing.
///
/// # Errors
///
/// Returns `skillsets.not_available`, `skillsets.join_pending`, `skillsets.mapping_refused`
/// (`not_empty` for a folder that holds anything), or a capability error.
pub async fn preview(
    inner: &Arc<Inner>,
    skill_set_id: &str,
    path: &str,
) -> Result<Review, BackendError> {
    let worker = inner.clone();
    let id = skill_set_id.to_owned();
    let requested = path.to_owned();
    let (latest, root, exists) = blocking(move || {
        let latest = available(&worker, &id)?;
        let (root, exists) =
            mapping::check_join_root(&requested, &worker.data_directory, &reserved(&worker)?)
                .map_err(|refusal| refused(&refusal))?;
        Ok((latest, root, exists))
    })
    .await?;
    // Possible secrets can only be found in files this Installation holds already.
    let mut found = std::collections::BTreeMap::new();
    let mut budget = REVIEW_READ_BUDGET;
    for page in descriptors(&latest.revision).chunks(256) {
        for status in inner.blobs.status(page).await? {
            if status.state != BlobState::Present
                || status.blob.size > secrets::MAX_SCANNED_BYTES
                || status.blob.size > budget
            {
                continue;
            }
            budget -= status.blob.size;
            if let Ok(bytes) = read_blob(inner, &status.blob).await {
                found.insert(status.blob.blob_id.clone(), secrets::scan(&bytes));
            }
        }
    }
    let files: Vec<ReviewFile> = latest
        .revision
        .files
        .iter()
        .map(|file| {
            let findings = found.get(&hex(&file.blob_id));
            ReviewFile {
                path: file.path.clone(),
                size: file.size,
                executable: file.executable,
                script: is_script(&file.path, file.executable),
                secrets: findings.cloned().unwrap_or_default(),
                checked: findings.is_some(),
            }
        })
        .collect();
    Ok(Review {
        folder: root.to_string_lossy().into_owned(),
        folder_exists: exists,
        git_root: mapping::git_root(&root),
        revision_id: latest.id.clone(),
        number: latest.number,
        name: latest.revision.name.clone(),
        scripts: files.iter().filter(|file| file.script).count() as u64,
        bytes: files.iter().map(|file| file.size).sum(),
        files,
    })
}

/// Starts a join after the person confirmed the review of `revision_id`.
///
/// # Errors
///
/// Returns `skillsets.revision_changed` when the latest revision is no longer the reviewed
/// one, the refusals of [`preview`], `skillsets.mapping_refused` (`git_working_tree`) when a
/// git working tree was not confirmed, or a storage error.
pub fn start(
    inner: &Inner,
    skill_set_id: &str,
    path: &str,
    revision_id: &str,
    confirm_git: bool,
) -> Result<String, BackendError> {
    let latest = available(inner, skill_set_id)?;
    if latest.id != revision_id {
        return Err(BackendError::new(
            REVISION_CHANGED,
            false,
            json!({ "revisionId": latest.id }),
        ));
    }
    let (root, exists) = mapping::check_join_root(path, &inner.data_directory, &reserved(inner)?)
        .map_err(|refusal| refused(&refusal))?;
    if let Some(git_root) = mapping::git_root(&root).filter(|_| !confirm_git) {
        return Err(refused(&Refusal::GitWorkingTree { git_root }));
    }
    if !exists {
        std::fs::create_dir(&root).map_err(|_| refused(&Refusal::Unreadable))?;
    }
    let folder = root.to_string_lossy().into_owned();
    lock(&inner.shared.store)
        .insert_join(
            skill_set_id,
            &folder,
            &latest.id,
            descriptors(&latest.revision).len() as u64,
        )
        .map_err(|error| match error {
            StoreError::Conflict => refused(&Refusal::OverlappingMapping),
            other => storage_error(&other),
        })?;
    Ok(folder)
}

/// Gives up a join. Files it wrote stay in the folder.
///
/// # Errors
///
/// Returns `skillsets.no_join`, or a storage error.
pub fn cancel(inner: &Inner, skill_set_id: &str) -> Result<(), BackendError> {
    if lock(&inner.shared.store)
        .delete_join(skill_set_id)
        .map_err(|error| storage_error(&error))?
    {
        Ok(())
    } else {
        Err(BackendError::new(NO_JOIN, false, json!({})))
    }
}

pub(crate) async fn read_blob(
    inner: &Arc<Inner>,
    blob: &BlobDescriptor,
) -> Result<Vec<u8>, BackendError> {
    let mut bytes = Vec::with_capacity(usize::try_from(blob.size).unwrap_or(0));
    while (bytes.len() as u64) < blob.size {
        let chunk = inner
            .blobs
            .read(blob, bytes.len() as u64, READ_CHUNK)
            .await?;
        if chunk.is_empty() {
            break;
        }
        bytes.extend(chunk);
    }
    if bytes.len() as u64 != blob.size || hex(&sha256(&bytes)) != blob.sha256 {
        return Err(BackendError::new(
            "skillsets.content_mismatch",
            true,
            json!({}),
        ));
    }
    Ok(bytes)
}

/// The ignore rules a revision carries in its own `skillset.json`, read from its blob, which
/// must be present. `fallback` when the revision has no manifest, or one that is too large or
/// not valid. A `.git` file or folder is ignored either way.
///
/// # Errors
///
/// Returns the blob read's error, so a read that may succeed later is not taken for a missing
/// manifest.
pub(crate) async fn revision_ignore(
    inner: &Arc<Inner>,
    revision: &Revision,
    fallback: Ignore,
) -> Result<Ignore, BackendError> {
    let Some(file) = revision
        .files
        .iter()
        .find(|file| file.path == crate::manifest::MANIFEST)
        .filter(|file| file.size <= crate::manifest::MAX_MANIFEST_BYTES)
    else {
        return Ok(fallback);
    };
    let blob = BlobDescriptor {
        blob_id: hex(&file.blob_id),
        sha256: hex(&file.sha256),
        size: file.size,
    };
    let bytes = read_blob(inner, &blob).await?;
    Ok(crate::manifest::parse(&bytes)
        .ok()
        .and_then(|manifest| Ignore::new(&manifest.ignore).ok())
        .unwrap_or(fallback))
}

async fn update(
    inner: &Arc<Inner>,
    skill_set_id: &str,
    progress: &'static str,
    present: u64,
    error: Option<String>,
) -> Result<(), BackendError> {
    let shared = inner.shared.clone();
    let id = skill_set_id.to_owned();
    let changed = blocking(move || {
        lock(&shared.store)
            .update_join(&id, progress, present, error.as_deref())
            .map_err(|error| storage_error(&error))
    })
    .await?;
    if changed {
        inner.notify();
    }
    Ok(())
}

/// Moves every join forward. Returns whether any is still in progress.
///
/// # Errors
///
/// Returns the first capability or storage error.
pub async fn progress_joins(inner: &Arc<Inner>) -> Result<bool, BackendError> {
    let shared = inner.shared.clone();
    let joins = blocking(move || {
        lock(&shared.store)
            .joins()
            .map_err(|error| storage_error(&error))
    })
    .await?;
    let mut busy = false;
    let mut first_error = None;
    for join in joins {
        if join.progress == "failed" {
            continue;
        }
        busy = true;
        if let Err(error) = advance(inner, &join).await
            && first_error.is_none()
        {
            first_error = Some(error);
        }
    }
    first_error.map_or(Ok(busy), Err)
}

async fn advance(inner: &Arc<Inner>, join: &JoinRow) -> Result<(), BackendError> {
    let revision = inner
        .projection
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .revisions
        .get(&join.revision_id)
        .cloned();
    // The projection is rebuilt on every activation; until then the join waits.
    let Some(revision) = revision else {
        return Ok(());
    };
    let shared = inner.shared.clone();
    let owner_id = join.revision_id.clone();
    let owned = blocking(move || {
        lock(&shared.store)
            .owner(&owner_id)
            .map_err(|error| storage_error(&error))
    })
    .await?;
    if owned != Some((true, true)) {
        retain(inner, &join.revision_id, &revision.revision, true).await?;
    }
    let blobs = descriptors(&revision.revision);
    let mut present = 0_u64;
    let mut waiting_for_key = false;
    let mut unavailable = false;
    for page in blobs.chunks(256) {
        for status in inner.blobs.status(page).await? {
            match status.state {
                BlobState::Present => present += 1,
                BlobState::WaitingForKey => waiting_for_key = true,
                BlobState::Unavailable | BlobState::Failed => unavailable = true,
                BlobState::Absent | BlobState::Queued | BlobState::Fetching => {}
            }
        }
    }
    if present < blobs.len() as u64 {
        inner
            .blobs
            .prefer_fetch(&revision_owner(&join.revision_id))
            .await?;
        let progress = if waiting_for_key {
            "waiting_for_key"
        } else if unavailable {
            "unavailable"
        } else {
            "fetching"
        };
        return update(inner, &join.skill_set_id, progress, present, None).await;
    }
    update(inner, &join.skill_set_id, "writing", present, None).await?;
    let root = PathBuf::from(&join.folder);
    // The revision's own rules decide what the folder holds, as they will for every scan of it.
    let ignore = revision_ignore(inner, &revision.revision, Ignore::defaults()).await?;
    for file in &revision.revision.files {
        if ignore.is_ignored(&file.path, false) {
            continue;
        }
        let blob = BlobDescriptor {
            blob_id: hex(&file.blob_id),
            sha256: hex(&file.sha256),
            size: file.size,
        };
        let bytes = read_blob(inner, &blob).await?;
        let path = file.path.clone();
        let target = file.sha256;
        let executable = file.executable;
        let folder = root.clone();
        let written =
            blocking(move || Ok(write(&folder, &path, &bytes, target, executable))).await?;
        if let Err(code) = written {
            return update(
                inner,
                &join.skill_set_id,
                "failed",
                present,
                Some(code.to_owned()),
            )
            .await;
        }
    }
    let shared = inner.shared.clone();
    let id = join.skill_set_id.clone();
    let name = revision.revision.name.clone();
    blocking(move || {
        let description = crate::manifest::read(&root)
            .ok()
            .and_then(|manifest| manifest.description);
        lock(&shared.store)
            .complete_join(&id, &name, description.as_deref())
            .map_err(|error| storage_error(&error))?;
        shared.sync_watches();
        service::rescan(&shared.store, &id, &CancellationToken::new())?;
        Ok(())
    })
    .await?;
    inner.notify();
    Ok(())
}

/// Writes one joined file. A file already there with the same content (from an interrupted
/// join) only gets its mode set; any other file there stops the join.
fn write(
    root: &Path,
    path: &str,
    bytes: &[u8],
    target: [u8; 32],
    executable: bool,
) -> Result<(), &'static str> {
    let mode = Mode::Executable(executable);
    match write_atomic(root, Path::new(path), bytes, None, mode) {
        Ok(_) => Ok(()),
        Err(WriteRefused::Changed { found: Some(found) }) if found == target => {
            write_atomic(root, Path::new(path), bytes, Some(found), mode)
                .map(|_| ())
                .map_err(|_| "write_failed")
        }
        Err(WriteRefused::Changed { .. }) => Err("folder_changed"),
        Err(_) => Err("write_failed"),
    }
}
