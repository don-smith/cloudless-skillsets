//! The revision format: frozen vectors, round trips, bounds and rejections.
//!
//! The vectors are literal bytes built outside this codec. They never change: a shared revision
//! is permanent, so a change that breaks them needs a new format version instead.

use super::codec::{
    CodecError, MAX_CANONICAL_BYTES, MAX_CLOSES, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES,
    Revision, RevisionFile, colliding_path, parse_hex,
};

const VECTOR_FIRST: &str = concat!(
    "43534b4c53",
    "01",
    "01",
    "1111111111111111111111111111111111111111111111111111111111111111",
    "22222222222222222222222222222222",
    "000102030405060708090a0b0c0d0e0f",
    "0000019b2dcd7c00",
    "00",
    "00",
    "0006",
    "4d79466c6f77",
    "0000",
    "0002",
    "09",
    "524541444d452e6d64",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "000000000000000c",
    "00",
    "0a",
    "62696e2f72756e2e7368",
    "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
    "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
    "0000000000000007",
    "01",
);

const VECTOR_CHILD: &str = concat!(
    "43534b4c53",
    "01",
    "01",
    "1111111111111111111111111111111111111111111111111111111111111111",
    "33333333333333333333333333333333",
    "000102030405060708090a0b0c0d0e0f",
    "0000019b2dcd7c01",
    "01",
    "4444444444444444444444444444444444444444444444444444444444444444",
    "02",
    "5555555555555555555555555555555555555555555555555555555555555555",
    "6666666666666666666666666666666666666666666666666666666666666666",
    "0007",
    "44c3a97369676e",
    "000d",
    "436c6561726572206578697473",
    "0001",
    "01",
    "61",
    "0101010101010101010101010101010101010101010101010101010101010101",
    "0202020202020202020202020202020202020202020202020202020202020202",
    "0000000000000000",
    "00",
);

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn ids() -> [u8; 16] {
    core::array::from_fn(|index| index as u8)
}

fn first() -> Revision {
    Revision {
        author: [0x11; 32],
        nonce: [0x22; 16],
        skill_set_id: ids(),
        sent_at: 1_766_000_000_000,
        parent: None,
        closes: Vec::new(),
        name: "MyFlow".to_owned(),
        summary: String::new(),
        files: vec![
            RevisionFile {
                path: "README.md".to_owned(),
                blob_id: [0xaa; 32],
                sha256: [0xbb; 32],
                size: 12,
                executable: false,
            },
            RevisionFile {
                path: "bin/run.sh".to_owned(),
                blob_id: [0xcc; 32],
                sha256: [0xdd; 32],
                size: 7,
                executable: true,
            },
        ],
    }
}

fn child() -> Revision {
    Revision {
        author: [0x11; 32],
        nonce: [0x33; 16],
        skill_set_id: ids(),
        sent_at: 1_766_000_000_001,
        parent: Some([0x44; 32]),
        closes: vec![[0x55; 32], [0x66; 32]],
        name: "Désign".to_owned(),
        summary: "Clearer exits".to_owned(),
        files: vec![RevisionFile {
            path: "a".to_owned(),
            blob_id: [0x01; 32],
            sha256: [0x02; 32],
            size: 0,
            executable: false,
        }],
    }
}

#[test]
fn frozen_vectors_encode_and_decode_exactly() {
    for (revision, vector) in [(first(), VECTOR_FIRST), (child(), VECTOR_CHILD)] {
        let expected = bytes(vector);
        assert_eq!(revision.encode().unwrap(), expected);
        assert_eq!(Revision::decode(&expected).unwrap(), revision);
    }
    assert_eq!(bytes(VECTOR_FIRST).len(), 260);
    assert_eq!(bytes(VECTOR_CHILD).len(), 278);
}

#[test]
fn round_trips_are_exact() {
    for revision in [first(), child()] {
        let encoded = revision.encode().unwrap();
        let decoded = Revision::decode(&encoded).unwrap();
        assert_eq!(decoded.encode().unwrap(), encoded);
    }
}

#[test]
fn equal_inputs_encode_equally_and_meaningful_changes_do_not() {
    assert_eq!(first().encode().unwrap(), first().encode().unwrap());
    let mut executable = first();
    executable.files[0].executable = true;
    let mut content = first();
    content.files[0].sha256 = [0xbc; 32];
    let mut nonce = first();
    nonce.nonce[0] = 0;
    for changed in [executable, content, nonce] {
        assert_ne!(changed.encode().unwrap(), first().encode().unwrap());
    }
}

