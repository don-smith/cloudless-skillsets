//! Folder tests against real temporary directories.

use std::fs;
use std::path::Path;

use super::codec::{TEMP_SUFFIX, temp_name};
use super::mapping::{Refusal, check_root, git_root};
use super::*;

const NEVER: &dyn Fn() -> bool = &|| false;

fn scan_all(root: &Path, extra: &[&str]) -> Scan {
    scan(root, &Ignore::new(extra).unwrap(), 1000, NEVER).unwrap()
}

fn paths(scan: &Scan) -> Vec<&str> {
    scan.files.iter().map(|file| file.path.as_str()).collect()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
fn set_mode(path: &Path, bits: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
}

#[test]
fn scan_lists_every_file_type_with_hash_size_and_hidden_files() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::write(path.join("README.md"), "# Hi\n").unwrap();
    fs::write(path.join(".editorconfig"), "x").unwrap();
    fs::create_dir_all(path.join("skills/plan/assets")).unwrap();
    fs::write(path.join("skills/plan/SKILL.md"), "---\n").unwrap();
    fs::write(
        path.join("skills/plan/assets/logo.png"),
        [0u8, 159, 146, 150],
    )
    .unwrap();
    fs::create_dir(path.join(".github")).unwrap();
    fs::write(path.join(".github/config.yml"), "a: 1").unwrap();

    let scan = scan_all(path, &[]);
    assert_eq!(
        paths(&scan),
        [
            ".editorconfig",
            ".github/config.yml",
            "README.md",
            "skills/plan/SKILL.md",
            "skills/plan/assets/logo.png",
        ]
    );
    let readme = &scan.files[2];
    assert_eq!(readme.sha256, sha256(b"# Hi\n"));
    assert_eq!(readme.size, 5);
    assert!(!scan.truncated);
    assert!(scan.symlinks.is_empty());
    assert!(scan.unreadable.is_empty());
}

#[test]
fn scan_applies_default_and_manifest_ignores_with_negation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    for folder in [".git/objects", "node_modules/pkg", "dist", "keep"] {
        fs::create_dir_all(path.join(folder)).unwrap();
    }
    for file in [
        ".git/HEAD",
        ".git/objects/ab",
        "node_modules/pkg/index.js",
        ".DS_Store",
        "debug.log",
        "important.log",
        ".env",
        ".env.local",
        "dist/out.js",
        "keep/a.tmp",
        "keep/b.txt",
        "README.md",
    ] {
        fs::write(path.join(file), "x").unwrap();
    }
    fs::write(path.join(format!(".README.md{TEMP_SUFFIX}")), "x").unwrap();

    let defaults = scan_all(path, &[]);
    assert_eq!(
        paths(&defaults),
        ["README.md", "dist/out.js", "keep/a.tmp", "keep/b.txt"]
    );
    // .git, node_modules, .DS_Store, debug.log, important.log, .env, .env.local
    assert_eq!(defaults.ignored, 7);

    let manifest = scan_all(path, &["dist/", "*.tmp", "!important.log"]);
    assert_eq!(
        paths(&manifest),
        ["README.md", "important.log", "keep/b.txt"]
    );
}

#[test]
fn a_git_folder_stays_ignored_whatever_the_manifest_says() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    for folder in [".git", "sub/.GIT", "keep"] {
        fs::create_dir_all(path.join(folder)).unwrap();
    }
    for file in [".git/config", "sub/.GIT/config", "keep/.git", "keep/b.txt"] {
        fs::write(path.join(file), "x").unwrap();
    }
    for extra in [
        &["!.git/"][..],
        &["!.git", "!**/.git/**", "!/.git/config"][..],
        &["!.GIT/", "!sub/.GIT/config"][..],
    ] {
        let scan = scan_all(path, extra);
        assert_eq!(paths(&scan), ["keep/b.txt"], "{extra:?}");
        let ignore = Ignore::new(extra).unwrap();
        assert!(ignore.is_ignored(".git/config", false));
        assert!(ignore.is_ignored("a/.Git/x", false));
        assert!(ignore.is_ignored(".git", false));
    }
}

#[cfg(unix)]
#[test]
fn scan_reports_executable_flags() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::write(path.join("run.sh"), "#!/bin/sh\n").unwrap();
    fs::write(path.join("notes.txt"), "x").unwrap();
    fs::write(path.join("group-only"), "x").unwrap();
    set_mode(&path.join("run.sh"), 0o755);
    set_mode(&path.join("notes.txt"), 0o644);
    set_mode(&path.join("group-only"), 0o650);

    let scan = scan_all(path, &[]);
    let executable: Vec<(&str, bool)> = scan
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.executable))
        .collect();
    assert_eq!(
        executable,
        [("group-only", true), ("notes.txt", false), ("run.sh", true)]
    );
}

