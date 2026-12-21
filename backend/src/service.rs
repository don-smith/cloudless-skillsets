//! What the UI operations do with a folder: inspect it, preview and create a mapping, rescan it,
//! and describe it. Everything here blocks; call it on the blocking pool.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use cloudless_package_sdk::{BackendError, CancellationToken};
use serde::Serialize;
use serde_json::json;

use crate::folder::mapping::{self, Refusal};
use crate::folder::{FileHash, Scan, codec, scan};
use crate::manifest::{self, Manifest, Problem};
use crate::scripts::is_script;
use crate::secrets::{self, Finding};
use crate::store::{IndexedFile, MappingError, ScanRecord, SkillSetRow, Store, StoreError};

/// The most files one skill set folder may hold.
pub const MAX_FILES: usize = 2_000;
/// The most symbolic links and unreadable paths each kept from one scan.
pub const MAX_LISTED_PATHS: usize = 200;
/// The largest Files or skill listing one response carries, in estimated JSON bytes. A response
/// frame holds at most 1 MiB.
pub const MAX_LISTING_BYTES: usize = 640 * 1024;

/// A folder cannot be mapped. Details: `reason`, and `gitRoot` for `git_working_tree`.
pub const MAPPING_REFUSED: &str = "skillsets.mapping_refused";
/// The folder is not a valid skill set. Details: `problems`, the manifest problem codes.
pub const MANIFEST_INVALID: &str = "skillsets.manifest_invalid";
/// A file Cloudless was about to create is in the folder already, so it wrote nothing over it.
/// Details: `path`, relative to the folder.
pub const FILE_EXISTS: &str = "skillsets.file_exists";
/// Cloudless could not write a new file into the folder. Retryable. Details: `path`.
pub const WRITE_FAILED: &str = "skillsets.write_failed";
/// This Installation does not know the skill set.
pub const NOT_FOUND: &str = "skillsets.not_found";
/// The skill set is mapped already.
pub const ALREADY_MAPPED: &str = "skillsets.already_mapped";
/// The skill set is not mapped to a folder.
pub const NOT_MAPPED: &str = "skillsets.not_mapped";
/// A read or write of local state failed. Retryable.
pub const STORAGE_FAILED: &str = "skillsets.storage_failed";
/// The local database was written by a newer version of this Package. Not retryable.
pub const STORAGE_UNSUPPORTED: &str = "skillsets.storage_unsupported";

/// The Backend error for a store failure.
#[must_use]
pub fn storage_error(error: &StoreError) -> BackendError {
    match error {
        StoreError::Storage(_) | StoreError::Conflict => {
            BackendError::new(STORAGE_FAILED, true, json!({}))
        }
        StoreError::UnsupportedSchema(version) => BackendError::new(
            STORAGE_UNSUPPORTED,
            false,
            json!({ "schemaVersion": version }),
        ),
    }
}

pub(crate) fn refused(refusal: &Refusal) -> BackendError {
    let mut details = json!({ "reason": refusal.reason() });
    match refusal {
        Refusal::GitWorkingTree { git_root } => details["gitRoot"] = json!(git_root),
        Refusal::TooManyFiles { limit } => details["limit"] = json!(limit),
        _ => {}
    }
    BackendError::new(MAPPING_REFUSED, false, details)
}

pub(crate) fn not_found() -> BackendError {
    BackendError::new(NOT_FOUND, false, json!({}))
}

pub(crate) fn cancelled() -> BackendError {
    BackendError::new("cancelled", true, json!({}))
}

pub(crate) fn mapping_error(error: MappingError) -> BackendError {
    match error {
        MappingError::NotFound => not_found(),
        MappingError::AlreadyMapped => BackendError::new(ALREADY_MAPPED, false, json!({})),
        MappingError::NotMapped => BackendError::new(NOT_MAPPED, false, json!({})),
        MappingError::FolderTaken => refused(&Refusal::OverlappingMapping),
        MappingError::Store(error) => storage_error(&error),
    }
}