#[test]
fn header_damage_is_refused_with_its_own_error() {
    let good = bytes(VECTOR_FIRST);
    let mut magic = good.clone();
    magic[0] = b'X';
    assert_eq!(Revision::decode(&magic), Err(CodecError::BadMagic));
    let mut version = good.clone();
    version[5] = 2;
    assert_eq!(Revision::decode(&version), Err(CodecError::BadVersion));
    let mut kind = good.clone();
    kind[6] = 2;
    assert_eq!(Revision::decode(&kind), Err(CodecError::BadKind));
    let mut trailing = good.clone();
    trailing.push(0);
    assert_eq!(Revision::decode(&trailing), Err(CodecError::TrailingBytes));
    assert_eq!(
        Revision::decode(&good[..good.len() - 1]),
        Err(CodecError::Truncated)
    );
    assert_eq!(Revision::decode(&[]), Err(CodecError::Truncated));
    let mut flag = good.clone();
    // magic 5 + version 1 + kind 1 + author 32 + nonce 16 + id 16 + sent_at 8 = 79.
    flag[79] = 2;
    assert_eq!(Revision::decode(&flag), Err(CodecError::BadParentFlag));
}

#[test]
fn file_damage_is_refused() {
    let good = bytes(VECTOR_FIRST);
    let mut flags = good.clone();
    *flags.last_mut().unwrap() = 0x03;
    assert_eq!(Revision::decode(&flags), Err(CodecError::FileFlagsInvalid));
    let mut flags = good.clone();
    *flags.last_mut().unwrap() = 0x80;
    assert_eq!(Revision::decode(&flags), Err(CodecError::FileFlagsInvalid));

    let mut unsorted = first();
    unsorted.files.swap(0, 1);
    assert_eq!(unsorted.encode(), Err(CodecError::PathsNotSorted));
    let mut duplicate = first();
    duplicate.files[1].path = "README.md".to_owned();
    assert_eq!(duplicate.encode(), Err(CodecError::PathsNotSorted));

    // The same bytes with the two files swapped decode as unsorted, not as a new order.
    let mut raw = first().encode().unwrap();
    let files_start = raw.len() - (1 + 9 + 32 + 32 + 8 + 1) - (1 + 10 + 32 + 32 + 8 + 1);
    let (head, tail) = raw.split_at_mut(files_start);
    let (one, two) = tail.split_at(1 + 9 + 32 + 32 + 8 + 1);
    let mut reordered = head.to_vec();
    reordered.extend_from_slice(two);
    reordered.extend_from_slice(one);
    assert_eq!(
        Revision::decode(&reordered),
        Err(CodecError::PathsNotSorted)
    );
}

#[test]
fn paths_must_be_plain_relative_paths() {
    for path in [
        "", "/abs", "a//b", "a/", "./a", "a/../b", "..", "a\\b", "a\nb", "a\0b",
    ] {
        let mut revision = first();
        revision.files[0].path = path.to_owned();
        revision.files.truncate(1);
        assert_eq!(revision.encode(), Err(CodecError::PathInvalid), "{path:?}");
    }
    let mut long = first();
    long.files.truncate(1);
    long.files[0].path = "a".repeat(256);
    assert_eq!(long.encode(), Err(CodecError::PathInvalid));
    long.files[0].path = "a".repeat(255);
    assert!(long.encode().is_ok());
}

#[test]
fn git_folders_and_temporary_names_are_invalid_paths() {
    for path in [
        ".git/config",
        ".GIT/config",
        ".Git/hooks/pre-commit",
        "a/.git/x",
        "a/.git",
        ".git",
        "skills/.gIt/config",
        "README.md.cloudless-tmp",
        "a/.b.cloudless-tmp",
    ] {
        let mut revision = first();
        revision.files.truncate(1);
        revision.files[0].path = path.to_owned();
        assert_eq!(revision.encode(), Err(CodecError::PathInvalid), "{path:?}");
    }
    for path in [
        ".gitignore",
        ".github/workflows/ci.yml",
        "a/git/x",
        "my.git",
        "a.cloudless-tmp/b",
    ] {
        let mut revision = first();
        revision.files.truncate(1);
        revision.files[0].path = path.to_owned();
        assert!(revision.encode().is_ok(), "{path:?}");
    }
}

