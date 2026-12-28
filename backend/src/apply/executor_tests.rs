//! Folder tests for the executor: executable flags, deletions, ignored paths, refusals,
//! recovery after a restart, and overwriting local edits.

use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::fs;
#[cfg(target_os = "linux")]
use std::io;
use std::path::Path;

use super::drift::{self, FileState};
use super::executor::{CONFLICT_SUFFIX, Op, check, execute, matches, plan, put_back, retarget};
#[cfg(target_os = "linux")]
use super::executor::{check_listed, execute_listed, matches_listed};
use crate::folder::codec::{TEMP_SUFFIX, hex, temp_name};
use crate::folder::{Ignore, sha256};
use crate::revision::{Revision, RevisionFile};

/// A revision of `(path, content, executable)` files, and their contents by SHA-256.
fn revision(files: &[(&str, &str, bool)]) -> (Revision, BTreeMap<String, Vec<u8>>) {
    let mut contents = BTreeMap::new();
    let files = files
        .iter()
        .map(|(path, text, executable)| {
            let hash = sha256(text.as_bytes());
            contents.insert(hex(&hash), text.as_bytes().to_vec());
            RevisionFile {
                path: (*path).to_owned(),
                blob_id: sha256(format!("blob:{text}").as_bytes()),
                sha256: hash,
                size: text.len() as u64,
                executable: *executable,
            }
        })
        .collect();
    (
        Revision {
            author: [1; 32],
            nonce: [0; 16],
            skill_set_id: [2; 16],
            sent_at: 1,
            parent: None,
            closes: Vec::new(),
            name: "Kit".to_owned(),
            summary: String::new(),
            files,
        },
        contents,
    )
}

/// Writes a revision's files into `root`, as joining would.
fn lay_out(root: &Path, files: &[(&str, &str, bool)]) {
    for (path, text, executable) in files {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, text).unwrap();
        set_executable(&target, *executable);
    }
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) {}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
}

fn from(revision: &Revision) -> BTreeMap<String, FileState> {
    drift::of_revision(revision, &Ignore::defaults())
}

fn scanned(root: &Path) -> BTreeMap<String, FileState> {
    let found = crate::folder::scan(root, &Ignore::defaults(), 100, &|| false).unwrap();
    found
        .files
        .into_iter()
        .map(|file| (file.path, (file.sha256, file.executable)))
        .collect()
}

const BASE: [(&str, &str, bool); 5] = [
    ("README.md", "# Kit\n", false),
    ("run.sh", "echo run\n", false),
    ("tool", "#!/bin/sh\n", true),
    ("old/notes.md", "old\n", false),
    ("skills/plan/SKILL.md", "plan\n", false),
];

const TARGET: [(&str, &str, bool); 5] = [
    ("README.md", "# Kit\n\nClearer.\n", false),
    ("run.sh", "echo run\n", true),
    ("tool", "#!/bin/sh\n", false),
    ("skills/plan/SKILL.md", "plan\n", false),
    ("skills/new/SKILL.md", "new\n", false),
];

#[test]
fn an_apply_writes_sets_and_clears_flags_and_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    let paths: Vec<&str> = ops.iter().map(|op| op.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "README.md",
            "old/notes.md",
            "run.sh",
            "skills/new/SKILL.md",
            "tool"
        ],
        "an unchanged file is not in the plan"
    );
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
    assert_eq!(scanned(root), from(&target));
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "# Kit\n\nClearer.\n"
    );
    assert!(!root.join("old/notes.md").exists());
    assert!(!root.join("old").exists(), "a folder left empty is removed");
    #[cfg(unix)]
    {
        assert!(executable(&root.join("run.sh")), "the flag is set");
        assert!(!executable(&root.join("tool")), "the flag is cleared");
        assert!(!executable(&root.join("README.md")));
    }
}