pub(crate) fn lock(store: &Mutex<Store>) -> std::sync::MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new random 128-bit skill set ID, as 32 lowercase hexadecimal characters.
///
/// # Errors
///
/// Returns `skillsets.storage_failed` when the system has no randomness to give.
pub fn new_id() -> Result<String, BackendError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| BackendError::new(STORAGE_FAILED, true, json!({})))?;
    Ok(codec::hex(&bytes))
}

/// What one look at a folder found.
pub struct Inspection {
    pub manifest: Result<Manifest, Vec<Problem>>,
    pub scan: Scan,
    pub files: Vec<IndexedFile>,
}

/// Reads the manifest, scans the folder with its ignore rules, and finds possible secrets in the
/// files whose content changed since `previous` (path → hash and findings).
///
/// # Errors
///
/// Returns `Interrupted` for a cancelled scan, or the I/O error listing the root.
pub fn inspect(
    root: &Path,
    previous: &HashMap<String, (FileHash, Vec<Finding>)>,
    cancel: &CancellationToken,
) -> Result<Inspection, std::io::Error> {
    let manifest = manifest::read(root);
    let rules = manifest::ignore_rules(manifest.as_ref().ok());
    let found = scan(root, &rules, MAX_FILES, &|| cancel.is_cancelled())?;
    let files = found
        .files
        .iter()
        .map(|file| {
            let secrets = match previous.get(&file.path) {
                Some((hash, findings)) if *hash == file.sha256 => findings.clone(),
                _ => find_secrets(&root.join(&file.path), file.size),
            };
            IndexedFile {
                path: file.path.clone(),
                sha256: file.sha256,
                size: file.size,
                executable: file.executable,
                secrets,
            }
        })
        .collect();
    Ok(Inspection {
        manifest,
        scan: found,
        files,
    })
}

fn find_secrets(path: &Path, size: u64) -> Vec<Finding> {
    if size > secrets::MAX_SCANNED_BYTES {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    match File::open(path).and_then(|file| {
        file.take(secrets::MAX_SCANNED_BYTES)
            .read_to_end(&mut bytes)
    }) {
        Ok(_) => secrets::scan(&bytes),
        Err(_) => Vec::new(),
    }
}

pub(crate) fn problem_codes(problems: &[Problem]) -> Vec<String> {
    problems
        .iter()
        .map(|problem| problem.code().to_owned())
        .collect()
}

/// The record of an inspection.
fn record_of(inspection: Inspection) -> ScanRecord {
    let (problem, identity, manifest_problems, manifest_ignore) = match &inspection.manifest {
        Ok(manifest) => (
            None,
            Some((manifest.name.clone(), manifest.description.clone())),
            Vec::new(),
            manifest.ignore.clone(),
        ),
        Err(problems) => (
            Some("manifest_invalid"),
            None,
            problem_codes(problems),
            Vec::new(),
        ),
    };
    ScanRecord {
        problem,
        identity,
        manifest_problems,
        manifest_ignore,
        files: Some(inspection.files),
        symlinks: inspection
            .scan
            .symlinks
            .into_iter()
            .take(MAX_LISTED_PATHS)
            .collect(),
        unreadable: inspection
            .scan
            .unreadable
            .into_iter()
            .take(MAX_LISTED_PATHS)
            .collect(),
        ignored: inspection.scan.ignored,
        truncated: inspection.scan.truncated,
    }
}

/// Rescans one mapped skill set and records what changed. Returns whether the page should
/// refresh. An unmapped or unknown skill set is not an error: there is nothing to scan.
///
/// # Errors
///
/// Returns `cancelled`, or a storage error.
pub fn rescan(
    store: &Mutex<Store>,
    id: &str,
    cancel: &CancellationToken,
) -> Result<bool, BackendError> {
    let (folder, previous) = {
        let store = lock(store);
        let Some(row) = store.skill_set(id).map_err(|error| storage_error(&error))? else {
            return Ok(false);
        };
        let Some(mapping) = row.mapping else {
            return Ok(false);
        };
        let previous: HashMap<String, (FileHash, Vec<Finding>)> = store
            .files(id)
            .map_err(|error| storage_error(&error))?
            .into_iter()
            .map(|file| (file.path, (file.sha256, file.secrets)))
            .collect();
        (mapping.folder, previous)
    };
    let root = PathBuf::from(&folder);
    let record = if !root.is_dir() {
        ScanRecord {
            problem: Some("folder_missing"),
            files: None,
            ..ScanRecord::default()
        }
    } else {
        match inspect(&root, &previous, cancel) {
            Ok(inspection) => record_of(inspection),
            Err(_) if cancel.is_cancelled() => return Err(cancelled()),
            Err(_) => ScanRecord {
                problem: Some("unreadable"),
                files: None,
                ..ScanRecord::default()
            },
        }
    };
    lock(store)
        .record_scan(id, &record)
        .map_err(|error| storage_error(&error))
}

/// What a folder would become as a skill set.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub folder: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub ready: bool,
    pub problems: Vec<String>,
    pub git_root: Option<String>,
    pub files: u64,
    pub scripts: u64,
    pub possible_secrets: u64,
    pub bytes: u64,
    pub skills: u64,
    pub truncated: bool,
    /// What Cloudless can write when the folder lacks only a `skillset.json` (and perhaps a
    /// `README.md`). `None` when the folder has one, or has other problems.
    pub new_manifest: Option<NewManifest>,
}