#[test]
fn a_received_revision_with_a_git_path_is_refused() {
    // The bytes of a valid revision with `.gid/config`, then the one byte that makes it `.git`:
    // the same length and order, so only the path rule can refuse it.
    let mut revision = first();
    revision.files.truncate(1);
    revision.files[0].path = ".gid/config".to_owned();
    let mut bytes = revision.encode().unwrap();
    let at = bytes
        .windows(11)
        .position(|window| window == b".gid/config")
        .unwrap();
    bytes[at + 3] = b't';
    assert_eq!(Revision::decode(&bytes), Err(CodecError::PathInvalid));
    bytes[at + 1] = b'G';
    bytes[at + 2] = b'I';
    bytes[at + 3] = b'T';
    assert_eq!(Revision::decode(&bytes), Err(CodecError::PathInvalid));
}

#[test]
fn paths_that_collide_on_some_file_system_are_refused() {
    for pair in [
        ["README.md", "readme.md"],
        ["Docs/a.md", "docs/A.md"],
        ["a", "a/b"],
        ["A", "a/b"],
        ["a/B", "a/b/c"],
    ] {
        let mut sorted = pair;
        sorted.sort_unstable();
        let mut revision = first();
        revision.files.truncate(1);
        let file = revision.files[0].clone();
        revision.files = sorted
            .iter()
            .map(|path| RevisionFile {
                path: (*path).to_owned(),
                ..file.clone()
            })
            .collect();
        assert_eq!(revision.encode(), Err(CodecError::PathsCollide), "{pair:?}");
    }
    let found =
        |paths: &[&'static str]| colliding_path(paths.iter().copied()).map(|c| (c.path, c.other));
    assert_eq!(found(&["a/b", "a"]), Some(("a", "a/b")));
    assert_eq!(found(&["a", "A"]), Some(("A", "a")));
    assert_eq!(found(&["x/A/y", "x/a/z"]), Some(("x/a/z", "x/A/y")));
    assert_eq!(found(&["X/a/y", "x/A/z"]), Some(("x/A/z", "X/a/y")));
    assert_eq!(found(&["a/b", "a/c", "ab", "b/a", "x/A/y", "x/A/z"]), None);
    // The format folds ASCII only: these are distinct paths in any build.
    assert_eq!(found(&["\u{c9}.md", "\u{e9}.md", "e\u{301}.md"]), None);
}

/// Two names that differ only in non-ASCII case, and a third in NFD, as literal bytes. The
/// format folds ASCII only, so this revision is valid in every build whatever its Unicode
/// tables; a publisher refuses it locally instead. Never change this vector.
const VECTOR_NON_ASCII_PATHS: &str = concat!(
    "43534b4c53",
    "01",
    "01",
    "1111111111111111111111111111111111111111111111111111111111111111",
    "77777777777777777777777777777777",
    "000102030405060708090a0b0c0d0e0f",
    "0000019b2dcd7c02",
    "00",
    "00",
    "0006",
    "4d79466c6f77",
    "0000",
    "0003",
    "06",
    "65cc812e6d64",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "000000000000000c",
    "00",
    "05",
    "c3892e6d64",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "000000000000000c",
    "00",
    "05",
    "c3a92e6d64",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "000000000000000c",
    "00",
);

#[test]
fn non_ascii_case_pairs_are_valid_in_the_format() {
    let raw = bytes(VECTOR_NON_ASCII_PATHS);
    let revision = Revision::decode(&raw).unwrap();
    let paths: Vec<&str> = revision
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["e\u{301}.md", "\u{c9}.md", "\u{e9}.md"]);
    assert_eq!(revision.nonce, [0x77; 16]);
    assert_eq!(revision.encode().unwrap(), raw);
}

#[test]
fn invisible_format_characters_are_invalid_in_paths() {
    for c in [
        '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202E}', '\u{206A}',
        '\u{206F}', '\u{FEFF}',
    ] {
        for path in [
            format!(".g{c}it/config"),
            format!("a{c}.md"),
            format!("{c}"),
        ] {
            let mut revision = first();
            revision.files.truncate(1);
            revision.files[0].path = path.clone();
            assert_eq!(revision.encode(), Err(CodecError::PathInvalid), "{path:?}");
        }
    }
    // Neighbours of the ranges stay valid.
    for c in [
        '\u{200B}', '\u{2010}', '\u{2029}', '\u{202F}', '\u{2069}', '\u{2070}', '\u{FEFE}',
    ] {
        let mut revision = first();
        revision.files.truncate(1);
        revision.files[0].path = format!("a{c}.md");
        assert!(revision.encode().is_ok(), "{c:?}");
    }
}

