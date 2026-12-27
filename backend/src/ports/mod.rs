//! The Skill Sets Port Contract 1.1 (`ports.json`): the agent surface (ADR 0059).
//!
//! An agent reads the guide, lists skill sets and skills, reads a skill and its files, lists
//! revisions, and reviews an incoming revision. A Person can also share a private skill set,
//! publish a revision, and cancel a publication not yet offered. Mapping, joining, unmapping,
//! applying, overwriting, acknowledging and the Agent switch stay UI requests only.
//!
//! Who sees what follows the Host-authored [`PortActor`]:
//!
//! - a Person must be this Installation's Person (another one is refused) and sees every skill
//!   set here, with its folder path;
//! - an Agent sees only the skill sets with the in-app Agent switch on, never a folder path, and
//!   cannot share, publish or cancel a publication. A skill set it cannot see is
//!   `skillsets.not_found`.
//!
//! Files are read from the mapped folder as it is now, the same files external agents see.
//!
//! The contract identity equals the Package identity, which the Host gives at run time. The
//! router needs a fixed key when Ports are registered, before any `initialize` frame, so Ports
//! are registered under [`OWN_CONTRACT`], and [`Provider`] maps the runtime contract onto it.

mod provider;
#[cfg(test)]
mod tests;
mod text;

use std::fs;
use std::path::{Path, PathBuf};

use cloudless_package_sdk::ports::PortActor;
use cloudless_package_sdk::{BackendError, Context, Empty, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub use provider::Provider;

use crate::apply::IncomingReview;
use crate::apply::drift::{Change, PathChange};
use crate::folder::Ignore;
use crate::folder::codec::{self, TEMP_SUFFIX, WriteRefused};
use crate::revision::codec::{MAX_FILE_BYTES, MAX_SUMMARY_CHARS, valid_path};
use crate::scripts::is_script;
use crate::secrets::Finding;
use crate::service::{NOT_FOUND, NOT_MAPPED, lock, storage_error};
use crate::sharing::SHARING_UNAVAILABLE;
use crate::sharing::publish::{FILE_TOO_LARGE, FOLDER_PROBLEM, Kind};
use crate::store::SkillSetSummary;
use crate::worker::Shared;
use crate::{State, changes, manifest, publish, summaries};

/// The key the router holds this Package's Ports under. [`Provider`] rewrites a dispatch for the
/// runtime contract identity to it, and refuses any other contract.
pub const OWN_CONTRACT: &str = "self";

/// The actor may not do this: a Person of another Installation, or an Agent publishing.
pub const ACTOR_UNAUTHORIZED: &str = "skillsets.actor_unauthorized";
/// The skill set has no skill at that path.
pub const SKILL_NOT_FOUND: &str = "skillsets.skill_not_found";
/// A path outside the skill set, through a symbolic link, or ignored. Details: `reason`.
pub const PATH_REFUSED: &str = "skillsets.path_refused";
/// No regular file at that path.
pub const FILE_NOT_FOUND: &str = "skillsets.file_not_found";
/// The file is not UTF-8 text.
pub const FILE_NOT_TEXT: &str = "skillsets.file_not_text";
/// The offset is past the end or inside a character.
pub const INVALID_OFFSET: &str = "skillsets.invalid_offset";

/// The Host's bound on one Port value (`MAX_UI_PAYLOAD_BYTES` in the contract crate, which a test
/// pins this to). A Package depends only on the SDK, so the bound is restated here.
pub const PORT_VALUE_BYTES: usize = 256 * 1024;
/// The most JSON-encoded text one `file.read` page carries.
pub const PAGE_BYTES: usize = 96 * 1024;
/// The most JSON-encoded `SKILL.md` text one `skill.read` carries.
pub const SKILL_TEXT_BYTES: usize = 96 * 1024;
/// The most files `skill.read` lists.
pub const MAX_SKILL_FILES: usize = 500;
/// The most revisions one `revision.list` page holds.
pub const REVISION_PAGE: usize = 64;
/// The most entries `skillset.list` and `skill.list` return.
pub const MAX_LISTED: usize = 512;
/// The most bytes the entries of one `skillset.list` or `skill.list` response take.
const LIST_BUDGET: usize = 160 * 1024;
/// The most `skills/*` folders read per skill set.
const MAX_SKILL_FOLDERS: usize = 1_000;
/// The longest publisher label a revision carries.
const MAX_PUBLISHER_CHARS: usize = 256;
/// The most entries each list of one `revision.review` answer holds.
pub const MAX_REVIEW_ENTRIES: usize = 1_000;
/// The most bytes the lists of one `revision.review` answer take together.
const REVIEW_BUDGET: usize = 96 * 1024;

pub const GUIDE: &str = "runtime.guide";
pub const SKILLSET_LIST: &str = "skillset.list";
pub const SKILL_LIST: &str = "skill.list";
pub const SKILL_READ: &str = "skill.read";
pub const FILE_READ: &str = "file.read";
pub const REVISION_LIST: &str = "revision.list";
pub const REVISION_PUBLISH: &str = "revision.publish";
pub const SKILLSET_SHARE: &str = "skillset.share";
pub const PUBLICATION_CANCEL: &str = "revision.publication.cancel";
pub const REVISION_REVIEW: &str = "revision.review";
pub const CHANGED: &str = "skillsets.changed";

fn refuse(code: &str, details: serde_json::Value) -> BackendError {
    BackendError::new(code, false, details)
}

/// Who is asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Viewer {
    Person,
    Agent,
}