/// The offer to create a `skillset.json` for a folder that has none.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewManifest {
    /// The README's first `# ` heading, or the folder's name.
    pub suggested_name: String,
    /// Whether a short `README.md` is written too, because the folder has none.
    pub writes_readme: bool,
}

/// The name and description a person gave for a new `skillset.json`.
#[derive(Debug, Clone, Copy)]
pub struct Naming<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
}

/// Whether a folder whose manifest read found `problems` lacks only its `skillset.json`, and
/// perhaps its `README.md`, with nothing else at either path. `Some(writes_readme)` when so.
fn only_missing(root: &Path, problems: &[Problem]) -> Option<bool> {
    let missing = |problem| problems.contains(&problem);
    let only = problems
        .iter()
        .all(|problem| matches!(problem, Problem::ManifestMissing | Problem::ReadmeMissing));
    if !only
        || !missing(Problem::ManifestMissing)
        || !manifest::is_absent(&root.join(manifest::MANIFEST))
    {
        return None;
    }
    let writes_readme = missing(Problem::ReadmeMissing);
    if writes_readme && !manifest::is_absent(&root.join(manifest::README)) {
        return None;
    }
    Some(writes_readme)
}

fn manifest_invalid(problems: &[Problem]) -> BackendError {
    BackendError::new(
        MANIFEST_INVALID,
        false,
        json!({ "problems": problem_codes(problems) }),
    )
}

/// Creates `rel` in `root` with `bytes`, only when nothing is there.
fn create_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<(), BackendError> {
    match codec::write_atomic(root, Path::new(rel), bytes, None, codec::Mode::Keep) {
        Ok(_) => Ok(()),
        Err(
            codec::WriteRefused::Changed { .. }
            | codec::WriteRefused::Symlink
            | codec::WriteRefused::NotAFile,
        ) => Err(BackendError::new(
            FILE_EXISTS,
            false,
            json!({ "path": rel }),
        )),
        Err(_) => Err(BackendError::new(
            WRITE_FAILED,
            true,
            json!({ "path": rel }),
        )),
    }
}

/// Writes the `skillset.json` for `naming`, and a short `README.md` when the folder has none.
/// Neither ever replaces a file: each is written only when nothing is at its path. The README goes
/// first, so a folder is never left with a manifest and no README.
fn write_new_manifest(root: &Path, naming: Naming<'_>) -> Result<(), BackendError> {
    let draft = manifest::draft(naming.name, naming.description)
        .map_err(|problems| manifest_invalid(&problems))?;
    if !manifest::is_absent(&root.join(manifest::MANIFEST)) {
        return Err(BackendError::new(
            FILE_EXISTS,
            false,
            json!({ "path": manifest::MANIFEST }),
        ));
    }
    let readme = root.join(manifest::README);
    if manifest::is_absent(&readme) {
        create_file(root, manifest::README, draft.readme.as_bytes())?;
    } else if !fs::symlink_metadata(&readme).is_ok_and(|metadata| metadata.is_file()) {
        return Err(manifest_invalid(&[Problem::ReadmeMissing]));
    }
    create_file(root, manifest::MANIFEST, &draft.manifest_bytes)
}