#[test]
fn field_limits_are_enforced() {
    let mut name = first();
    name.name = "n".repeat(81);
    assert_eq!(name.encode(), Err(CodecError::NameInvalid));
    name.name = "é".repeat(80);
    assert!(name.encode().is_ok());
    name.name = String::new();
    assert_eq!(name.encode(), Err(CodecError::NameInvalid));
    name.name = "a\tb".to_owned();
    assert_eq!(name.encode(), Err(CodecError::NameInvalid));

    let mut summary = first();
    summary.summary = "s".repeat(281);
    assert_eq!(summary.encode(), Err(CodecError::SummaryInvalid));
    summary.summary = "s".repeat(280);
    assert!(summary.encode().is_ok());

    let mut closes = first();
    closes.closes = (0..=MAX_CLOSES as u8).map(|n| [n; 32]).collect();
    assert_eq!(closes.encode(), Err(CodecError::TooManyCloses));
    closes.closes = vec![[2; 32], [1; 32]];
    assert_eq!(closes.encode(), Err(CodecError::ClosesInvalid));
    closes.closes = vec![[1; 32], [1; 32]];
    assert_eq!(closes.encode(), Err(CodecError::ClosesInvalid));
    closes.parent = Some([1; 32]);
    closes.closes = vec![[1; 32]];
    assert_eq!(closes.encode(), Err(CodecError::ClosesInvalid));

    let mut time = first();
    time.sent_at = i64::MAX as u64 + 1;
    assert_eq!(time.encode(), Err(CodecError::SentAtInvalid));

    let mut none = first();
    none.files.clear();
    assert_eq!(none.encode(), Err(CodecError::NoFiles));

    let mut large = first();
    large.files[0].size = MAX_FILE_BYTES + 1;
    assert_eq!(large.encode(), Err(CodecError::FileTooLarge));
    large.files[0].size = MAX_FILE_BYTES;
    assert!(large.encode().is_ok());

    let mut conflict = first();
    conflict.files[1].blob_id = conflict.files[0].blob_id;
    assert_eq!(conflict.encode(), Err(CodecError::BlobConflict));
}

fn many(count: usize, path_bytes: usize, size: u64) -> Revision {
    let mut revision = first();
    revision.files = (0..count)
        .map(|index| {
            let stem = format!("{index:05}");
            RevisionFile {
                path: format!("{stem}{}", "p".repeat(path_bytes - stem.len())),
                blob_id: [0; 32],
                sha256: [0; 32],
                size,
                executable: false,
            }
        })
        .collect();
    revision
}

#[test]
fn count_total_and_record_limits_each_have_an_error() {
    assert_eq!(
        many(MAX_FILES + 1, 8, 0).encode(),
        Err(CodecError::TooManyFiles)
    );
    assert!(many(MAX_FILES, 8, 0).encode().is_ok());

    const { assert!(5 * MAX_FILE_BYTES > MAX_TOTAL_BYTES) };
    let over = many(5, 8, MAX_FILE_BYTES);
    assert_eq!(over.encode(), Err(CodecError::TotalTooLarge));
    assert!(many(4, 8, MAX_FILE_BYTES).encode().is_ok());

    // 1,000 files with 255-byte paths need 329 bytes each: more than a record may hold.
    let record = many(MAX_FILES, 255, 0);
    assert_eq!(record.encode(), Err(CodecError::RecordTooLarge));
    let mut oversized = vec![0_u8; MAX_CANONICAL_BYTES + 1];
    oversized[..7].copy_from_slice(b"CSKLS\x01\x01");
    assert_eq!(
        Revision::decode(&oversized),
        Err(CodecError::RecordTooLarge)
    );
}

#[test]
fn the_largest_record_that_fits_round_trips() {
    // A header of 1,351 bytes with this name and summary, then 329 bytes per file: 792 fit.
    let mut revision = many(792, 255, 1);
    revision.name = "é".repeat(80);
    revision.summary = "é".repeat(280);
    revision.parent = Some([9; 32]);
    revision.closes = (10..10 + MAX_CLOSES as u8).map(|n| [n; 32]).collect();
    let encoded = revision.encode().unwrap();
    assert!(encoded.len() <= MAX_CANONICAL_BYTES);
    assert_eq!(Revision::decode(&encoded).unwrap(), revision);
    revision.files = many(793, 255, 1).files;
    assert_eq!(revision.encode(), Err(CodecError::RecordTooLarge));
}

#[test]
fn hex_parsing_is_strict() {
    assert_eq!(parse_hex::<2>("0aff"), Some([0x0a, 0xff]));
    assert_eq!(parse_hex::<2>("0AFF"), None);
    assert_eq!(parse_hex::<2>("0af"), None);
    assert_eq!(parse_hex::<2>("0afg"), None);
}