#[test]
fn ignored_paths_are_never_touched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    fs::write(root.join(".env"), "TOKEN=mine\n").unwrap();
    fs::create_dir_all(root.join("node_modules/x")).unwrap();
    fs::write(root.join("node_modules/x/index.js"), "local\n").unwrap();
    fs::write(root.join("debug.log"), "log\n").unwrap();
    let (base, _) = revision(&BASE);
    // A revision that names ignored paths (another Installation's rules) still leaves them.
    let mut files = TARGET.to_vec();
    files.push((".env", "TOKEN=theirs\n", false));
    files.push(("node_modules/x/index.js", "theirs\n", false));
    let (target, contents) = revision(&files);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    assert!(
        ops.iter()
            .all(|op| !op.path.starts_with(".env") && !op.path.starts_with("node_modules"))
    );
    execute(root, &ops, &contents).unwrap();
    assert_eq!(
        fs::read_to_string(root.join(".env")).unwrap(),
        "TOKEN=mine\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("node_modules/x/index.js")).unwrap(),
        "local\n"
    );
    assert_eq!(fs::read_to_string(root.join("debug.log")).unwrap(), "log\n");
}

#[test]
fn a_file_changed_before_writing_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    // The plan is recorded; then the person edits a file the plan writes.
    fs::write(root.join("run.sh"), "echo mine\n").unwrap();
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(refusal.path, "run.sh");
    assert_eq!(refusal.code, "folder_changed");
    assert_eq!(
        fs::read_to_string(root.join("run.sh")).unwrap(),
        "echo mine\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "# Kit\n",
        "nothing else was written"
    );
    assert!(root.join("old/notes.md").exists(), "nothing was deleted");
    assert!(!matches(root, &ops));
}

#[test]
fn a_file_to_delete_that_changed_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    fs::write(root.join("old/notes.md"), "kept\n").unwrap();
    assert_eq!(check(root, &ops).unwrap_err().path, "old/notes.md");
    assert_eq!(
        execute(root, &ops, &contents).unwrap_err().path,
        "old/notes.md"
    );
    assert_eq!(
        fs::read_to_string(root.join("old/notes.md")).unwrap(),
        "kept\n"
    );
}

#[test]
fn a_file_that_appeared_where_the_plan_adds_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    fs::create_dir_all(root.join("skills/new")).unwrap();
    fs::write(root.join("skills/new/SKILL.md"), "someone else's\n").unwrap();
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(refusal.path, "skills/new/SKILL.md");
    assert_eq!(
        refusal.code, "path_exists",
        "not a change made while applying"
    );
    assert_eq!(
        fs::read_to_string(root.join("skills/new/SKILL.md")).unwrap(),
        "someone else's\n"
    );
    // Moving the file aside lets the same plan finish.
    fs::rename(
        root.join("skills/new/SKILL.md"),
        root.join("skills/new/mine.md"),
    )
    .unwrap();
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
}

/// Applies `base` -> `target` to a folder laid out as `base`, twice (the second run adopts), and
/// checks the folder ends as `target`.
fn apply_between(
    root: &Path,
    base: &[(&str, &str, bool)],
    target: &[(&str, &str, bool)],
) -> Vec<Op> {
    let (base, _) = revision(base);
    let (target, contents) = revision(target);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
    assert_eq!(scanned(root), from(&target));
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
    ops
}

#[test]
fn a_file_can_become_a_folder_between_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [("README.md", "# Kit\n", false), ("a", "file\n", false)];
    lay_out(root, &base);
    apply_between(
        root,
        &base,
        &[("README.md", "# Kit\n", false), ("a/b", "inside\n", false)],
    );
    assert_eq!(fs::read_to_string(root.join("a/b")).unwrap(), "inside\n");
}

#[test]
fn a_folder_can_become_a_file_between_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [
        ("README.md", "# Kit\n", false),
        ("a/b", "inside\n", false),
        ("a/c/d", "deeper\n", false),
    ];
    lay_out(root, &base);
    let ops = apply_between(
        root,
        &base,
        &[("README.md", "# Kit\n", false), ("a", "file\n", false)],
    );
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "file\n");
    // A restart after the deletions, before the write.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &[("README.md", "# Kit\n", false)]);
    let (_, contents) = revision(&[("a", "file\n", false)]);
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
}

