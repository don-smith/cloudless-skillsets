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
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::drift::FileState;
use crate::folder::codec::{
    FileHash, WriteRefused, hex, is_executable, name_fold, resolve, sha256_reader, temp_name,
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
    /// `folder_changed`, `path_exists` (a file is already where the revision adds one),
    /// `symlink`, `not_a_file`, `path_invalid`, `content_missing` or `write_failed`.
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

/// Whether `folder` is a folder of `path`: an exact prefix ending at a `/`.
fn is_folder_of(folder: &str, path: &str) -> bool {
    path.len() > folder.len() && path.starts_with(folder) && path.as_bytes()[folder.len()] == b'/'
}

/// The local fold for matching two paths that may be one file on a case-insensitive volume: the
/// same NFC and lowercase fold as publish ([`name_fold`]). It only proposes a pair; [`same_file`]
/// decides, so it never decides validity.
fn folded(path: &str) -> String {
    name_fold(path)
}

/// Lists the names a folder stores, as the volume reports them. A case-insensitive volume opens
/// a file by any spelling, but lists the one spelling it stores; this is the seam tests use to
/// model that.
pub(crate) type List<'a> = &'a dyn Fn(&Path) -> io::Result<Vec<OsString>>;

/// The names `fs::read_dir` lists.
fn read_names(path: &Path) -> io::Result<Vec<OsString>> {
    fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect()
}

/// Whether every part of `rel` is stored under exactly that spelling: each folder's listing names
/// the next part as written. On a case-insensitive volume a path can open under a spelling the
/// volume does not store.
fn stored_exactly(root: &Path, rel: &str, list: List<'_>) -> bool {
    let mut folder = root.to_path_buf();
    for part in rel.split('/') {
        let Ok(names) = list(&folder) else {
            return false;
        };
        if !names.iter().any(|name| name.as_os_str() == part) {
            return false;
        }
        folder.push(part);
    }
    true
}

/// Whether `a` and `b` name the same file now: one file reached by two spellings, as on a
/// case-insensitive volume.
#[cfg(unix)]
fn same_file(root: &Path, a: &str, b: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    let metadata = |rel: &str| {
        resolve(root, Path::new(rel))
            .ok()
            .and_then(|(folder, name)| fs::symlink_metadata(folder.join(name)).ok())
            .filter(fs::Metadata::is_file)
    };
    match (metadata(a), metadata(b)) {
        (Some(a), Some(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_root: &Path, _a: &str, _b: &str) -> bool {
    false
}

/// Whether a deletion is done although its path is not free: the plan writes a file there under
/// another spelling and the volume stores that spelling (a case-only rename on a
/// case-insensitive volume, `now` being that write's target), or writes a file under it or at a
/// folder of it (a file⇄folder swap, `now` being `not_a_file`). While the volume still stores the
/// deleted spelling, the deletion is not done: it runs, guarded by its hash, and the write then
/// stores the new spelling.
fn deletion_done(
    root: &Path,
    ops: &[Op],
    op: &Op,
    now: &Result<Option<FileState>, &str>,
    list: List<'_>,
) -> bool {
    if op.target.is_some() {
        return false;
    }
    let writes = || ops.iter().filter(|write| write.target.is_some());
    match now {
        Ok(None) => true,
        Ok(Some(state)) => writes().any(|write| {
            write.path != op.path
                && folded(&write.path) == folded(&op.path)
                && write.target.as_ref().and_then(target_state).as_ref() == Some(state)
                && same_file(root, &write.path, &op.path)
                && stored_exactly(root, &write.path, list)
        }),
        Err(code) => {
            *code == "not_a_file"
                && writes().any(|write| {
                    is_folder_of(&op.path, &write.path) || is_folder_of(&write.path, &op.path)
                })
        }
    }
}

/// Why a write's path may be taken before the plan's deletions run: a deletion of the same plan
/// clears it. Each deletion is still guarded by its own hash.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Clearance {
    /// The file there is the one a deletion removes under another spelling (one file on a
    /// case-insensitive volume), so the write may also find this hash (lowercase hexadecimal).
    SameFile(String),
    /// A file at a folder of the path, or a folder at the path holding only files the plan
    /// deletes (a file⇄folder swap).
    Swap,
}

/// What may stand at a write's path before the plan's deletions run, because a deletion of the
/// same plan clears it.
fn cleared(
    root: &Path,
    ops: &[Op],
    op: &Op,
    now: &Result<Option<FileState>, &'static str>,
) -> Option<Clearance> {
    let deletions = || ops.iter().filter(|delete| delete.target.is_none());
    match now {
        Ok(Some((hash, _))) => {
            let found = hex(hash);
            deletions()
                .any(|delete| {
                    delete.path != op.path
                        && folded(&delete.path) == folded(&op.path)
                        && delete.expected.as_deref() == Some(found.as_str())
                        && same_file(root, &delete.path, &op.path)
                })
                .then_some(Clearance::SameFile(found))
        }
        Err("not_a_file") => {
            // A file at a folder of this path, which the plan deletes as it expects.
            let file_above = deletions().any(|delete| {
                is_folder_of(&delete.path, &op.path)
                    && current(root, &delete.path)
                        .is_ok_and(|now| now.map(|(hash, _)| hex(&hash)) == delete.expected)
            });
            (file_above || folder_cleared(root, ops, &op.path)).then_some(Clearance::Swap)
        }
        _ => None,
    }
}

/// Whether `rel` is a folder holding nothing but folders and files the plan deletes.
fn folder_cleared(root: &Path, ops: &[Op], rel: &str) -> bool {
    let Ok((folder, name)) = resolve(root, Path::new(rel)) else {
        return false;
    };
    let deleted = |path: &str| {
        ops.iter()
            .any(|delete| delete.target.is_none() && delete.path == path)
    };
    fn only(path: &Path, rel: &str, deleted: &dyn Fn(&str) -> bool) -> bool {
        let Ok(entries) = fs::read_dir(path) else {
            return false;
        };
        entries.into_iter().all(|entry| {
            let Ok(entry) = entry else { return false };
            let Ok(kind) = entry.file_type() else {
                return false;
            };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                return false;
            };
            let child = format!("{rel}/{name}");
            if kind.is_dir() {
                only(&entry.path(), &child, deleted)
            } else {
                kind.is_file() && deleted(&child)
            }
        })
    }
    let path = folder.join(name);
    fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir())
        && only(&path, rel, &deleted)
}

/// The refusal for a path that holds neither what was expected nor the target: `path_exists`
/// when the op expected no file (a file of the person's own is there, and the revision now
/// shares that path), `folder_changed` otherwise.
fn changed(op: &Op) -> &'static str {
    if op.expected.is_none() && op.target.is_some() {
        "path_exists"
    } else {
        "folder_changed"
    }
}

