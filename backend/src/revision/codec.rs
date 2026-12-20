//! The revision record: its canonical bytes, written and read strictly.
//!
//! `REVISION_FORMAT.md` describes the layout. The format is permanent once a revision is shared:
//! `decode` accepts exactly what `encode` writes, `encode(decode(x)) == x`, and the frozen test
//! vectors in `tests.rs` fail when either side changes.

use std::collections::BTreeMap;

use crate::folder::codec::TEMP_SUFFIX;

/// The purpose every revision record is appended under.
pub const PURPOSE: &str = "skillset.revision";
/// The first bytes of every record.
pub const MAGIC: &[u8; 5] = b"CSKLS";
/// The format version this build writes and reads.
pub const VERSION: u8 = 0x01;
/// The record kind of a revision.
pub const KIND_REVISION: u8 = 0x01;

/// The most files one revision holds.
pub const MAX_FILES: usize = 1_000;
/// The largest file one revision holds: one blob.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// The most bytes all of a revision's files hold together.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// The largest canonical record the record log accepts.
pub const MAX_CANONICAL_BYTES: usize = 262_144;
/// The most other tips one revision closes.
pub const MAX_CLOSES: usize = 16;
/// The longest name, in Unicode scalar values (`skillset.json` allows 1 to 80 characters).
pub const MAX_NAME_CHARS: usize = 80;
/// The longest summary, in Unicode scalar values.
pub const MAX_SUMMARY_CHARS: usize = 280;
/// The longest file path, in UTF-8 bytes.
pub const MAX_PATH_BYTES: usize = 255;
/// Bit 0 of a file's flags byte: the file is executable. No other bit may be set.
pub const FLAG_EXECUTABLE: u8 = 0x01;

/// A raw 32-byte value: a key, a record ID, a blob ID or a SHA-256 digest.
pub type Hash = [u8; 32];

/// One file of a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionFile {
    /// Relative, `/`-separated.
    pub path: String,
    pub blob_id: Hash,
    pub sha256: Hash,
    pub size: u64,
    pub executable: bool,
}

/// One revision: the whole folder of a skill set, as its publisher sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    /// The publisher's signing key. The record log's author must equal it.
    pub author: Hash,
    /// Makes two otherwise equal revisions distinct records.
    pub nonce: [u8; 16],
    pub skill_set_id: [u8; 16],
    /// When it was sent, in Unix milliseconds by the publisher's clock. Author-asserted.
    pub sent_at: u64,
    /// The record ID of the revision it is based on; `None` for the first revision.
    pub parent: Option<Hash>,
    /// The record IDs of other tips this revision closes, strictly ascending.
    pub closes: Vec<Hash>,
    /// The name from `skillset.json`.
    pub name: String,
    pub summary: String,
    /// Strictly ascending by path bytes.
    pub files: Vec<RevisionFile>,
}

/// Why bytes are not a revision, or a revision cannot be written. Each limit has its own error,
/// so the page can say which one was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// The bytes end before the record does.
    Truncated,
    BadMagic,
    BadVersion,
    BadKind,
    /// Bytes follow the record.
    TrailingBytes,
    /// The parent flag is neither 0 nor 1.
    BadParentFlag,
    /// `sent_at` is above `i64::MAX`.
    SentAtInvalid,
    TooManyCloses,
    /// The closed tips are not strictly ascending, or one is the parent.
    ClosesInvalid,
    /// The name is empty, longer than 80 characters, or has a control character.
    NameInvalid,
    /// The summary is longer than 280 characters or has a control character.
    SummaryInvalid,
    NoFiles,
    TooManyFiles,
    /// A path is empty, too long, absolute, or has an empty, `.` or `..` component, a backslash,
    /// a control or invisible format character, a component equal to `.git` in any ASCII case,
    /// or a last component ending in the temporary-file suffix.
    PathInvalid,
    /// Two paths are equal once ASCII case is folded, one path is a folder of another file (`a`
    /// and `a/b`), or one folder is spelled in two ASCII cases (`x/A/y` and `x/a/z`).
    PathsCollide,
    /// The paths are not strictly ascending by bytes: unsorted or duplicated.
    PathsNotSorted,
    /// A file's flags byte has a bit other than bit 0 set.
    FileFlagsInvalid,
    FileTooLarge,
    TotalTooLarge,
    /// The canonical record is larger than [`MAX_CANONICAL_BYTES`].
    RecordTooLarge,
    /// One blob ID names two different contents.
    BlobConflict,
}