fn guard(store: &Mutex<Store>, data_directory: &Path, path: &str) -> Result<PathBuf, BackendError> {
    let mapped: Vec<String> = lock(store)
        .reserved_folders()
        .map_err(|error| storage_error(&error))?
        .into_iter()
        .map(|(_, folder)| folder)
        .collect();
    mapping::check_root(path, data_directory, &mapped).map_err(|refusal| refused(&refusal))
}

/// Checks a folder and describes it, storing nothing.
///
/// # Errors
///
/// Returns `skillsets.mapping_refused` for a folder that cannot be mapped at all, or
/// `cancelled`.
pub fn preview(
    store: &Mutex<Store>,
    data_directory: &Path,
    path: &str,
    cancel: &CancellationToken,
) -> Result<Preview, BackendError> {
    let root = guard(store, data_directory, path)?;
    let inspection = inspect(&root, &HashMap::new(), cancel).map_err(|_| {
        if cancel.is_cancelled() {
            cancelled()
        } else {
            refused(&Refusal::Unreadable)
        }
    })?;
    let paths = inspection.files.iter().map(|file| file.path.as_str());
    let skills = manifest::skills(&root, paths).len() as u64;
    let (name, description, problems) = match &inspection.manifest {
        Ok(manifest) => (
            Some(manifest.name.clone()),
            manifest.description.clone(),
            Vec::new(),
        ),
        Err(problems) => (None, None, problem_codes(problems)),
    };
    let new_manifest = match &inspection.manifest {
        Err(problems) if !inspection.scan.truncated => {
            only_missing(&root, problems).map(|writes_readme| NewManifest {
                suggested_name: manifest::suggested_name(&root),
                writes_readme,
            })
        }
        _ => None,
    };
    let mut problems = problems;
    if inspection.scan.truncated {
        problems.push("too_many_files".to_owned());
    }
    Ok(Preview {
        folder: root.to_string_lossy().into_owned(),
        name,
        description,
        ready: problems.is_empty(),
        problems,
        git_root: mapping::git_root(&root),
        files: inspection.files.len() as u64,
        scripts: inspection
            .files
            .iter()
            .filter(|file| is_script(&file.path, file.executable))
            .count() as u64,
        possible_secrets: inspection
            .files
            .iter()
            .map(|file| file.secrets.len() as u64)
            .sum(),
        bytes: inspection.files.iter().map(|file| file.size).sum(),
        skills,
        truncated: inspection.scan.truncated,
        new_manifest,
    })
}

/// Maps a folder: to a new private skill set, or to the unmapped skill set `existing`. The folder
/// may already hold content; it must hold a valid `skillset.json` and a `README.md`. With
/// `naming`, for a new skill set, Cloudless first creates the `skillset.json` (and a `README.md`
/// when there is none); it never replaces either. Returns the skill set ID.
///
/// # Errors
///
/// Returns `skillsets.mapping_refused`, `skillsets.manifest_invalid`, `skillsets.file_exists`,
/// `skillsets.write_failed`, `skillsets.not_found`, `skillsets.already_mapped`, `cancelled`, or a
/// storage error.
pub fn create(
    store: &Mutex<Store>,
    data_directory: &Path,
    path: &str,
    confirm_git: bool,
    existing: Option<&str>,
    naming: Option<Naming<'_>>,
    cancel: &CancellationToken,
) -> Result<String, BackendError> {
    if let Some(id) = existing {
        let row = lock(store)
            .skill_set(id)
            .map_err(|error| storage_error(&error))?;
        match row {
            None => return Err(not_found()),
            Some(SkillSetRow {
                mapping: Some(_), ..
            }) => {
                return Err(BackendError::new(ALREADY_MAPPED, false, json!({})));
            }
            Some(_) => {}
        }
    }
    let root = guard(store, data_directory, path)?;
    if let Some(naming) = naming {
        // Check what can be checked before writing anything.
        manifest::draft(naming.name, naming.description)
            .map_err(|problems| manifest_invalid(&problems))?;
        if let Some(git_root) = mapping::git_root(&root).filter(|_| !confirm_git) {
            return Err(refused(&Refusal::GitWorkingTree { git_root }));
        }
        write_new_manifest(&root, naming)?;
    }
    let manifest = manifest::read(&root).map_err(|problems| manifest_invalid(&problems))?;
    if let Some(git_root) = mapping::git_root(&root).filter(|_| !confirm_git) {
        return Err(refused(&Refusal::GitWorkingTree { git_root }));
    }
    let inspection = inspect(&root, &HashMap::new(), cancel).map_err(|_| {
        if cancel.is_cancelled() {
            cancelled()
        } else {
            refused(&Refusal::Unreadable)
        }
    })?;
    if inspection.scan.truncated {
        return Err(refused(&Refusal::TooManyFiles { limit: MAX_FILES }));
    }
    let folder = root.to_string_lossy().into_owned();
    let mut store = lock(store);
    // Another mapping may have appeared while the folder was read.
    let mapped: Vec<String> = store
        .reserved_folders()
        .map_err(|error| storage_error(&error))?
        .into_iter()
        .map(|(_, folder)| folder)
        .collect();
    if mapping::overlaps(&root, &mapped) {
        return Err(refused(&Refusal::OverlappingMapping));
    }
    let id = match existing {
        Some(id) => {
            store.map(id, &folder).map_err(mapping_error)?;
            id.to_owned()
        }
        None => {
            let id = new_id()?;
            store
                .create(
                    &id,
                    &folder,
                    &manifest.name,
                    manifest.description.as_deref(),
                )
                .map_err(mapping_error)?;
            id
        }
    };
    store
        .record_scan(&id, &record_of(inspection))
        .map_err(|error| storage_error(&error))?;
    Ok(id)
}