/// A Person must be this Installation; an Agent is Host-derived and accepted as given.
fn viewer(context: &Context<State>, actor: &PortActor) -> Result<Viewer, BackendError> {
    match actor {
        PortActor::Person { identity }
            if *identity == context.initialization().installation().identity =>
        {
            Ok(Viewer::Person)
        }
        PortActor::Person { .. } => Err(refuse(ACTOR_UNAUTHORIZED, json!({}))),
        PortActor::Agent { .. } => Ok(Viewer::Agent),
    }
}

/// Only this Installation's Person may do this: an Agent is refused before anything is read.
fn person_only(context: &Context<State>, actor: &PortActor) -> Result<(), BackendError> {
    if viewer(context, actor)? == Viewer::Person {
        Ok(())
    } else {
        Err(refuse(ACTOR_UNAUTHORIZED, json!({})))
    }
}

/// The skill sets `viewer` can see.
fn visible(list: Vec<SkillSetSummary>, viewer: Viewer) -> Vec<SkillSetSummary> {
    list.into_iter()
        .filter(|summary| viewer == Viewer::Person || summary.agent_enabled)
        .collect()
}

/// One skill set `viewer` can see, or `skillsets.not_found`.
async fn find(
    context: &Context<State>,
    viewer: Viewer,
    id: &str,
) -> Result<SkillSetSummary, BackendError> {
    visible(summaries(context).await?, viewer)
        .into_iter()
        .find(|summary| summary.id == id)
        .ok_or_else(|| refuse(NOT_FOUND, json!({})))
}

/// The one state a Port shows for a skill set.
fn state(summary: &SkillSetSummary) -> &'static str {
    if summary.folder.is_none() {
        return if summary.joining {
            "joining"
        } else {
            "unmapped"
        };
    }
    match summary.incoming {
        Some("needs_ack") => "waiting_for_acknowledgement",
        Some("held") => "held",
        Some("applying") => "applying",
        Some("failed") => "apply_failed",
        _ if summary.split => "split",
        _ if summary.edited => "edited",
        _ => "in_step",
    }
}