#[test]
fn a_swap_is_refused_when_the_obstacle_is_not_what_the_plan_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [("README.md", "# Kit\n", false), ("a/b", "inside\n", false)];
    lay_out(root, &base);
    // A file of the person's own in the folder that becomes a file.
    fs::write(root.join("a/mine.md"), "mine\n").unwrap();
    let (base_revision, _) = revision(&base);
    let (target, contents) = revision(&[("README.md", "# Kit\n", false), ("a", "file\n", false)]);
    let ops = plan(&from(&base_revision), &target, &Ignore::defaults());
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!((refusal.path.as_str(), refusal.code), ("a", "not_a_file"));
    assert_eq!(fs::read_to_string(root.join("a/b")).unwrap(), "inside\n");
    assert_eq!(
        fs::read_to_string(root.join("a/mine.md")).unwrap(),
        "mine\n"
    );

    // A file that becomes a folder, edited since: never removed unseen.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [("README.md", "# Kit\n", false), ("a", "file\n", false)];
    lay_out(root, &base);
    fs::write(root.join("a"), "edited\n").unwrap();
    let (base_revision, _) = revision(&base);
    let (target, contents) =
        revision(&[("README.md", "# Kit\n", false), ("a/b", "inside\n", false)]);
    let ops = plan(&from(&base_revision), &target, &Ignore::defaults());
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(
        (refusal.path.as_str(), refusal.code),
        ("a", "folder_changed")
    );
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "edited\n");
}

/// A case-only rename with a content change, on a simulated case-insensitive volume: a hard link
/// makes `Foo.md` and `foo.md` one file, as they are on macOS.
// Linux only: these model a case- or normalization-insensitive macOS volume with hard links,
// and their assertions hold only on that model, not on a real macOS volume.
#[cfg(target_os = "linux")]
#[test]
fn a_case_only_rename_applies_on_a_case_insensitive_volume() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [("README.md", "# Kit\n", false), ("Foo.md", "old\n", false)];
    let target = [("README.md", "# Kit\n", false), ("foo.md", "new\n", false)];
    lay_out(root, &base);
    fs::hard_link(root.join("Foo.md"), root.join("foo.md")).unwrap();
    let (base_revision, _) = revision(&base);
    let (target_revision, contents) = revision(&target);
    let ops = plan(&from(&base_revision), &target_revision, &Ignore::defaults());
    assert_eq!(ops.len(), 2, "a write of foo.md and a deletion of Foo.md");
    check(root, &ops).unwrap();
    execute(root, &ops, &contents).unwrap();
    assert!(!root.join("Foo.md").exists());
    assert_eq!(fs::read_to_string(root.join("foo.md")).unwrap(), "new\n");
    assert!(matches(root, &ops));
    // What macOS shows after it: Foo.md is foo.md, with the target. The deletion counts as done,
    // and a run after a restart deletes nothing.
    fs::hard_link(root.join("foo.md"), root.join("Foo.md")).unwrap();
    assert!(matches(root, &ops));
    execute(root, &ops, &contents).unwrap();
    assert_eq!(fs::read_to_string(root.join("foo.md")).unwrap(), "new\n");

    // The same file edited since the base: neither spelling is free, and nothing changes.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &base);
    fs::write(root.join("Foo.md"), "edited\n").unwrap();
    fs::hard_link(root.join("Foo.md"), root.join("foo.md")).unwrap();
    let refusal = check(root, &ops).unwrap_err();
    assert_eq!(
        (refusal.path.as_str(), refusal.code),
        ("Foo.md", "folder_changed")
    );
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(
        (refusal.path.as_str(), refusal.code),
        ("Foo.md", "folder_changed")
    );
    assert_eq!(fs::read_to_string(root.join("foo.md")).unwrap(), "edited\n");

    // Two separate files on a case-sensitive volume: foo.md is the person's own, not the file
    // the plan deletes, so it is never overwritten even with the same content.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &base);
    fs::write(root.join("foo.md"), "old\n").unwrap();
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(
        (refusal.path.as_str(), refusal.code),
        ("foo.md", "path_exists")
    );
    assert_eq!(fs::read_to_string(root.join("Foo.md")).unwrap(), "old\n");
}

/// A folder listing that models a case-insensitive volume over hard links: a name in `aliases`
/// is a second spelling that opens the same file, so it is left out of the listing while the
/// spelling the volume stores (another name for the same file) is still there.
#[cfg(target_os = "linux")]
fn case_insensitive(aliases: &[&str]) -> impl Fn(&Path) -> io::Result<Vec<OsString>> + use<> {
    use std::os::unix::fs::MetadataExt;
    let aliases: Vec<OsString> = aliases.iter().map(OsString::from).collect();
    move |folder: &Path| {
        let mut entries = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            entries.push((entry.file_name(), entry.metadata()?.ino()));
        }
        Ok(entries
            .iter()
            .filter(|(name, ino)| {
                !(aliases.contains(name)
                    && entries
                        .iter()
                        .any(|(other, other_ino)| other != name && other_ino == ino))
            })
            .map(|(name, _)| name.clone())
            .collect())
    }
}

