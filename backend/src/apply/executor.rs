//! Brings a mapped folder to a revision, file by file, never overwriting a change it has not
//! seen.
//!
//! A [`plan`] lists every path that differs between what the folder is expected to hold (the
//! base revision, or the local copy the person confirmed overwriting) and the target revision:
//! the hash expected there now, and the file the target puts there (or none, to delete). The
//! plan is recorded before anything is written (Documents' two-step pattern), so after a
//! restart [`execute`] runs again over the same plan: a path that already holds its target is
//! adopted, a path that holds what was expected is written or deleted, and any other path is
//! refused. Before writing anything, every path is checked, so a folder that changed since the
//! plan is left as it is. Writes are atomic (temporary file, fsync, rename) with the executable
//! flag set or cleared from the revision. Ignored paths are never in a plan.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::drift::FileState;
use crate::folder::codec::{
    FileHash, WriteRefused, hex, is_executable, resolve, sha256_reader, temp_name,
};
use crate::folder::{Ignore, Mode, write_atomic};
use crate::revision::Revision;
use crate::revision::codec::parse_hash;

/// The file a path holds in the target revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    /// Lowercase hexadecimal.
    pub sha256: String,
    /// Lowercase hexadecimal.
    pub blob_id: String,
    pub size: u64,
    pub executable: bool,
}

/// One path the apply writes or deletes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Op {
    pub path: String,
    /// The hash of the file expected there before the apply (lowercase hexadecimal), or `None`
    /// when no file is expected.
    pub expected: Option<String>,
    /// The file the target revision puts there, or `None` to delete it.
    pub target: Option<Target>,
}

/// Why an apply stopped. Nothing is overwritten that was not expected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub path: String,
    /// `folder_changed`, `symlink`, `not_a_file`, `path_invalid`, `content_missing` or
    /// `write_failed`.
    pub code: &'static str,
}

/// The plan that brings a folder holding `from` to `target`. Paths `ignore` matches are left
/// out, whatever either side holds.
#[must_use]
pub fn plan(from: &BTreeMap<String, FileState>, target: &Revision, ignore: &Ignore) -> Vec<Op> {
    let mut ops = Vec::new();
    let wanted: BTreeMap<&str, &crate::revision::RevisionFile> = target
        .files
        .iter()
        .filter(|file| !ignore.is_ignored(&file.path, false))
        .map(|file| (file.path.as_str(), file))
        .collect();
    for (path, file) in &wanted {
        let current = from.get(*path);
        if current == Some(&(file.sha256, file.executable)) {
            continue;
        }
        ops.push(Op {
            path: (*path).to_owned(),
            expected: current.map(|(hash, _)| hex(hash)),
            target: Some(Target {
                sha256: hex(&file.sha256),
                blob_id: hex(&file.blob_id),
                size: file.size,
                executable: file.executable,
            }),
        });
    }
    for (path, (hash, _)) in from {
        if wanted.contains_key(path.as_str()) || ignore.is_ignored(path, false) {
            continue;
        }
        ops.push(Op {
            path: path.clone(),
            expected: Some(hex(hash)),
            target: None,
        });
    }
    ops.sort_by(|a, b| a.path.cmp(&b.path));
    ops
}

