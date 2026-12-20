//! What differs between two states of a folder: a revision's files, or a scan of the folder.
//!
//! Paths, content hashes and executable flags are compared; ignored paths are not (ADR 0059).
//! The same comparison gives the local edits (base revision → folder) and the incoming changes
//! (base revision → latest revision).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::folder::{FileHash, Ignore};
use crate::revision::Revision;
use crate::scripts::is_script;
use crate::store::IndexedFile;

/// How one path changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Modified,
    Removed,
    /// Only the executable flag changed.
    Mode,
}

/// One changed path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathChange {
    pub path: String,
    pub change: Change,
    /// The file is a script before or after the change.
    pub script: bool,
}

/// A file's content hash and executable flag.
pub type FileState = (FileHash, bool);

/// The files of a revision that the folder's rules do not ignore, by path.
#[must_use]
pub fn of_revision(revision: &Revision, ignore: &Ignore) -> BTreeMap<String, FileState> {
    revision
        .files
        .iter()
        .filter(|file| !ignore.is_ignored(&file.path, false))
        .map(|file| (file.path.clone(), (file.sha256, file.executable)))
        .collect()
}

/// The files a scan found, by path. A scan leaves ignored paths out already.
#[must_use]
pub fn of_index(files: &[IndexedFile]) -> BTreeMap<String, FileState> {
    files
        .iter()
        .map(|file| (file.path.clone(), (file.sha256, file.executable)))
        .collect()
}

/// What changed from `before` to `after`, by path.
#[must_use]
pub fn diff(
    before: &BTreeMap<String, FileState>,
    after: &BTreeMap<String, FileState>,
) -> Vec<PathChange> {
    let mut changes = Vec::new();
    for (path, old) in before {
        match after.get(path) {
            None => changes.push(PathChange {
                path: path.clone(),
                change: Change::Removed,
                script: is_script(path, old.1),
            }),
            Some(new) if new == old => {}
            Some(new) => changes.push(PathChange {
                path: path.clone(),
                change: if new.0 == old.0 {
                    Change::Mode
                } else {
                    Change::Modified
                },
                script: is_script(path, old.1) || is_script(path, new.1),
            }),
        }
    }
    for (path, new) in after {
        if !before.contains_key(path) {
            changes.push(PathChange {
                path: path.clone(),
                change: Change::Added,
                script: is_script(path, new.1),
            });
        }
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes
}

/// A digest of a list of changes, so a confirmation can prove it saw exactly this list.
#[must_use]
pub fn token(changes: &[PathChange]) -> String {
    let mut text = String::new();
    for change in changes {
        text.push_str(&change.path);
        text.push('\0');
        text.push_str(match change.change {
            Change::Added => "added",
            Change::Modified => "modified",
            Change::Removed => "removed",
            Change::Mode => "mode",
        });
        text.push('\n');
    }
    crate::folder::codec::hex(&crate::folder::sha256(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(entries: &[(&str, u8, bool)]) -> BTreeMap<String, FileState> {
        entries
            .iter()
            .map(|(path, byte, executable)| ((*path).to_owned(), ([*byte; 32], *executable)))
            .collect()
    }

    #[test]
    fn diff_names_every_kind_of_change_by_path() {
        let before = state(&[
            ("a.md", 1, false),
            ("b.sh", 2, false),
            ("c", 3, false),
            ("d.md", 4, false),
        ]);
        let after = state(&[
            ("a.md", 1, false),
            ("b.sh", 5, false),
            ("c", 3, true),
            ("e.py", 6, false),
        ]);
        let found: Vec<(String, Change, bool)> = diff(&before, &after)
            .into_iter()
            .map(|change| (change.path, change.change, change.script))
            .collect();
        assert_eq!(
            found,
            vec![
                ("b.sh".to_owned(), Change::Modified, true),
                ("c".to_owned(), Change::Mode, true),
                ("d.md".to_owned(), Change::Removed, false),
                ("e.py".to_owned(), Change::Added, true),
            ]
        );
        assert!(diff(&before, &before).is_empty());
    }

    #[test]
    fn ignored_paths_of_a_revision_are_left_out() {
        let revision = Revision {
            author: [0; 32],
            nonce: [0; 16],
            skill_set_id: [0; 16],
            sent_at: 0,
            parent: None,
            closes: Vec::new(),
            name: "Kit".to_owned(),
            summary: String::new(),
            files: ["README.md", ".env", "node_modules/x.js", "logs/run.log"]
                .iter()
                .map(|path| crate::revision::RevisionFile {
                    path: (*path).to_owned(),
                    blob_id: [1; 32],
                    sha256: [1; 32],
                    size: 1,
                    executable: false,
                })
                .collect(),
        };
        let kept: Vec<String> = of_revision(&revision, &Ignore::defaults())
            .into_keys()
            .collect();
        assert_eq!(kept, vec!["README.md".to_owned()]);
    }

    #[test]
    fn the_token_follows_the_list() {
        let one = diff(&state(&[]), &state(&[("a", 1, false)]));
        let two = diff(&state(&[]), &state(&[("a", 1, false), ("b", 1, false)]));
        assert_eq!(token(&one), token(&one.clone()));
        assert_ne!(token(&one), token(&two));
    }
}