#[cfg(unix)]
#[test]
fn scan_lists_symbolic_links_without_following_them() {
    use std::os::unix::fs::symlink;

    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("root");
    let outside = parent.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "outside").unwrap();
    fs::write(root.join("real.md"), "x").unwrap();
    symlink(&outside, root.join("linked-folder")).unwrap();
    symlink(outside.join("secret.txt"), root.join("linked-file")).unwrap();
    symlink(root.join("missing"), root.join("dangling")).unwrap();

    let scan = scan_all(&root, &[]);
    assert_eq!(paths(&scan), ["real.md"]);
    assert_eq!(scan.symlinks, ["dangling", "linked-file", "linked-folder"]);
}

#[cfg(unix)]
#[test]
fn scan_reports_an_unreadable_subtree_and_keeps_going() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::create_dir(path.join("locked")).unwrap();
    fs::write(path.join("locked/inside.txt"), "x").unwrap();
    fs::write(path.join("closed.txt"), "x").unwrap();
    fs::write(path.join("open.txt"), "x").unwrap();
    set_mode(&path.join("locked"), 0o000);
    set_mode(&path.join("closed.txt"), 0o000);
    // Root can read anything; the check only means something for an ordinary user.
    let privileged = fs::read_dir(path.join("locked")).is_ok();

    let scan = scan_all(path, &[]);
    set_mode(&path.join("locked"), 0o755);
    if privileged {
        return;
    }
    assert_eq!(paths(&scan), ["open.txt"]);
    assert_eq!(scan.unreadable, ["closed.txt", "locked/"]);
}

#[test]
fn scan_stops_at_its_limit_and_when_cancelled() {
    let root = tempfile::tempdir().unwrap();
    for index in 0..5 {
        fs::write(root.path().join(format!("{index}.txt")), "x").unwrap();
    }
    let limited = scan(root.path(), &Ignore::defaults(), 3, NEVER).unwrap();
    assert_eq!(limited.files.len(), 3);
    assert!(limited.truncated);

    let cancelled = scan(root.path(), &Ignore::defaults(), 100, &|| true).unwrap_err();
    assert_eq!(cancelled.kind(), std::io::ErrorKind::Interrupted);
    assert!(
        scan(
            &root.path().join("missing"),
            &Ignore::defaults(),
            100,
            NEVER
        )
        .is_err()
    );
}

#[test]
fn write_atomic_writes_new_files_and_their_folders() {
    let root = tempfile::tempdir().unwrap();
    let hash = write_atomic(
        root.path(),
        Path::new("skills/new/SKILL.md"),
        b"hello",
        None,
        Mode::Keep,
    )
    .unwrap();
    assert_eq!(hash, sha256(b"hello"));
    assert_eq!(
        fs::read(root.path().join("skills/new/SKILL.md")).unwrap(),
        b"hello"
    );
    assert!(
        !root
            .path()
            .join("skills/new")
            .join(temp_name("SKILL.md"))
            .exists()
    );
}

#[test]
fn write_atomic_refuses_a_file_that_changed_since_it_was_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("notes.md");
    fs::write(&file, "seen").unwrap();
    let seen = sha256(b"seen");
    fs::write(&file, "edited meanwhile").unwrap();

    let refused = write_atomic(
        root.path(),
        Path::new("notes.md"),
        b"mine",
        Some(seen),
        Mode::Keep,
    );
    assert!(
        matches!(refused, Err(WriteRefused::Changed { found: Some(found) }) if found == sha256(b"edited meanwhile"))
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "edited meanwhile");

    // A file that appeared, when none was expected, is refused too.
    let appeared = write_atomic(
        root.path(),
        Path::new("notes.md"),
        b"mine",
        None,
        Mode::Keep,
    );
    assert!(matches!(appeared, Err(WriteRefused::Changed { .. })));
    // And one that went away.
    let gone = write_atomic(
        root.path(),
        Path::new("gone.md"),
        b"mine",
        Some(seen),
        Mode::Keep,
    );
    assert!(matches!(gone, Err(WriteRefused::Changed { found: None })));

    let current = sha256(b"edited meanwhile");
    write_atomic(
        root.path(),
        Path::new("notes.md"),
        b"mine",
        Some(current),
        Mode::Keep,
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
}

#[cfg(unix)]
#[test]
fn write_atomic_keeps_or_sets_the_mode() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("run.sh");
    fs::write(&script, "v1").unwrap();
    set_mode(&script, 0o750);

    write_atomic(
        root.path(),
        Path::new("run.sh"),
        b"v2",
        Some(sha256(b"v1")),
        Mode::Keep,
    )
    .unwrap();
    assert_eq!(mode(&script), 0o750, "kept");

    write_atomic(
        root.path(),
        Path::new("run.sh"),
        b"v3",
        Some(sha256(b"v2")),
        Mode::Executable(false),
    )
    .unwrap();
    assert_eq!(
        mode(&script),
        0o640,
        "executable bits cleared, the rest kept"
    );

    write_atomic(
        root.path(),
        Path::new("run.sh"),
        b"v4",
        Some(sha256(b"v3")),
        Mode::Executable(true),
    )
    .unwrap();
    assert_eq!(mode(&script), 0o750, "executable for whoever may read it");

    write_atomic(
        root.path(),
        Path::new("new.sh"),
        b"x",
        None,
        Mode::Executable(true),
    )
    .unwrap();
    assert_ne!(mode(&root.path().join("new.sh")) & 0o100, 0);
    write_atomic(
        root.path(),
        Path::new("plain.txt"),
        b"x",
        None,
        Mode::Executable(false),
    )
    .unwrap();
    assert_eq!(mode(&root.path().join("plain.txt")) & 0o111, 0);
}