/// Unmaps a skill set and returns the folder its files stay in.
///
/// # Errors
///
/// Returns `skillsets.not_found`, `skillsets.not_mapped`, or a storage error.
pub fn unmap(store: &Mutex<Store>, id: &str) -> Result<String, BackendError> {
    lock(store).unmap(id).map_err(mapping_error)
}

/// One skill in the page's skill index.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillView {
    pub name: String,
    pub description: Option<String>,
    pub path: String,
    pub problem: Option<&'static str>,
}

/// The README as the page renders it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadmeView {
    pub markdown: String,
    pub truncated: bool,
}

/// One skill set as its page shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSetView {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub folder: Option<String>,
    pub last_folder: Option<String>,
    pub agent_enabled: bool,
    pub problem: Option<String>,
    pub manifest_problems: Vec<String>,
    pub readme: Option<ReadmeView>,
    pub skills: Vec<SkillView>,
    /// How many `SKILL.md` files lie outside `skills/<name>/SKILL.md`, which are not read.
    pub outside_skills: u64,
    /// How many files are named `SKILL.md` in another case, such as `skill.md`, which are not read.
    pub misnamed_skills: u64,
}

/// Describes a skill set: its row, its README and its skills.
///
/// # Errors
///
/// Returns `skillsets.not_found`, or a storage error.
pub fn describe(store: &Mutex<Store>, id: &str) -> Result<SkillSetView, BackendError> {
    let (row, files) = {
        let store = lock(store);
        let row = store
            .skill_set(id)
            .map_err(|error| storage_error(&error))?
            .ok_or_else(not_found)?;
        let files = store.files(id).map_err(|error| storage_error(&error))?;
        (row, files)
    };
    let (readme, skills, outside_skills, misnamed_skills) = match &row.mapping {
        Some(mapping) if mapping.problem.as_deref() != Some("folder_missing") => {
            let root = Path::new(&mapping.folder);
            let readme = manifest::readme(root).map(|(markdown, truncated)| ReadmeView {
                markdown,
                truncated,
            });
            let mut budget = MAX_LISTING_BYTES;
            let skills = manifest::skills(root, files.iter().map(|file| file.path.as_str()))
                .into_iter()
                .map_while(|skill| {
                    let cost = 96
                        + skill.name.len()
                        + skill.path.len()
                        + skill.description.as_ref().map_or(0, String::len);
                    budget = budget.checked_sub(cost)?;
                    Some(SkillView {
                        name: skill.name,
                        description: skill.description,
                        path: skill.path,
                        problem: skill.problem,
                    })
                })
                .collect();
            let paths = || files.iter().map(|file| file.path.as_str());
            let outside = manifest::outside_skills(paths());
            let misnamed = manifest::misnamed_skills(paths());
            (
                readme,
                skills,
                u64::try_from(outside).unwrap_or(u64::MAX),
                u64::try_from(misnamed).unwrap_or(u64::MAX),
            )
        }
        _ => (None, Vec::new(), 0, 0),
    };
    Ok(SkillSetView {
        id: row.id,
        name: row.name,
        description: row.description,
        folder: row.mapping.as_ref().map(|mapping| mapping.folder.clone()),
        last_folder: row.last_folder,
        agent_enabled: row.agent_enabled,
        problem: row
            .mapping
            .as_ref()
            .and_then(|mapping| mapping.problem.clone()),
        manifest_problems: row
            .mapping
            .as_ref()
            .map(|mapping| mapping.manifest_problems.clone())
            .unwrap_or_default(),
        readme,
        skills,
        outside_skills,
        misnamed_skills,
    })
}