impl CodecError {
    /// A stable code for logs and dispositions.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Truncated => "truncated",
            Self::BadMagic => "bad_magic",
            Self::BadVersion => "bad_version",
            Self::BadKind => "bad_kind",
            Self::TrailingBytes => "trailing_bytes",
            Self::BadParentFlag => "bad_parent_flag",
            Self::SentAtInvalid => "sent_at_invalid",
            Self::TooManyCloses => "too_many_closes",
            Self::ClosesInvalid => "closes_invalid",
            Self::NameInvalid => "name_invalid",
            Self::SummaryInvalid => "summary_invalid",
            Self::NoFiles => "no_files",
            Self::TooManyFiles => "too_many_files",
            Self::PathInvalid => "path_invalid",
            Self::PathsNotSorted => "paths_not_sorted",
            Self::PathsCollide => "paths_collide",
            Self::FileFlagsInvalid => "file_flags_invalid",
            Self::FileTooLarge => "file_too_large",
            Self::TotalTooLarge => "total_too_large",
            Self::RecordTooLarge => "record_too_large",
            Self::BlobConflict => "blob_conflict",
        }
    }
}

/// Whether `c` is one of the invisible format characters that HFS+ ignores in file names:
/// U+200C to U+200F, U+202A to U+202E, U+206A to U+206F and U+FEFF. A name holding one could land
/// on another name there (`.g\u{200C}it` on `.git`). The ranges are written out, so the rule does
/// not depend on any Unicode table.
#[must_use]
pub const fn is_ignorable_format(c: char) -> bool {
    matches!(c, '\u{200C}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{206A}'..='\u{206F}' | '\u{FEFF}')
}

/// Whether `path` may name a file in a revision.
///
/// No component may be `.git` in any ASCII case: a revision never writes into a git folder,
/// where a file such as `.git/config` could run a command. No character may be a control
/// character (U+0000 to U+001F, U+007F to U+009F) or an invisible format character
/// ([`is_ignorable_format`]). The last component may not end in the temporary-file suffix that
/// writes use beside their target.
#[must_use]
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && !path
            .chars()
            .any(|c| c == '\\' || c.is_control() || is_ignorable_format(c))
        && path.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.eq_ignore_ascii_case(".git")
        })
        && !path.ends_with(TEMP_SUFFIX)
}

/// Two paths that cannot both be written on every supported file system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Collision<'a> {
    /// The later path.
    pub path: &'a str,
    /// The earlier path it collides with.
    pub other: &'a str,
}

/// The first path of `paths` that collides with an earlier one once each component is folded by
/// `fold`: the same file, a file whose path is a folder of another (`a` and `a/b`, in either
/// order), or one folder spelled two ways (`x/A/y` and `x/a/z`).
pub fn collision_by<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    fold: impl Fn(&str) -> String,
) -> Option<Collision<'a>> {
    let mut files: BTreeMap<String, &'a str> = BTreeMap::new();
    // Each folder, folded: its spelling and the path that brought it.
    let mut folders: BTreeMap<String, (&'a str, &'a str)> = BTreeMap::new();
    for path in paths {
        let mut folded = String::with_capacity(path.len());
        let mut start = 0;
        for (index, part) in path.split('/').enumerate() {
            if index > 0 {
                let spelling = &path[..start - 1];
                if let Some(other) = files.get(&folded) {
                    return Some(Collision { path, other });
                }
                match folders.get(&folded) {
                    Some((known, other)) if *known != spelling => {
                        return Some(Collision { path, other });
                    }
                    Some(_) => {}
                    None => {
                        folders.insert(folded.clone(), (spelling, path));
                    }
                }
                folded.push('/');
            }
            folded.push_str(&fold(part));
            start += part.len() + 1;
        }
        if let Some(other) = files.get(&folded) {
            return Some(Collision { path, other });
        }
        if let Some((_, other)) = folders.get(&folded) {
            return Some(Collision { path, other });
        }
        files.insert(folded, path);
    }
    None
}