#[cfg(unix)]
#[test]
fn write_atomic_refuses_paths_that_leave_the_root_or_pass_through_links() {
    use std::os::unix::fs::symlink;

    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("root");
    let outside = parent.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    symlink(&outside, root.join("link")).unwrap();
    symlink(outside.join("target"), root.join("file-link")).unwrap();

    for (rel, check) in [
        ("../escape", "outside"),
        ("/abs", "outside"),
        ("", "outside"),
        ("a/./b", "ok-or-outside"),
        ("link/x", "symlink"),
        ("file-link", "symlink"),
    ] {
        let result = write_atomic(&root, Path::new(rel), b"x", None, Mode::Keep);
        match check {
            "outside" => assert!(matches!(result, Err(WriteRefused::OutsideRoot)), "{rel}"),
            "symlink" => assert!(matches!(result, Err(WriteRefused::Symlink)), "{rel}"),
            _ => {}
        }
    }
    assert!(
        fs::read_dir(&outside).unwrap().next().is_none(),
        "nothing was written outside"
    );
}

#[test]
fn mapping_guards_refuse_unsafe_or_conflicting_folders() {
    let folders = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let at = |path: &Path| path.to_str().unwrap().to_owned();
    let mapped_folder = folders.path().join("mapped");
    let free = folders.path().join("free");
    fs::create_dir_all(mapped_folder.join("inner")).unwrap();
    fs::create_dir(&free).unwrap();
    fs::write(folders.path().join("file.txt"), "x").unwrap();
    fs::create_dir(data.path().join("sub")).unwrap();
    let mapped = vec![at(&mapped_folder.canonicalize().unwrap())];

    let reason = |path: String| {
        check_root(&path, data.path(), &mapped)
            .unwrap_err()
            .reason()
    };
    assert_eq!(reason("relative/folder".to_owned()), "not_absolute");
    assert_eq!(reason(at(&folders.path().join("missing"))), "not_found");
    assert_eq!(
        reason(at(&folders.path().join("file.txt"))),
        "not_a_directory"
    );
    assert_eq!(reason(at(data.path())), "inside_data_directory");
    assert_eq!(
        reason(at(&data.path().join("sub"))),
        "inside_data_directory"
    );
    assert_eq!(
        reason(at(data.path().parent().unwrap())),
        "contains_data_directory"
    );
    assert_eq!(reason(at(&mapped_folder)), "overlapping_mapping");
    assert_eq!(
        reason(at(&mapped_folder.join("inner"))),
        "overlapping_mapping"
    );
    assert_eq!(reason(at(folders.path())), "overlapping_mapping");

    let accepted = check_root(&at(&free), data.path(), &mapped).unwrap();
    assert_eq!(accepted, free.canonicalize().unwrap());
    // The canonical form resolves `..`.
    let indirect = format!("{}/../free", at(&mapped_folder));
    assert_eq!(
        check_root(&indirect, data.path(), &mapped).unwrap(),
        accepted
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_refused() {
    let folders = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let locked = folders.path().join("locked");
    fs::create_dir(&locked).unwrap();
    set_mode(&locked, 0o000);
    let privileged = fs::read_dir(&locked).is_ok();
    let result = check_root(locked.to_str().unwrap(), data.path(), &[]);
    set_mode(&locked, 0o755);
    if !privileged {
        assert_eq!(result.unwrap_err(), Refusal::Unreadable);
    }
}

#[test]
fn a_git_working_tree_is_found_above_the_folder() {
    let folders = tempfile::tempdir().unwrap();
    let repository = folders.path().join("repository");
    fs::create_dir_all(repository.join(".git")).unwrap();
    fs::create_dir_all(repository.join("skills/set")).unwrap();
    let plain = folders.path().join("plain");
    fs::create_dir(&plain).unwrap();

    assert_eq!(
        git_root(&repository.join("skills/set")),
        Some(repository.to_string_lossy().into_owned())
    );
    // A linked worktree has a `.git` file.
    let worktree = folders.path().join("worktree");
    fs::create_dir(&worktree).unwrap();
    fs::write(worktree.join(".git"), "gitdir: elsewhere").unwrap();
    assert!(git_root(&worktree).is_some());
    // The temporary directory itself may live inside a repository on some machines.
    if git_root(folders.path()).is_none() {
        assert_eq!(git_root(&plain), None);
    }
}