/// A plan made under the rules `planned` brought to the rules `rules` of its target: ops on
/// paths `rules` ignores are dropped, and a target file that `planned` ignored but `rules` does
/// not is added, expecting no file there (a file there stops the apply rather than being
/// overwritten unseen).
#[must_use]
pub fn retarget(ops: &[Op], target: &Revision, planned: &Ignore, rules: &Ignore) -> Vec<Op> {
    let mut out: Vec<Op> = ops
        .iter()
        .filter(|op| !rules.is_ignored(&op.path, false))
        .cloned()
        .collect();
    for file in &target.files {
        if planned.is_ignored(&file.path, false)
            && !rules.is_ignored(&file.path, false)
            && !out.iter().any(|op| op.path == file.path)
        {
            out.push(Op {
                path: file.path.clone(),
                expected: None,
                target: Some(Target {
                    sha256: hex(&file.sha256),
                    blob_id: hex(&file.blob_id),
                    size: file.size,
                    executable: file.executable,
                }),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// What a path holds now: nothing, or a regular file's hash and executable flag.
fn current(root: &Path, rel: &str) -> Result<Option<FileState>, &'static str> {
    let (folder, name) = match resolve(root, Path::new(rel)) {
        Ok(found) => found,
        Err(WriteRefused::Io(error)) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(WriteRefused::Symlink) => return Err("symlink"),
        Err(WriteRefused::NotADirectory) => return Err("not_a_file"),
        Err(WriteRefused::OutsideRoot) => return Err("path_invalid"),
        Err(_) => return Err("write_failed"),
    };
    let path = folder.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err("symlink"),
        Ok(metadata) if !metadata.is_file() => Err("not_a_file"),
        Ok(metadata) => {
            let (hash, _) = File::open(&path)
                .and_then(sha256_reader)
                .map_err(|_| "write_failed")?;
            Ok(Some((hash, is_executable(&metadata))))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("write_failed"),
    }
}

fn target_state(target: &Target) -> Option<FileState> {
    parse_hash(&target.sha256).map(|hash| (hash, target.executable))
}

/// Whether a path already holds what the op puts there.
fn done(op: &Op, now: Option<&FileState>) -> bool {
    match (&op.target, now) {
        (None, None) => true,
        (Some(target), Some(now)) => target_state(target).as_ref() == Some(now),
        _ => false,
    }
}

/// Whether a path holds what the op expected, or the target's content with another mode.
fn writable(op: &Op, now: Option<&FileState>) -> bool {
    let found = now.map(|(hash, _)| hex(hash));
    found == op.expected
        || op
            .target
            .as_ref()
            .is_some_and(|target| found.as_deref() == Some(target.sha256.as_str()))
}

/// Checks every op against the folder without writing anything.
///
/// # Errors
///
/// Returns the first path that holds neither what was expected nor the target.
pub fn check(root: &Path, ops: &[Op]) -> Result<(), Refusal> {
    for op in ops {
        let now = current(root, &op.path).map_err(|code| Refusal {
            path: op.path.clone(),
            code,
        })?;
        if !done(op, now.as_ref()) && !writable(op, now.as_ref()) {
            return Err(Refusal {
                path: op.path.clone(),
                code: "folder_changed",
            });
        }
    }
    Ok(())
}

/// Carries out a recorded plan. `contents` holds the bytes of every target file by SHA-256
/// (lowercase hexadecimal), checked already. Deletions run first, then writes, each guarded by
/// the hash it expects.
///
/// # Errors
///
/// Returns the path that stopped it. Paths done before it stay done; running the plan again
/// adopts them.
pub fn execute(
    root: &Path,
    ops: &[Op],
    contents: &BTreeMap<String, Vec<u8>>,
) -> Result<(), Refusal> {
    check(root, ops)?;
    let (deletions, writes): (Vec<&Op>, Vec<&Op>) = ops.iter().partition(|op| op.target.is_none());
    for op in deletions.into_iter().chain(writes) {
        let refuse = |code| Refusal {
            path: op.path.clone(),
            code,
        };
        let now = current(root, &op.path).map_err(refuse)?;
        if done(op, now.as_ref()) {
            continue;
        }
        if !writable(op, now.as_ref()) {
            return Err(refuse("folder_changed"));
        }
        let found = now.map(|(hash, _)| hash);
        match &op.target {
            None => remove_guarded(root, &op.path, found).map_err(refuse)?,
            Some(target) => {
                let bytes = contents
                    .get(&target.sha256)
                    .ok_or_else(|| refuse("content_missing"))?;
                write_atomic(
                    root,
                    Path::new(&op.path),
                    bytes,
                    found,
                    Mode::Executable(target.executable),
                )
                .map_err(|error| {
                    refuse(match error {
                        WriteRefused::Changed { .. } => "folder_changed",
                        WriteRefused::Symlink => "symlink",
                        WriteRefused::NotAFile | WriteRefused::NotADirectory => "not_a_file",
                        WriteRefused::OutsideRoot => "path_invalid",
                        WriteRefused::Io(_) => "write_failed",
                    })
                })?;
            }
        }
    }
    Ok(())
}

/// Whether every path of the plan holds its target now.
#[must_use]
pub fn matches(root: &Path, ops: &[Op]) -> bool {
    ops.iter()
        .all(|op| current(root, &op.path).is_ok_and(|now| done(op, now.as_ref())))
}

/// The suffix of the name a changed file is kept under when it cannot go back to its own path.
pub const CONFLICT_SUFFIX: &str = ".cloudless-conflict";

/// Puts a changed file that was moved `aside` back at `path`, without replacing anything that
/// appeared there meanwhile: by `link` (a hard link, then the aside name is removed), or, where
/// links fail, by a rename when `path` is still free. When `path` is taken, the file is moved to
/// `<path>.cloudless-conflict` (or `-2`, `-3`, …), a visible name a scan lists. A changed file is
/// never left under the temporary-file suffix, which the next write removes. Returns where the
/// file is now.
pub(crate) fn put_back(
    aside: &Path,
    path: &Path,
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Option<std::path::PathBuf> {
    if link(aside, path).is_ok() {
        let _ = fs::remove_file(aside);
        return Some(path.to_path_buf());
    }
    let free = |candidate: &Path| matches!(fs::symlink_metadata(candidate), Err(error) if error.kind() == io::ErrorKind::NotFound);
    if free(path) && fs::rename(aside, path).is_ok() {
        return Some(path.to_path_buf());
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    for attempt in 1..=100_u32 {
        let candidate = path.with_file_name(if attempt == 1 {
            format!("{name}{CONFLICT_SUFFIX}")
        } else {
            format!("{name}{CONFLICT_SUFFIX}-{attempt}")
        });
        if free(&candidate) && fs::rename(aside, &candidate).is_ok() {
            return Some(candidate);
        }
    }
    None
}

/// Deletes a file only if it still holds `expected`: the file is first moved aside, then hashed,
/// and put back if it changed. Folders it leaves empty are removed, up to the root.
fn remove_guarded(root: &Path, rel: &str, expected: Option<FileHash>) -> Result<(), &'static str> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let (folder, name) = resolve(root, Path::new(rel)).map_err(|_| "write_failed")?;
    let path = folder.join(&name);
    let aside = folder.join(temp_name(&name));
    match fs::remove_file(&aside) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err("write_failed"),
    }
    fs::rename(&path, &aside).map_err(|_| "folder_changed")?;
    let moved = File::open(&aside).and_then(sha256_reader);
    if !matches!(moved, Ok((hash, _)) if hash == expected) {
        put_back(&aside, &path, |from, to| fs::hard_link(from, to));
        return Err("folder_changed");
    }
    fs::remove_file(&aside).map_err(|_| "write_failed")?;
    if let Ok(handle) = File::open(&folder) {
        let _ = handle.sync_all();
    }
    let mut empty = folder.as_path();
    while empty != root && empty.starts_with(root) {
        if fs::remove_dir(empty).is_err() {
            break;
        }
        match empty.parent() {
            Some(parent) => empty = parent,
            None => break,
        }
    }
    Ok(())
}