/// The local edits a scan of `root` shows against `target`.
#[cfg(target_os = "linux")]
fn drift_from(root: &Path, target: &Revision) -> Vec<drift::PathChange> {
    drift::diff(&from(target), &scanned(root))
}

/// A case-only rename with unchanged content on a case-insensitive volume: `foo.md` opens the
/// stored `Foo.md`, so the write already holds its target, but the volume still lists `Foo.md`.
/// The guarded deletion runs, and the folder ends with only the new spelling.
// Linux only: these model a case- or normalization-insensitive macOS volume with hard links,
// and their assertions hold only on that model, not on a real macOS volume.
#[cfg(target_os = "linux")]
#[test]
fn a_same_content_case_only_rename_stores_the_new_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = [("README.md", "# Kit\n", false), ("Foo.md", "same\n", false)];
    let target = [("README.md", "# Kit\n", false), ("foo.md", "same\n", false)];
    lay_out(root, &base);
    fs::hard_link(root.join("Foo.md"), root.join("foo.md")).unwrap();
    let list = case_insensitive(&["foo.md"]);
    let names = |root: &Path| {
        let mut names = list(root).unwrap();
        names.sort();
        names
    };
    assert_eq!(
        names(root),
        ["Foo.md", "README.md"],
        "the volume stores Foo.md"
    );
    let (base_revision, _) = revision(&base);
    let (target_revision, contents) = revision(&target);
    let ops = plan(&from(&base_revision), &target_revision, &Ignore::defaults());
    assert_eq!(ops.len(), 2, "a write of foo.md and a deletion of Foo.md");
    assert!(
        !matches_listed(root, &ops, &list),
        "not done while the volume stores Foo.md"
    );
    check_listed(root, &ops, &list).unwrap();
    execute_listed(root, &ops, &contents, &list).unwrap();
    assert!(matches_listed(root, &ops, &list));
    assert_eq!(
        names(root),
        ["README.md", "foo.md"],
        "only the new spelling"
    );
    assert!(!root.join("Foo.md").exists());
    assert_eq!(fs::read_to_string(root.join("foo.md")).unwrap(), "same\n");
    assert_eq!(drift_from(root, &target_revision), [], "no drift after it");
    // A run after a restart changes nothing.
    execute_listed(root, &ops, &contents, &list).unwrap();
    assert_eq!(drift_from(root, &target_revision), []);

    // A crash between the deletion and the write: on the volume, neither spelling is there.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &[("README.md", "# Kit\n", false)]);
    let list = case_insensitive(&[]);
    execute_listed(root, &ops, &contents, &list).unwrap();
    assert!(matches_listed(root, &ops, &list));
    assert_eq!(drift_from(root, &target_revision), []);
}

/// The same rename with a content change, and the edited cases in both directions, on the
/// modelled volume.
// Linux only: these model a case- or normalization-insensitive macOS volume with hard links,
// and their assertions hold only on that model, not on a real macOS volume.
#[cfg(target_os = "linux")]
#[test]
fn a_case_only_rename_with_a_content_change_or_an_edit_on_a_modelled_volume() {
    let base = [("README.md", "# Kit\n", false), ("Foo.md", "old\n", false)];
    let target = [("README.md", "# Kit\n", false), ("foo.md", "new\n", false)];
    let (base_revision, _) = revision(&base);
    let (target_revision, contents) = revision(&target);
    let ops = plan(&from(&base_revision), &target_revision, &Ignore::defaults());

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &base);
    fs::hard_link(root.join("Foo.md"), root.join("foo.md")).unwrap();
    let list = case_insensitive(&["foo.md"]);
    check_listed(root, &ops, &list).unwrap();
    execute_listed(root, &ops, &contents, &list).unwrap();
    assert!(matches_listed(root, &ops, &list));
    assert!(!root.join("Foo.md").exists());
    assert_eq!(fs::read_to_string(root.join("foo.md")).unwrap(), "new\n");
    assert_eq!(drift_from(root, &target_revision), []);

    // Edited since the base: refused at the deletion, whichever way the rename goes.
    for (old, new) in [("Foo.md", "foo.md"), ("foo.md", "Foo.md")] {
        let base = [("README.md", "# Kit\n", false), (old, "old\n", false)];
        let target = [("README.md", "# Kit\n", false), (new, "new\n", false)];
        let (base_revision, _) = revision(&base);
        let (target_revision, contents) = revision(&target);
        let ops = plan(&from(&base_revision), &target_revision, &Ignore::defaults());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        lay_out(root, &base);
        fs::write(root.join(old), "edited\n").unwrap();
        fs::hard_link(root.join(old), root.join(new)).unwrap();
        let list = case_insensitive(&[new]);
        let refusal = check_listed(root, &ops, &list).unwrap_err();
        assert_eq!(
            (refusal.path.as_str(), refusal.code),
            (old, "folder_changed")
        );
        let refusal = execute_listed(root, &ops, &contents, &list).unwrap_err();
        assert_eq!(
            (refusal.path.as_str(), refusal.code),
            (old, "folder_changed")
        );
        assert_eq!(fs::read_to_string(root.join(old)).unwrap(), "edited\n");
        assert!(!matches_listed(root, &ops, &list));
    }
}