/// The first collision of `paths` under the format's fold: ASCII `A` to `Z` become `a` to `z`,
/// and every other byte stays as it is. Whether a revision is valid never depends on Unicode
/// tables. A publisher also refuses wider collisions (see `sharing::publish`), as a local
/// refusal.
#[must_use]
pub fn colliding_path<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<Collision<'a>> {
    collision_by(paths, str::to_ascii_lowercase)
}

fn valid_text(text: &str, min: usize, max: usize) -> bool {
    let count = text.chars().count();
    (min..=max).contains(&count) && !text.chars().any(char::is_control)
}

impl Revision {
    /// Checks every rule `decode` checks, except the canonical size.
    ///
    /// # Errors
    ///
    /// Returns the first rule the revision breaks.
    pub fn validate(&self) -> Result<(), CodecError> {
        if self.sent_at > i64::MAX as u64 {
            return Err(CodecError::SentAtInvalid);
        }
        if self.closes.len() > MAX_CLOSES {
            return Err(CodecError::TooManyCloses);
        }
        if self.closes.windows(2).any(|pair| pair[0] >= pair[1])
            || self
                .parent
                .is_some_and(|parent| self.closes.contains(&parent))
        {
            return Err(CodecError::ClosesInvalid);
        }
        if !valid_text(&self.name, 1, MAX_NAME_CHARS) {
            return Err(CodecError::NameInvalid);
        }
        if !valid_text(&self.summary, 0, MAX_SUMMARY_CHARS) {
            return Err(CodecError::SummaryInvalid);
        }
        if self.files.is_empty() {
            return Err(CodecError::NoFiles);
        }
        if self.files.len() > MAX_FILES {
            return Err(CodecError::TooManyFiles);
        }
        let mut total = 0_u64;
        let mut blobs = BTreeMap::new();
        for (index, file) in self.files.iter().enumerate() {
            if !valid_path(&file.path) {
                return Err(CodecError::PathInvalid);
            }
            if index > 0 && self.files[index - 1].path.as_bytes() >= file.path.as_bytes() {
                return Err(CodecError::PathsNotSorted);
            }
            if file.size > MAX_FILE_BYTES {
                return Err(CodecError::FileTooLarge);
            }
            total += file.size;
            if total > MAX_TOTAL_BYTES {
                return Err(CodecError::TotalTooLarge);
            }
            if blobs
                .insert(file.blob_id, (file.sha256, file.size))
                .is_some_and(|known| known != (file.sha256, file.size))
            {
                return Err(CodecError::BlobConflict);
            }
        }
        if colliding_path(self.files.iter().map(|file| file.path.as_str())).is_some() {
            return Err(CodecError::PathsCollide);
        }
        Ok(())
    }