/// One file as the Files tab shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub path: String,
    pub size: u64,
    pub executable: bool,
    pub script: bool,
    pub secrets: Vec<Finding>,
}

/// The Files tab.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesView {
    pub files: Vec<FileView>,
    pub symlinks: Vec<String>,
    pub unreadable: Vec<String>,
    pub ignored: u64,
    pub default_ignores: Vec<&'static str>,
    pub manifest_ignores: Vec<String>,
    pub truncated: bool,
    /// Base revision → folder, for a shared skill set: the unpublished local edits.
    pub local_edits: Vec<crate::apply::drift::PathChange>,
    /// Base revision → latest revision, while the latest is not applied.
    pub incoming: Vec<crate::apply::drift::PathChange>,
    /// The number of the revision `incoming` leads to.
    pub incoming_number: Option<u64>,
}

/// The file index of a skill set, from its latest scan.
///
/// # Errors
///
/// Returns `skillsets.not_found`, or a storage error.
pub fn files(store: &Mutex<Store>, id: &str) -> Result<FilesView, BackendError> {
    let store = lock(store);
    let row = store
        .skill_set(id)
        .map_err(|error| storage_error(&error))?
        .ok_or_else(not_found)?;
    let indexed = store.files(id).map_err(|error| storage_error(&error))?;
    let total = indexed.len();
    let mut budget = MAX_LISTING_BYTES;
    let files: Vec<FileView> = indexed
        .into_iter()
        .map_while(|file| {
            let cost = 96
                + file.path.len()
                + file
                    .secrets
                    .iter()
                    .map(|finding| 32 + finding.label.len())
                    .sum::<usize>();
            budget = budget.checked_sub(cost)?;
            Some(FileView {
                script: is_script(&file.path, file.executable),
                path: file.path,
                size: file.size,
                executable: file.executable,
                secrets: file.secrets,
            })
        })
        .collect();
    let mapping = row.mapping.unwrap_or(crate::store::MappingRow {
        folder: String::new(),
        problem: None,
        manifest_problems: Vec::new(),
        manifest_ignore: Vec::new(),
        symlinks: Vec::new(),
        unreadable: Vec::new(),
        ignored: 0,
        truncated: false,
    });
    let truncated_listing = files.len() < total;
    Ok(FilesView {
        files,
        symlinks: mapping.symlinks,
        unreadable: mapping.unreadable,
        ignored: mapping.ignored,
        default_ignores: crate::folder::DEFAULT_IGNORES.to_vec(),
        manifest_ignores: mapping.manifest_ignore,
        truncated: mapping.truncated || truncated_listing,
        local_edits: Vec::new(),
        incoming: Vec::new(),
        incoming_number: None,
    })
}

/// Turns the in-app Agent switch on or off.
///
/// # Errors
///
/// Returns `skillsets.not_found`, or a storage error.
pub fn set_agent(store: &Mutex<Store>, id: &str, enabled: bool) -> Result<(), BackendError> {
    if lock(store)
        .set_agent_enabled(id, enabled)
        .map_err(|error| storage_error(&error))?
    {
        Ok(())
    } else {
        Err(not_found())
    }
}
