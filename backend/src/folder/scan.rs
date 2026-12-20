//! What a skill set folder holds now: every file that is not ignored, hidden files included, by
//! hash and executable flag, without following symbolic links.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use super::codec::{FileHash, TEMP_SUFFIX, is_executable, sha256_reader};
use super::ignore::Ignore;

/// One file a scan found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedFile {
    /// The path relative to the root, `/`-separated.
    pub path: String,
    pub sha256: FileHash,
    pub size: u64,
    pub executable: bool,
}

/// What a folder holds. Every list is sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub files: Vec<ScannedFile>,
    /// Symbolic links. They are listed and never followed.
    pub symlinks: Vec<String>,
    /// Paths that could not be read: a folder or file the scan cannot open, a name that is not
    /// UTF-8 (shown lossily), or something that is neither a file, a folder nor a link. A folder
    /// ends with `/`.
    pub unreadable: Vec<String>,
    /// How many entries an ignore rule left out. An ignored folder counts once.
    pub ignored: u64,
    /// The scan stopped at its file limit, so `files` is incomplete.
    pub truncated: bool,
}

/// Scans `root`. A root that cannot be listed is an error; anything below it that cannot be
/// read is reported in [`Scan::unreadable`]. At most `limit` files are hashed. `cancelled` is
/// polled between entries; once it says so, the scan stops with `Interrupted`.
///
/// # Errors
///
/// Returns the error listing the root, or `Interrupted` when cancelled.
pub fn scan(
    root: &Path,
    ignore: &Ignore,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Scan> {
    let mut scan = Scan::default();
    let root_entries = fs::read_dir(root)?;
    walk(root, "", root_entries, ignore, limit, cancelled, &mut scan)?;
    scan.files.sort_by(|a, b| a.path.cmp(&b.path));
    scan.symlinks.sort();
    scan.unreadable.sort();
    Ok(scan)
}

fn walk(
    root: &Path,
    parent: &str,
    entries: fs::ReadDir,
    ignore: &Ignore,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
    scan: &mut Scan,
) -> io::Result<()> {
    let join = |name: &str| {
        if parent.is_empty() {
            name.to_owned()
        } else {
            format!("{parent}/{name}")
        }
    };
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by_key(|entry| entry.as_ref().ok().map(fs::DirEntry::file_name));
    for entry in entries {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Ok(entry) = entry else {
            scan.unreadable.push(join("?"));
            continue;
        };
        let raw = entry.file_name();
        let Some(name) = raw.to_str() else {
            scan.unreadable.push(join(&raw.to_string_lossy()));
            continue;
        };
        if name.ends_with(TEMP_SUFFIX) {
            continue;
        }
        let rel = join(name);
        let Ok(kind) = entry.file_type() else {
            scan.unreadable.push(rel);
            continue;
        };
        if kind.is_symlink() {
            if ignore.matches(&rel, false) {
                scan.ignored += 1;
            } else {
                scan.symlinks.push(rel);
            }
            continue;
        }
        if kind.is_dir() {
            if ignore.matches(&rel, true) {
                scan.ignored += 1;
                continue;
            }
            match fs::read_dir(entry.path()) {
                Ok(children) => walk(root, &rel, children, ignore, limit, cancelled, scan)?,
                Err(_) => scan.unreadable.push(format!("{rel}/")),
            }
            continue;
        }
        if ignore.matches(&rel, false) {
            scan.ignored += 1;
            continue;
        }
        if !kind.is_file() {
            scan.unreadable.push(rel);
            continue;
        }
        if scan.files.len() >= limit {
            scan.truncated = true;
            continue;
        }
        let path = root.join(&rel);
        let hashed = fs::symlink_metadata(&path).and_then(|metadata| {
            let (sha256, size) = sha256_reader(File::open(&path)?)?;
            Ok(ScannedFile {
                path: rel.clone(),
                sha256,
                size,
                executable: is_executable(&metadata),
            })
        });
        match hashed {
            Ok(file) => scan.files.push(file),
            Err(_) => scan.unreadable.push(rel),
        }
    }
    Ok(())
}