// ---------------------------------------------------------------- skillset.list

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillSetEntry {
    skill_set_id: String,
    name: String,
    sharing: &'static str,
    latest_revision: Option<u64>,
    state: &'static str,
    split: bool,
    edited: bool,
    agent_enabled: bool,
    problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillSetListResponse {
    skill_sets: Vec<SkillSetEntry>,
    truncated: bool,
}

/// Reported for a mapped folder with `SKILL.md` files outside `skills/<name>/SKILL.md`, when the
/// folder has no other problem. The contract's `problem` is free text, so this adds no schema.
const SKILLS_OUTSIDE_LAYOUT: &str = "skills_outside_layout";

/// Reported for a mapped folder with files named `SKILL.md` in another case, such as `skill.md`,
/// when the folder has no other problem and no skills outside the layout.
const SKILL_MD_CASE: &str = "skill_md_case";

/// What a Port reports as wrong with a skill set's folder: the latest scan's problem, or else
/// skills outside the layout, or else skill files named in the wrong case. The preparation pass
/// fixes the last two together.
fn problem(summary: &SkillSetSummary) -> Option<String> {
    if summary.problem.is_some() {
        return summary.problem.clone();
    }
    // Not mapped here: nothing was scanned.
    summary.folder.as_ref()?;
    if summary.outside_skills > 0 {
        Some(SKILLS_OUTSIDE_LAYOUT.to_owned())
    } else if summary.misnamed_skills > 0 {
        Some(SKILL_MD_CASE.to_owned())
    } else {
        None
    }
}

fn skill_set_list(list: Vec<SkillSetSummary>, viewer: Viewer) -> SkillSetListResponse {
    let list = visible(list, viewer);
    let total = list.len();
    let mut budget = LIST_BUDGET;
    let skill_sets: Vec<SkillSetEntry> = list
        .into_iter()
        .take(MAX_LISTED)
        .map(|summary| SkillSetEntry {
            state: state(&summary),
            problem: problem(&summary),
            sharing: if summary.sharing == "private" {
                "private"
            } else {
                "shared"
            },
            skill_set_id: summary.id,
            name: summary.name,
            latest_revision: summary.revision,
            split: summary.split,
            edited: summary.edited,
            agent_enabled: summary.agent_enabled,
            folder: summary.folder.filter(|_| viewer == Viewer::Person),
        })
        .map_while(|entry| {
            let cost = 256
                + entry.name.len()
                + entry
                    .folder
                    .as_ref()
                    .map_or(0, |folder| text::json_len(folder));
            budget = budget.checked_sub(cost)?;
            Some(entry)
        })
        .collect();
    SkillSetListResponse {
        truncated: skill_sets.len() < total,
        skill_sets,
    }
}

// ---------------------------------------------------------------- folders

/// The mapped folder of a skill set and its ignore rules.
struct Mapped {
    root: PathBuf,
    ignore: Ignore,
}

/// The folder a visible skill set is mapped to here, or `skillsets.not_mapped`.
fn mapped(shared: &Shared, id: &str) -> Result<Mapped, BackendError> {
    let row = lock(&shared.store)
        .skill_set(id)
        .map_err(|error| storage_error(&error))?;
    let mapping = row
        .and_then(|row| row.mapping)
        .ok_or_else(|| refuse(NOT_MAPPED, json!({})))?;
    let root = PathBuf::from(&mapping.folder);
    if !root.is_dir() {
        return Err(refuse(
            FOLDER_PROBLEM,
            json!({ "problem": "folder_missing" }),
        ));
    }
    let ignore = Ignore::new(&mapping.manifest_ignore).unwrap_or_else(|_| Ignore::defaults());
    Ok(Mapped { root, ignore })
}

/// Checks a path a caller gave and returns the regular file it names, with its metadata.
fn regular_file(mapped: &Mapped, path: &str) -> Result<(PathBuf, fs::Metadata), BackendError> {
    let reason = |reason: &str| refuse(PATH_REFUSED, json!({ "reason": reason }));
    if !valid_path(path) {
        return Err(reason("outside"));
    }
    if path.ends_with(TEMP_SUFFIX) {
        return Err(refuse(FILE_NOT_FOUND, json!({})));
    }
    if mapped.ignore.is_ignored(path, false) {
        return Err(reason("ignored"));
    }
    let (folder, name) = match codec::resolve(&mapped.root, Path::new(path)) {
        Ok(found) => found,
        Err(WriteRefused::Symlink) => return Err(reason("symlink")),
        Err(WriteRefused::OutsideRoot) => return Err(reason("outside")),
        Err(_) => return Err(refuse(FILE_NOT_FOUND, json!({}))),
    };
    let full = folder.join(name);
    match fs::symlink_metadata(&full) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(reason("symlink")),
        Ok(metadata) if metadata.is_file() => Ok((full, metadata)),
        _ => Err(refuse(FILE_NOT_FOUND, json!({}))),
    }
}

