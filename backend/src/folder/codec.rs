//! File hashes and the atomic write that never overwrites a change it has not seen.
//!
//! Adapted from the general approach of Documents folder sync (ADR 0059): a write goes to a
//! temporary file beside its target, is synced, and is renamed over the target, and only when the
//! target is still the file the caller last read.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

/// A SHA-256 digest.
pub type FileHash = [u8; 32];

/// The suffix of the temporary file [`write_atomic`] renames into place. A scan never lists it.
pub const TEMP_SUFFIX: &str = ".cloudless-tmp";

/// The SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256(bytes: &[u8]) -> FileHash {
    Sha256::digest(bytes).into()
}

/// The SHA-256 digest and length of a reader's bytes, read in chunks.
///
/// # Errors
///
/// Returns the reader's error.
pub fn sha256_reader(mut reader: impl Read) -> io::Result<(FileHash, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..read]);
        len += read as u64;
    }
    Ok((hasher.finalize().into(), len))
}

/// Lowercase hexadecimal.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// What a write does to the file's mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Keep the replaced file's permissions; a new file gets the default ones.
    Keep,
    /// Keep the other permission bits but set or clear the executable bits.
    Executable(bool),
}

/// Why [`write_atomic`] wrote nothing.
#[derive(Debug)]
pub enum WriteRefused {
    /// The file on disk is not the one the caller expected: it changed, appeared or went away.
    /// `found` is the hash of the file now there, if there is one.
    Changed { found: Option<FileHash> },
    /// The relative path is absolute, empty, or has a `.`, `..` or prefix component.
    OutsideRoot,
    /// The root is not a directory, or a folder on the path is not a directory.
    NotADirectory,
    /// A component of the path, or the file itself, is a symbolic link.
    Symlink,
    /// The path names something other than a regular file.
    NotAFile,
    /// The file system failed.
    Io(io::Error),
}

impl From<io::Error> for WriteRefused {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Writes `bytes` to `root/rel` atomically and returns their hash.
///
/// `expected` is the hash of the file the caller last saw, or `None` when the caller expects no
/// file. The file is read again first; if it is not what the caller expected, nothing is
/// written. Missing parent folders are created one at a time. The bytes go to
/// `.<name>.cloudless-tmp` in the same folder, are synced, and are renamed over the file. A path
/// that would leave `root`, or pass through a symbolic link below it, is refused. The root itself
/// may be reached through links.
///
/// # Errors
///
/// Returns why nothing was written.
pub fn write_atomic(
    root: &Path,
    rel: &Path,
    bytes: &[u8],
    expected: Option<FileHash>,
    mode: Mode,
) -> Result<FileHash, WriteRefused> {
    let (folder, name) = prepare(root, rel)?;
    let path = folder.join(&name);
    let mut permissions = None;
    let found = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => return Err(WriteRefused::Symlink),
        Ok(metadata) if !metadata.is_file() => return Err(WriteRefused::NotAFile),
        Ok(metadata) => {
            permissions = Some(metadata.permissions());
            Some(sha256_reader(File::open(&path)?)?.0)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    if found != expected {
        return Err(WriteRefused::Changed { found });
    }

    let temp = folder.join(temp_name(&name));
    // A temporary file left by a crash is replaced. Removing it first means the new one is
    // created fresh, never written through a link someone put in its place.
    match fs::remove_file(&temp) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let base = match permissions {
            Some(permissions) => permissions,
            None => file.metadata()?.permissions(),
        };
        file.set_permissions(apply_mode(base, mode))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &path)
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error.into());
    }
    // The rename is durable once its folder is synced. Some platforms cannot sync a folder; the
    // file itself is already complete either way.
    if let Ok(folder) = File::open(&folder) {
        let _ = folder.sync_all();
    }
    Ok(sha256(bytes))
}

#[cfg(unix)]
fn apply_mode(permissions: Permissions, mode: Mode) -> Permissions {
    use std::os::unix::fs::PermissionsExt;
    let bits = permissions.mode() & 0o7777;
    let bits = match mode {
        Mode::Keep => bits,
        // Executable for whoever may read it.
        Mode::Executable(true) => bits | ((bits & 0o444) >> 2),
        Mode::Executable(false) => bits & !0o111,
    };
    Permissions::from_mode(bits)
}

#[cfg(not(unix))]
fn apply_mode(permissions: Permissions, _mode: Mode) -> Permissions {
    permissions
}

/// Whether a file's mode makes it executable by anyone.
#[cfg(unix)]
#[must_use]
pub fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

/// Whether a file's mode makes it executable by anyone.
#[cfg(not(unix))]
#[must_use]
pub fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

/// The temporary file name for `name`.
#[must_use]
pub fn temp_name(name: &str) -> String {
    format!(".{name}{TEMP_SUFFIX}")
}

/// The parts of `rel`, refusing anything that is not a plain relative path.
fn parts(rel: &Path) -> Result<(String, Vec<&std::ffi::OsStr>), WriteRefused> {
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(WriteRefused::OutsideRoot);
            }
        }
    }
    let Some((name, folders)) = parts.split_last() else {
        return Err(WriteRefused::OutsideRoot);
    };
    let name = name.to_str().ok_or(WriteRefused::OutsideRoot)?.to_owned();
    if name.ends_with(TEMP_SUFFIX) {
        return Err(WriteRefused::OutsideRoot);
    }
    Ok((name, folders.to_vec()))
}

/// The local fold for names that may be one file or folder on macOS: NFC, Unicode lowercase,
/// then NFC again, so names that differ only in case or in how an accented letter is composed
/// (NFC and NFD) fold equal. Publish refuses two paths that fold equal; the executor uses it to
/// propose a rename's two spellings. It is local only: its Unicode tables never decide whether a
/// received revision is valid, because the format folds ASCII only.
#[must_use]
pub fn name_fold(name: &str) -> String {
    name.nfc()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// Checks that `rel` stays inside `root` with no symbolic link below `root`, and returns the
/// folder that holds the file and the file's name. Every folder on the path must exist.
///
/// # Errors
///
/// Returns why the path cannot be used; a missing folder is `Io(NotFound)`.
pub fn resolve(root: &Path, rel: &Path) -> Result<(PathBuf, String), WriteRefused> {
    walk(root, rel, false)
}

/// Like [`resolve`], but creates missing folders.
fn prepare(root: &Path, rel: &Path) -> Result<(PathBuf, String), WriteRefused> {
    walk(root, rel, true)
}

fn walk(root: &Path, rel: &Path, create: bool) -> Result<(PathBuf, String), WriteRefused> {
    let (name, folders) = parts(rel)?;
    if !fs::metadata(root)?.is_dir() {
        return Err(WriteRefused::NotADirectory);
    }
    let mut folder = root.to_path_buf();
    for part in folders {
        folder.push(part);
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.file_type().is_symlink() => return Err(WriteRefused::Symlink),
            Ok(metadata) if !metadata.is_dir() => return Err(WriteRefused::NotADirectory),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
                fs::create_dir(&folder)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok((folder, name))
}

/// The nearest folder at or above `path` that contains `.git` (a folder, or the file a linked
/// worktree has), so a caller can warn that a mapped folder is inside a git working tree.
#[must_use]
pub fn git_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|ancestor| fs::symlink_metadata(ancestor.join(".git")).is_ok())
        .map(Path::to_path_buf)
}