/// An NFD to NFC rename of one file: the fold proposes the pair, and on a volume where the two
/// spellings are one file the write's path counts as cleared.
// Linux only: these model a case- or normalization-insensitive macOS volume with hard links,
// and their assertions hold only on that model, not on a real macOS volume.
#[cfg(target_os = "linux")]
#[test]
fn an_nfd_to_nfc_rename_is_cleared_on_a_same_file_volume() {
    let nfd = "cafe\u{301}.md";
    let nfc = "caf\u{e9}.md";
    let base = [("README.md", "# Kit\n", false), (nfd, "old\n", false)];
    let target = [("README.md", "# Kit\n", false), (nfc, "new\n", false)];
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &base);
    fs::hard_link(root.join(nfd), root.join(nfc)).unwrap();
    let list = case_insensitive(&[nfc]);
    let (base_revision, _) = revision(&base);
    let (target_revision, contents) = revision(&target);
    let ops = plan(&from(&base_revision), &target_revision, &Ignore::defaults());
    check_listed(root, &ops, &list).unwrap();
    execute_listed(root, &ops, &contents, &list).unwrap();
    assert!(matches_listed(root, &ops, &list));
    assert!(!root.join(nfd).exists());
    assert_eq!(fs::read_to_string(root.join(nfc)).unwrap(), "new\n");
    assert_eq!(drift_from(root, &target_revision), []);
}

#[test]
fn a_restart_mid_apply_adopts_what_was_written_and_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    // The recorded plan survives the restart as JSON.
    let recorded: Vec<Op> = serde_json::from_str(&serde_json::to_string(&ops).unwrap()).unwrap();
    assert_eq!(recorded, ops);
    // The crash came after some of the plan: README written, old/notes.md deleted, run.sh's
    // content in place with its old mode.
    fs::write(root.join("README.md"), "# Kit\n\nClearer.\n").unwrap();
    fs::remove_file(root.join("old/notes.md")).unwrap();
    // A temporary file the crash left behind.
    fs::write(root.join(".tool.cloudless-tmp"), "partial").unwrap();
    execute(root, &recorded, &contents).unwrap();
    assert!(matches(root, &recorded));
    assert_eq!(scanned(root), from(&target));
    #[cfg(unix)]
    assert!(executable(&root.join("run.sh")));
    // Running it once more changes nothing.
    execute(root, &recorded, &contents).unwrap();
    assert_eq!(scanned(root), from(&target));
}