/// The paths `skills/<folder>/SKILL.md` in the folder now, skipping links and ignored paths.
fn skill_files(mapped: &Mapped) -> Vec<String> {
    let Ok(entries) = fs::read_dir(mapped.root.join("skills")) else {
        return Vec::new();
    };
    if fs::symlink_metadata(mapped.root.join("skills")).is_ok_and(|m| m.file_type().is_symlink())
        || mapped.ignore.is_ignored("skills", true)
    {
        return Vec::new();
    }
    let mut paths: Vec<String> = entries
        .filter_map(Result::ok)
        .take(MAX_SKILL_FOLDERS)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !mapped.ignore.is_ignored(&format!("skills/{name}"), true))
        .map(|name| format!("skills/{name}/SKILL.md"))
        .filter(|path| {
            !mapped.ignore.is_ignored(path, false)
                && fs::symlink_metadata(mapped.root.join(path)).is_ok_and(|m| m.is_file())
        })
        .collect();
    paths.sort();
    paths
}

/// One file of a folder listing.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileEntry {
    path: String,
    size: u64,
    executable: bool,
    script: bool,
}

/// The files under `rel` (a folder relative to the root), sorted, at most `limit`, without
/// following links or entering ignored folders. Returns whether there were more.
fn list_files(mapped: &Mapped, rel: &str, limit: usize) -> (Vec<FileEntry>, bool) {
    fn walk(mapped: &Mapped, rel: &str, limit: usize, out: &mut Vec<FileEntry>) -> bool {
        let Ok(entries) = fs::read_dir(mapped.root.join(rel)) else {
            return false;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.ends_with(TEMP_SUFFIX) {
                continue;
            }
            let path = format!("{rel}/{name}");
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                if !mapped.ignore.matches(&path, true) && walk(mapped, &path, limit, out) {
                    return true;
                }
                continue;
            }
            if !metadata.is_file() || mapped.ignore.matches(&path, false) {
                continue;
            }
            if out.len() >= limit {
                return true;
            }
            let executable = codec::is_executable(&metadata);
            out.push(FileEntry {
                script: is_script(&path, executable),
                path,
                size: metadata.len(),
                executable,
            });
        }
        false
    }
    let mut out = Vec::new();
    let truncated = walk(mapped, rel, limit, &mut out);
    (out, truncated)
}