    /// The canonical bytes.
    ///
    /// # Errors
    ///
    /// Returns the first rule the revision breaks, or `RecordTooLarge`.
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        self.validate()?;
        let mut out = Vec::with_capacity(1024 + self.files.len() * 96);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.push(KIND_REVISION);
        out.extend_from_slice(&self.author);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.skill_set_id);
        out.extend_from_slice(&self.sent_at.to_be_bytes());
        match &self.parent {
            None => out.push(0),
            Some(parent) => {
                out.push(1);
                out.extend_from_slice(parent);
            }
        }
        // At most 16, checked above.
        out.push(self.closes.len() as u8);
        for close in &self.closes {
            out.extend_from_slice(close);
        }
        text(&mut out, &self.name);
        text(&mut out, &self.summary);
        // At most 1,000, checked above.
        out.extend_from_slice(&(self.files.len() as u16).to_be_bytes());
        for file in &self.files {
            // At most 255 bytes, checked above.
            out.push(file.path.len() as u8);
            out.extend_from_slice(file.path.as_bytes());
            out.extend_from_slice(&file.blob_id);
            out.extend_from_slice(&file.sha256);
            out.extend_from_slice(&file.size.to_be_bytes());
            out.push(if file.executable { FLAG_EXECUTABLE } else { 0 });
            if out.len() > MAX_CANONICAL_BYTES {
                return Err(CodecError::RecordTooLarge);
            }
        }
        if out.len() > MAX_CANONICAL_BYTES {
            return Err(CodecError::RecordTooLarge);
        }
        Ok(out)
    }

    /// Reads canonical bytes, accepting nothing `encode` would not write.
    ///
    /// # Errors
    ///
    /// Returns why the bytes are not a revision.
    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() > MAX_CANONICAL_BYTES {
            return Err(CodecError::RecordTooLarge);
        }
        let mut reader = Reader(bytes);
        if reader.take(5)? != MAGIC {
            return Err(CodecError::BadMagic);
        }
        if reader.byte()? != VERSION {
            return Err(CodecError::BadVersion);
        }
        if reader.byte()? != KIND_REVISION {
            return Err(CodecError::BadKind);
        }
        let author = reader.hash()?;
        let nonce = reader.array::<16>()?;
        let skill_set_id = reader.array::<16>()?;
        let sent_at = u64::from_be_bytes(reader.array::<8>()?);
        let parent = match reader.byte()? {
            0 => None,
            1 => Some(reader.hash()?),
            _ => return Err(CodecError::BadParentFlag),
        };
        let count = usize::from(reader.byte()?);
        if count > MAX_CLOSES {
            return Err(CodecError::TooManyCloses);
        }
        let closes = (0..count)
            .map(|_| reader.hash())
            .collect::<Result<Vec<_>, _>>()?;
        let name = reader.text(MAX_NAME_CHARS * 4).map_err(|error| {
            if error == CodecError::Truncated {
                error
            } else {
                CodecError::NameInvalid
            }
        })?;
        let summary = reader.text(MAX_SUMMARY_CHARS * 4).map_err(|error| {
            if error == CodecError::Truncated {
                error
            } else {
                CodecError::SummaryInvalid
            }
        })?;
        let count = usize::from(u16::from_be_bytes(reader.array::<2>()?));
        if count == 0 {
            return Err(CodecError::NoFiles);
        }
        if count > MAX_FILES {
            return Err(CodecError::TooManyFiles);
        }
        let mut files = Vec::with_capacity(count);
        for _ in 0..count {
            let length = usize::from(reader.byte()?);
            let path = std::str::from_utf8(reader.take(length)?)
                .map_err(|_| CodecError::PathInvalid)?
                .to_owned();
            let blob_id = reader.hash()?;
            let sha256 = reader.hash()?;
            let size = u64::from_be_bytes(reader.array::<8>()?);
            let executable = match reader.byte()? {
                0 => false,
                FLAG_EXECUTABLE => true,
                _ => return Err(CodecError::FileFlagsInvalid),
            };
            files.push(RevisionFile {
                path,
                blob_id,
                sha256,
                size,
                executable,
            });
        }
        if !reader.0.is_empty() {
            return Err(CodecError::TrailingBytes);
        }
        let revision = Self {
            author,
            nonce,
            skill_set_id,
            sent_at,
            parent,
            closes,
            name,
            summary,
            files,
        };
        revision.validate()?;
        // Every field has exactly one encoding, so this holds by construction; it stays as the
        // guard that keeps the two sides from drifting apart.
        if revision.encode()?.as_slice() != bytes {
            return Err(CodecError::TrailingBytes);
        }
        Ok(revision)
    }
}

fn text(out: &mut Vec<u8>, value: &str) {
    // Names and summaries are bounded far below u16::MAX bytes by `validate`.
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], CodecError> {
        if count > self.0.len() {
            return Err(CodecError::Truncated);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CodecError> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    fn hash(&mut self) -> Result<Hash, CodecError> {
        self.array::<32>()
    }

    /// A u16 byte length, at most `max`, then that many bytes of UTF-8.
    fn text(&mut self, max: usize) -> Result<String, CodecError> {
        let length = usize::from(u16::from_be_bytes(self.array::<2>()?));
        if length > max {
            return Err(CodecError::NameInvalid);
        }
        String::from_utf8(self.take(length)?.to_vec()).map_err(|_| CodecError::NameInvalid)
    }
}

/// Lowercase hexadecimal of 32 raw bytes, or `None` for anything else.
#[must_use]
pub fn parse_hash(text: &str) -> Option<Hash> {
    parse_hex::<32>(text)
}

/// `N` raw bytes from exactly `2 * N` lowercase hexadecimal characters.
#[must_use]
pub fn parse_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let mut out = [0; N];
    for (index, pair) in text.as_bytes().chunks(2).enumerate() {
        out[index] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}
