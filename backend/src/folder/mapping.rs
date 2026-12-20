//! The checks a folder passes before a skill set is mapped to it.

use std::path::{Path, PathBuf};

use super::codec::git_ancestor;

/// Why a folder cannot be mapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The path does not start at the file system root.
    NotAbsolute,
    /// Nothing exists at the path, or it cannot be resolved.
    NotFound,
    /// The path names a file.
    NotADirectory,
    /// The folder cannot be listed.
    Unreadable,
    /// The folder is inside this Package's data directory.
    InsideDataDirectory,
    /// The folder contains this Package's data directory.
    ContainsDataDirectory,
    /// Another skill set is mapped to this folder, to a folder inside it, or to one that
    /// contains it.
    OverlappingMapping,
    /// The folder is inside a git working tree and the person has not confirmed it.
    GitWorkingTree { git_root: String },
    /// The folder holds more files than a skill set may.
    TooManyFiles { limit: usize },
    /// Joining needs an empty or new folder, and this one holds something.
    NotEmpty,
}

impl Refusal {
    /// The stable reason code the UI explains.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::NotAbsolute => "not_absolute",
            Self::NotFound => "not_found",
            Self::NotADirectory => "not_a_directory",
            Self::Unreadable => "unreadable",
            Self::InsideDataDirectory => "inside_data_directory",
            Self::ContainsDataDirectory => "contains_data_directory",
            Self::OverlappingMapping => "overlapping_mapping",
            Self::GitWorkingTree { .. } => "git_working_tree",
            Self::TooManyFiles { .. } => "too_many_files",
            Self::NotEmpty => "not_empty",
        }
    }
}

/// Checks the folder at `path` and returns its canonical form.
///
/// `mapped` holds the folders other skill sets are mapped to. The git working tree check is
/// separate ([`git_root`]), because a preview reports it rather than refusing.
///
/// # Errors
///
/// Returns the first check the folder fails.
pub fn check_root(
    path: &str,
    data_directory: &Path,
    mapped: &[String],
) -> Result<PathBuf, Refusal> {
    let requested = Path::new(path);
    if !requested.is_absolute() {
        return Err(Refusal::NotAbsolute);
    }
    let root = requested.canonicalize().map_err(|_| Refusal::NotFound)?;
    if !root.is_dir() {
        return Err(Refusal::NotADirectory);
    }
    if root.to_str().is_none() {
        return Err(Refusal::NotFound);
    }
    if std::fs::read_dir(&root).is_err() {
        return Err(Refusal::Unreadable);
    }
    let data = data_directory
        .canonicalize()
        .unwrap_or_else(|_| data_directory.to_owned());
    if root.starts_with(&data) {
        return Err(Refusal::InsideDataDirectory);
    }
    if data.starts_with(&root) {
        return Err(Refusal::ContainsDataDirectory);
    }
    if overlaps(&root, mapped) {
        return Err(Refusal::OverlappingMapping);
    }
    Ok(root)
}

/// Checks a folder to join a shared skill set into: an empty folder, or a new one whose parent
/// exists. Returns its canonical form and whether it exists already.
///
/// # Errors
///
/// Returns the first check the folder fails; a folder that holds anything is `NotEmpty`.
pub fn check_join_root(
    path: &str,
    data_directory: &Path,
    mapped: &[String],
) -> Result<(PathBuf, bool), Refusal> {
    let requested = Path::new(path);
    if !requested.is_absolute() {
        return Err(Refusal::NotAbsolute);
    }
    if std::fs::symlink_metadata(requested).is_ok() {
        let root = check_root(path, data_directory, mapped)?;
        let mut entries = std::fs::read_dir(&root).map_err(|_| Refusal::Unreadable)?;
        if entries.next().is_some() {
            return Err(Refusal::NotEmpty);
        }
        return Ok((root, true));
    }
    let name = match requested.file_name() {
        Some(name)
            if requested
                .components()
                .next_back()
                .is_some_and(|c| matches!(c, std::path::Component::Normal(_))) =>
        {
            name.to_owned()
        }
        _ => return Err(Refusal::NotFound),
    };
    let parent = requested.parent().ok_or(Refusal::NotFound)?;
    let parent = parent.canonicalize().map_err(|_| Refusal::NotFound)?;
    if !parent.is_dir() {
        return Err(Refusal::NotADirectory);
    }
    let root = parent.join(name);
    if root.to_str().is_none() {
        return Err(Refusal::NotFound);
    }
    let data = data_directory
        .canonicalize()
        .unwrap_or_else(|_| data_directory.to_owned());
    if root.starts_with(&data) {
        return Err(Refusal::InsideDataDirectory);
    }
    if overlaps(&root, mapped) {
        return Err(Refusal::OverlappingMapping);
    }
    Ok((root, false))
}

/// Whether `root` is, contains or is inside one of `mapped`.
#[must_use]
pub fn overlaps(root: &Path, mapped: &[String]) -> bool {
    mapped
        .iter()
        .map(PathBuf::from)
        .any(|other| root.starts_with(&other) || other.starts_with(root))
}

/// The git working tree `root` is in, if any.
#[must_use]
pub fn git_root(root: &Path) -> Option<String> {
    git_ancestor(root).map(|found| found.to_string_lossy().into_owned())
}