#[test]
fn an_overwrite_replaces_edits_removes_additions_and_keeps_ignored_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    // Local edits: one file edited, one added, one flag changed, one removed; an ignored file.
    fs::write(root.join("README.md"), "# Mine\n").unwrap();
    fs::write(root.join("extra.md"), "added here\n").unwrap();
    set_executable(&root.join("tool"), false);
    fs::remove_file(root.join("skills/plan/SKILL.md")).unwrap();
    fs::write(root.join(".env"), "SECRET=keep-me\n").unwrap();
    let (target, contents) = revision(&TARGET);
    let local = scanned(root);
    assert!(
        !local.contains_key(".env"),
        "the scan leaves ignored paths out"
    );
    let ops = plan(&local, &target, &Ignore::defaults());
    execute(root, &ops, &contents).unwrap();
    assert!(matches(root, &ops));
    assert_eq!(scanned(root), from(&target));
    assert!(
        !root.join("extra.md").exists(),
        "a file added locally is removed"
    );
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "# Kit\n\nClearer.\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("skills/plan/SKILL.md")).unwrap(),
        "plan\n"
    );
    assert_eq!(
        fs::read_to_string(root.join(".env")).unwrap(),
        "SECRET=keep-me\n"
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_in_the_way_is_refused_and_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    lay_out(root, &BASE);
    fs::write(outside.path().join("victim"), "outside\n").unwrap();
    fs::remove_file(root.join("README.md")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("victim"), root.join("README.md")).unwrap();
    let (base, _) = revision(&BASE);
    let (target, contents) = revision(&TARGET);
    let ops = plan(&from(&base), &target, &Ignore::defaults());
    let refusal = execute(root, &ops, &contents).unwrap_err();
    assert_eq!(
        (refusal.path.as_str(), refusal.code),
        ("README.md", "symlink")
    );
    assert_eq!(
        fs::read_to_string(outside.path().join("victim")).unwrap(),
        "outside\n"
    );
}

#[test]
fn a_changed_file_goes_back_by_rename_when_hard_links_fail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    let aside = dir.path().join(temp_name("a.md"));
    let no_links = |_: &Path, _: &Path| Err(std::io::Error::other("no hard links here"));

    // The path is free: the file goes back where it was.
    fs::write(&aside, "changed\n").unwrap();
    assert_eq!(put_back(&aside, &path, no_links), Some(path.clone()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed\n");
    assert!(!aside.exists());

    // Something appeared at the path meanwhile: it stays, and the changed file is kept under a
    // visible conflict name, never under the temporary suffix the next write removes.
    fs::write(&aside, "changed again\n").unwrap();
    let kept = put_back(&aside, &path, no_links).unwrap();
    assert_eq!(kept, dir.path().join(format!("a.md{CONFLICT_SUFFIX}")));
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed\n");
    assert_eq!(fs::read_to_string(&kept).unwrap(), "changed again\n");
    assert!(!aside.exists());
    assert!(!kept.to_string_lossy().ends_with(TEMP_SUFFIX));

    // A second conflict gets its own name.
    fs::write(&aside, "third\n").unwrap();
    let second = put_back(&aside, &path, no_links).unwrap();
    assert_eq!(second, dir.path().join(format!("a.md{CONFLICT_SUFFIX}-2")));
    assert_eq!(fs::read_to_string(&kept).unwrap(), "changed again\n");

    // With hard links, the file goes back by link.
    fs::remove_file(&path).unwrap();
    fs::write(&aside, "linked\n").unwrap();
    assert_eq!(
        put_back(&aside, &path, |from, to| fs::hard_link(from, to)),
        Some(path.clone())
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "linked\n");
    assert!(!aside.exists());
}

#[test]
fn an_overwrite_plan_follows_the_targets_ignore_rules() {
    let (target, _) = revision(&[
        ("README.md", "new\n", false),
        (".env.example", "KEY=\n", false),
        ("dist/out.js", "out\n", false),
    ]);
    let old = Ignore::defaults();
    // The target re-includes .env.example and newly ignores dist/.
    let new = Ignore::new(&["!.env.example", "dist/"]).unwrap();
    let mut local: BTreeMap<String, FileState> = BTreeMap::new();
    local.insert("README.md".to_owned(), (sha256(b"old\n"), false));
    local.insert("dist/stale.js".to_owned(), (sha256(b"stale\n"), false));
    let ops = plan(&local, &target, &old);
    assert!(ops.iter().any(|op| op.path == "dist/stale.js"));

    let ops = retarget(&ops, &target, &old, &new);
    let paths: Vec<&str> = ops.iter().map(|op| op.path.as_str()).collect();
    assert_eq!(paths, [".env.example", "README.md"]);
    assert_eq!(ops[0].expected, None);
    assert!(ops[0].target.is_some());
    // The same as planning with the target's rules from the start.
    assert_eq!(ops, plan(&local, &target, &new));
}