// ---------------------------------------------------------------- skill.list

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SkillListRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    skill_set_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillEntry {
    skill_set_id: String,
    skill_set_name: String,
    name: String,
    description: Option<String>,
    path: String,
    problem: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillListResponse {
    skills: Vec<SkillEntry>,
    truncated: bool,
}

fn skill_list(
    shared: &Shared,
    sets: &[SkillSetSummary],
    name: Option<&str>,
) -> Result<SkillListResponse, BackendError> {
    let wanted = name.map(str::to_lowercase);
    let mut skills = Vec::new();
    let mut truncated = false;
    let mut budget = LIST_BUDGET;
    for summary in sets.iter().filter(|summary| summary.folder.is_some()) {
        let mapped = match mapped(shared, &summary.id) {
            Ok(mapped) => mapped,
            Err(error) if error.code() == NOT_MAPPED || error.code() == FOLDER_PROBLEM => continue,
            Err(error) => return Err(error),
        };
        let paths = skill_files(&mapped);
        for skill in manifest::skills(&mapped.root, paths.iter().map(String::as_str)) {
            if wanted
                .as_ref()
                .is_some_and(|wanted| skill.name.to_lowercase() != *wanted)
            {
                continue;
            }
            let cost = 192
                + text::json_len(&summary.name)
                + text::json_len(&skill.name)
                + text::json_len(&skill.path)
                + skill.description.as_deref().map_or(0, text::json_len);
            match budget.checked_sub(cost) {
                Some(left) if skills.len() < MAX_LISTED => budget = left,
                _ => {
                    truncated = true;
                    break;
                }
            }
            skills.push(SkillEntry {
                skill_set_id: summary.id.clone(),
                skill_set_name: summary.name.clone(),
                name: skill.name,
                description: skill.description,
                path: skill.path,
                problem: skill.problem,
            });
        }
        if truncated {
            break;
        }
    }
    Ok(SkillListResponse { skills, truncated })
}

// ---------------------------------------------------------------- skill.read

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadRequest {
    skill_set_id: String,
    path: String,
    #[serde(default)]
    offset: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SkillReadRequest {
    skill_set_id: String,
    path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillReadResponse {
    skill_set_id: String,
    path: String,
    name: String,
    description: Option<String>,
    markdown: String,
    markdown_truncated: bool,
    files: Vec<FileEntry>,
    files_truncated: bool,
}

fn skill_read(
    shared: &Shared,
    skill_set_id: &str,
    path: &str,
) -> Result<SkillReadResponse, BackendError> {
    let mapped = mapped(shared, skill_set_id)?;
    let folder = path
        .strip_prefix("skills/")
        .filter(|folder| !folder.is_empty() && !folder.contains('/'))
        .ok_or_else(|| refuse(SKILL_NOT_FOUND, json!({})))?;
    let skill_md = format!("skills/{folder}/SKILL.md");
    let (file, _) = regular_file(&mapped, &skill_md).map_err(|error| {
        if error.code() == FILE_NOT_FOUND {
            refuse(SKILL_NOT_FOUND, json!({}))
        } else {
            error
        }
    })?;
    let mut bytes = Vec::new();
    {
        use std::io::Read as _;
        fs::File::open(&file)
            .and_then(|handle| {
                handle
                    .take(manifest::MAX_SKILL_BYTES)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| refuse(FILE_NOT_FOUND, json!({})))?;
    }
    let skill_text = String::from_utf8_lossy(&bytes);
    let cut = text::json_prefix(&skill_text, SKILL_TEXT_BYTES);
    let skill = manifest::skills(&mapped.root, [skill_md.as_str()])
        .into_iter()
        .next()
        .ok_or_else(|| refuse(SKILL_NOT_FOUND, json!({})))?;
    let (files, files_truncated) =
        list_files(&mapped, &format!("skills/{folder}"), MAX_SKILL_FILES);
    Ok(SkillReadResponse {
        skill_set_id: skill_set_id.to_owned(),
        path: skill.path,
        name: skill.name,
        description: skill.description,
        markdown_truncated: cut < skill_text.len()
            || fs::metadata(&file).is_ok_and(|m| m.len() > manifest::MAX_SKILL_BYTES),
        markdown: skill_text[..cut].to_owned(),
        files,
        files_truncated,
    })
}

// ---------------------------------------------------------------- file.read

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileReadResponse {
    path: String,
    offset: u64,
    next_offset: Option<u64>,
    total_bytes: u64,
    sha256: String,
    executable: bool,
    script: bool,
    text: String,
}

fn file_read(
    shared: &Shared,
    skill_set_id: &str,
    path: &str,
    offset: u64,
) -> Result<FileReadResponse, BackendError> {
    let mapped = mapped(shared, skill_set_id)?;
    let (file, metadata) = regular_file(&mapped, path)?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(refuse(
            FILE_TOO_LARGE,
            json!({ "path": path, "limit": MAX_FILE_BYTES }),
        ));
    }
    let mut bytes = Vec::new();
    {
        use std::io::Read as _;
        fs::File::open(&file)
            .and_then(|handle| handle.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|_| refuse(FILE_NOT_FOUND, json!({})))?;
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(refuse(
            FILE_TOO_LARGE,
            json!({ "path": path, "limit": MAX_FILE_BYTES }),
        ));
    }
    let sha256 = codec::hex(&codec::sha256(&bytes));
    let content = match String::from_utf8(bytes) {
        Ok(content) if !content.contains('\0') => content,
        _ => return Err(refuse(FILE_NOT_TEXT, json!({ "path": path }))),
    };
    let start = usize::try_from(offset)
        .ok()
        .filter(|start| content.is_char_boundary(*start))
        .ok_or_else(|| refuse(INVALID_OFFSET, json!({ "totalBytes": content.len() })))?;
    let rest = &content[start..];
    let taken = text::json_prefix(rest, PAGE_BYTES);
    let end = start + taken;
    let executable = codec::is_executable(&metadata);
    Ok(FileReadResponse {
        path: path.to_owned(),
        offset,
        next_offset: (end < content.len()).then_some(end as u64),
        total_bytes: content.len() as u64,
        sha256,
        executable,
        script: is_script(path, executable),
        text: rest[..taken].to_owned(),
    })
}

// ---------------------------------------------------------------- revision.list

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevisionListRequest {
    skill_set_id: String,
    #[serde(default)]
    offset: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionEntry {
    revision_id: String,
    number: u64,
    parent_id: Option<String>,
    publisher: String,
    publisher_key: String,
    sent_at: u64,
    summary: String,
    changes_scripts: bool,
    file_count: u64,
    latest: bool,
    tip: bool,
    base: bool,
    branch: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionListResponse {
    revisions: Vec<RevisionEntry>,
    split: bool,
    next_offset: Option<u64>,
}

async fn revision_list(
    context: &Context<State>,
    skill_set_id: &str,
    offset: u64,
) -> Result<RevisionListResponse, BackendError> {
    let Some(sharing) = context.state().sharing.as_ref() else {
        return Ok(RevisionListResponse {
            revisions: Vec::new(),
            split: false,
            next_offset: None,
        });
    };
    let inner = sharing.inner.clone();
    let (tips, split) = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let history = projection.history(skill_set_id);
        let tips: Vec<String> = history.tips().iter().map(|tip| tip.id.clone()).collect();
        (tips, history.split())
    };
    let listed = crate::sharing::view::revisions(&inner, skill_set_id)
        .await?
        .revisions;
    let start = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(listed.len());
    let end = (start + REVISION_PAGE).min(listed.len());
    let revisions = listed[start..end]
        .iter()
        .cloned()
        .map(|revision| RevisionEntry {
            tip: tips.contains(&revision.revision_id),
            publisher: revision
                .publisher
                .chars()
                .take(MAX_PUBLISHER_CHARS)
                .collect(),
            revision_id: revision.revision_id,
            number: revision.number,
            parent_id: revision.parent_id,
            publisher_key: revision.publisher_key,
            sent_at: revision.sent_at,
            summary: revision.summary,
            changes_scripts: revision.changes_scripts,
            file_count: revision.file_count,
            latest: revision.latest,
            base: revision.base,
            branch: revision.branch,
        })
        .collect();
    Ok(RevisionListResponse {
        revisions,
        split,
        next_offset: (end < listed.len()).then_some(end as u64),
    })
}

// ---------------------------------------------------------------- revision.publish

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PublishRequest {
    skill_set_id: String,
    summary: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdRequest {
    skill_set_id: String,
}

// ---------------------------------------------------------------- revision.review

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewChangeEntry {
    path: String,
    change: Change,
    script: bool,
    executable: bool,
    size: u64,
    secrets: Vec<Finding>,
    checked: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionReviewResponse {
    skill_set_id: String,
    revision_id: String,
    number: u64,
    base_number: u64,
    sent_at: u64,
    publisher: String,
    summary: String,
    state: &'static str,
    acknowledged: bool,
    scripts: u64,
    change_count: u64,
    changes: Vec<ReviewChangeEntry>,
    edit_count: u64,
    edits: Vec<PathChange>,
    overlapping: Vec<String>,
    truncated: bool,
}

/// The Port vocabulary for an incoming revision's state, as `skillset.list` words it.
fn incoming_state(state: &str) -> &'static str {
    match state {
        "needs_ack" => "waiting_for_acknowledgement",
        "applying" => "applying",
        "failed" => "apply_failed",
        _ => "held",
    }
}

/// What a Port shows of a review: no folder path and no overwrite token, since overwriting is
/// not a Port, and lists bounded by count and size so the answer stays under the Port bound.
fn revision_review(skill_set_id: String, review: IncomingReview) -> RevisionReviewResponse {
    // `None` once the byte budget ran out: every later list is cut too.
    let mut budget = Some(REVIEW_BUDGET);
    let mut truncated = false;
    let mut take = |cost: usize, taken: usize| {
        let left = budget.and_then(|budget| budget.checked_sub(cost));
        if left.is_none() {
            budget = None;
        }
        if left.is_none() || taken >= MAX_REVIEW_ENTRIES {
            truncated = true;
            return false;
        }
        budget = left;
        true
    };
    let change_count = review.changes.len() as u64;
    let mut changes = Vec::new();
    for change in review.changes {
        let cost = 128
            + text::json_len(&change.path)
            + change
                .secrets
                .iter()
                .map(|finding| 32 + text::json_len(&finding.label))
                .sum::<usize>();
        if !take(cost, changes.len()) {
            break;
        }
        changes.push(ReviewChangeEntry {
            path: change.path,
            change: change.change,
            script: change.script,
            executable: change.executable,
            size: change.size,
            secrets: change.secrets,
            checked: change.checked,
        });
    }
    let edit_count = review.edits.len() as u64;
    let mut edits = Vec::new();
    for edit in review.edits {
        if !take(64 + text::json_len(&edit.path), edits.len()) {
            break;
        }
        edits.push(edit);
    }
    let mut overlapping = Vec::new();
    for path in review.overlapping {
        if !take(8 + text::json_len(&path), overlapping.len()) {
            break;
        }
        overlapping.push(path);
    }
    RevisionReviewResponse {
        skill_set_id,
        revision_id: review.revision_id,
        number: review.number,
        base_number: review.base_number,
        sent_at: review.sent_at,
        publisher: review.publisher.chars().take(MAX_PUBLISHER_CHARS).collect(),
        summary: review.summary,
        state: incoming_state(review.state),
        acknowledged: review.acknowledged,
        scripts: review.scripts,
        change_count,
        changes,
        edit_count,
        edits,
        overlapping,
        truncated,
    }
}

/// The sharing of this activation, or `skillsets.sharing_unavailable`.
fn sharing(
    context: &Context<State>,
) -> Result<std::sync::Arc<crate::sharing::Inner>, BackendError> {
    context
        .state()
        .sharing
        .as_ref()
        .map(|sharing| sharing.inner.clone())
        .ok_or_else(|| refuse(SHARING_UNAVAILABLE, json!({})))
}

// ---------------------------------------------------------------- the guide

#[derive(Debug, Serialize)]
struct GuideResponse {
    markdown: String,
}

/// The guide, with its numbers taken from the limits the Backend enforces.
#[must_use]
pub fn guide() -> String {
    include_str!("guide.md")
        .replace("{page_kib}", &(PAGE_BYTES / 1024).to_string())
        .replace(
            "{max_file_mib}",
            &(MAX_FILE_BYTES / (1024 * 1024)).to_string(),
        )
        .replace("{revision_page}", &REVISION_PAGE.to_string())
        .replace("{summary_max}", &MAX_SUMMARY_CHARS.to_string())
}

// ---------------------------------------------------------------- registration

/// Registers every Port of the contract on `router`, under [`OWN_CONTRACT`].
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn register(router: Router<State>) -> Router<State> {
    router
        .port_request(
            OWN_CONTRACT,
            GUIDE,
            "query",
            |context: Context<State>, actor: PortActor, _: Empty| async move {
                viewer(&context, &actor)?;
                Ok(GuideResponse { markdown: guide() })
            },
        )
        .port_request(
            OWN_CONTRACT,
            SKILLSET_LIST,
            "query",
            |context: Context<State>, actor: PortActor, _: Empty| async move {
                let viewer = viewer(&context, &actor)?;
                Ok(skill_set_list(summaries(&context).await?, viewer))
            },
        )
        .port_request(
            OWN_CONTRACT,
            SKILL_LIST,
            "query",
            |context: Context<State>, actor: PortActor, request: SkillListRequest| async move {
                let viewer = viewer(&context, &actor)?;
                let sets = match &request.skill_set_id {
                    Some(id) => vec![find(&context, viewer, id).await?],
                    None => visible(summaries(&context).await?, viewer),
                };
                let shared = context.state().shared.clone();
                context
                    .blocking(move |_| skill_list(&shared, &sets, request.name.as_deref()))
                    .await
            },
        )
        .port_request(
            OWN_CONTRACT,
            SKILL_READ,
            "query",
            |context: Context<State>, actor: PortActor, request: SkillReadRequest| async move {
                let viewer = viewer(&context, &actor)?;
                find(&context, viewer, &request.skill_set_id).await?;
                let shared = context.state().shared.clone();
                context
                    .blocking(move |_| skill_read(&shared, &request.skill_set_id, &request.path))
                    .await
            },
        )
        .port_request(
            OWN_CONTRACT,
            FILE_READ,
            "query",
            |context: Context<State>, actor: PortActor, request: ReadRequest| async move {
                let viewer = viewer(&context, &actor)?;
                find(&context, viewer, &request.skill_set_id).await?;
                let shared = context.state().shared.clone();
                context
                    .blocking(move |_| {
                        file_read(
                            &shared,
                            &request.skill_set_id,
                            &request.path,
                            request.offset.unwrap_or(0),
                        )
                    })
                    .await
            },
        )
        .port_request(
            OWN_CONTRACT,
            REVISION_LIST,
            "query",
            |context: Context<State>, actor: PortActor, request: RevisionListRequest| async move {
                let viewer = viewer(&context, &actor)?;
                find(&context, viewer, &request.skill_set_id).await?;
                revision_list(&context, &request.skill_set_id, request.offset.unwrap_or(0)).await
            },
        )
        .port_request(
            OWN_CONTRACT,
            REVISION_PUBLISH,
            "command",
            |context: Context<State>, actor: PortActor, request: PublishRequest| async move {
                // Publishing is for people: an Agent is refused before anything is read.
                person_only(&context, &actor)?;
                if find(&context, Viewer::Person, &request.skill_set_id)
                    .await?
                    .folder
                    .is_none()
                {
                    return Err(refuse(NOT_MAPPED, json!({})));
                }
                publish(
                    &context,
                    request.skill_set_id,
                    Kind::Publish,
                    request.summary,
                )
                .await
            },
        )
        .port_request(
            OWN_CONTRACT,
            SKILLSET_SHARE,
            "command",
            |context: Context<State>, actor: PortActor, request: IdRequest| async move {
                // Sharing publishes revision 1: for people only, like publishing.
                person_only(&context, &actor)?;
                if find(&context, Viewer::Person, &request.skill_set_id)
                    .await?
                    .folder
                    .is_none()
                {
                    return Err(refuse(NOT_MAPPED, json!({})));
                }
                publish(&context, request.skill_set_id, Kind::Share, String::new()).await
            },
        )
        .port_request(
            OWN_CONTRACT,
            PUBLICATION_CANCEL,
            "command",
            |context: Context<State>, actor: PortActor, request: IdRequest| async move {
                person_only(&context, &actor)?;
                find(&context, Viewer::Person, &request.skill_set_id).await?;
                let inner = sharing(&context)?;
                let worker = inner.clone();
                context
                    .blocking(move |_| {
                        crate::sharing::publish::cancel(&worker, &request.skill_set_id)
                    })
                    .await?;
                inner.wake.notify_one();
                context.state().notify_changed();
                Ok(Empty {})
            },
        )
        .port_request(
            OWN_CONTRACT,
            REVISION_REVIEW,
            "query",
            |context: Context<State>, actor: PortActor, request: IdRequest| async move {
                let viewer = viewer(&context, &actor)?;
                if find(&context, viewer, &request.skill_set_id)
                    .await?
                    .folder
                    .is_none()
                {
                    return Err(refuse(NOT_MAPPED, json!({})));
                }
                let inner = sharing(&context)?;
                let review = crate::apply::review(&inner, &request.skill_set_id).await?;
                Ok(revision_review(request.skill_set_id, review))
            },
        )
        .port_event(
            OWN_CONTRACT,
            CHANGED,
            |context: Context<State>, actor: PortActor| async move {
                viewer(&context, &actor)?;
                Ok(changes(context.state()))
            },
        )
}