/// The plan's deletions, then its writes: the order [`execute`] runs them in.
fn in_order(ops: &[Op]) -> impl Iterator<Item = &Op> {
    let (deletions, writes): (Vec<&Op>, Vec<&Op>) = ops.iter().partition(|op| op.target.is_none());
    deletions.into_iter().chain(writes)
}

/// Checks every op against the folder, in the order [`execute`] runs them, and returns why each
/// write may find its path taken because a deletion of the plan clears it ([`cleared`]).
fn checked(
    root: &Path,
    ops: &[Op],
    list: List<'_>,
) -> Result<BTreeMap<String, Clearance>, Refusal> {
    let mut allowed = BTreeMap::new();
    for op in in_order(ops) {
        let refuse = |code| Refusal {
            path: op.path.clone(),
            code,
        };
        let now = current(root, &op.path);
        if deletion_done(root, ops, op, &now, list)
            || now
                .as_ref()
                .is_ok_and(|now| done(op, now.as_ref()) || writable(op, now.as_ref()))
        {
            continue;
        }
        if op.target.is_some()
            && let Some(clearance) = cleared(root, ops, op, &now)
        {
            allowed.insert(op.path.clone(), clearance);
            continue;
        }
        now.map_err(refuse)?;
        return Err(refuse(changed(op)));
    }
    Ok(allowed)
}

/// Checks every op against the folder without writing anything. A path the same plan clears
/// counts as free: a file it deletes under another spelling (a case-only rename on a
/// case-insensitive volume) or a file⇄folder swap, as long as what is there is what the plan
/// expects to delete.
///
/// # Errors
///
/// Returns the first path that holds neither what was expected nor the target: `path_exists`
/// when a file is where the plan adds one, `folder_changed` otherwise, or what is in the way.
pub fn check(root: &Path, ops: &[Op]) -> Result<(), Refusal> {
    check_listed(root, ops, &read_names)
}

/// [`check`], with the folder listing `list`.
pub(crate) fn check_listed(root: &Path, ops: &[Op], list: List<'_>) -> Result<(), Refusal> {
    checked(root, ops, list).map(|_| ())
}

/// Carries out a recorded plan. `contents` holds the bytes of every target file by SHA-256
/// (lowercase hexadecimal), checked already. Deletions run first, so a deletion that clears a
/// path (a case-only rename, a file⇄folder swap) runs before the write that needs it; then the
/// writes. Each is guarded by the hash it expects.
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
    execute_listed(root, ops, contents, &read_names)
}

/// [`execute`], with the folder listing `list`.
pub(crate) fn execute_listed(
    root: &Path,
    ops: &[Op],
    contents: &BTreeMap<String, Vec<u8>>,
    list: List<'_>,
) -> Result<(), Refusal> {
    let allowed = checked(root, ops, list)?;
    for op in in_order(ops) {
        let refuse = |code| Refusal {
            path: op.path.clone(),
            code,
        };
        let now = current(root, &op.path);
        if deletion_done(root, ops, op, &now, list) {
            continue;
        }
        let now = now.map_err(refuse)?;
        if done(op, now.as_ref()) {
            continue;
        }
        let found = now.map(|(hash, _)| hash);
        // On a volume where the deleted spelling and this one are two names of one file, the
        // file a deletion left (a hard link) may still be here: only the hash that deletion
        // expected.
        let also = match allowed.get(&op.path) {
            Some(Clearance::SameFile(hash)) => {
                found.map(|found| hex(&found)).as_ref() == Some(hash)
            }
            Some(Clearance::Swap) | None => false,
        };
        if !writable(op, now.as_ref()) && !also {
            return Err(refuse(changed(op)));
        }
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

/// Whether every path of the plan holds its target now. A deletion counts as done when the
/// plan's write under another spelling holds its target there and the volume stores that
/// spelling (one file on a case-insensitive volume), or when a file⇄folder swap put a folder or
/// file where it was.
#[must_use]
pub fn matches(root: &Path, ops: &[Op]) -> bool {
    matches_listed(root, ops, &read_names)
}

/// [`matches`], with the folder listing `list`.
pub(crate) fn matches_listed(root: &Path, ops: &[Op], list: List<'_>) -> bool {
    ops.iter().all(|op| {
        let now = current(root, &op.path);
        deletion_done(root, ops, op, &now, list) || now.is_ok_and(|now| done(op, now.as_ref()))
    })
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
