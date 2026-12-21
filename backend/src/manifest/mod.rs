//! A skill set's own description of itself: `skillset.json`, `README.md`, and the skills under
//! `skills/<name>/SKILL.md` (ADR 0059).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use serde_json::Value;

use crate::folder::ignore::{self, MAX_PATTERNS};

/// The manifest's file name, at the folder root.
pub const MANIFEST: &str = "skillset.json";
/// The README's file name, at the folder root.
pub const README: &str = "README.md";
/// The longest a skill set name may be, in characters.
pub const MAX_NAME_CHARS: usize = 80;
/// The longest a skill set description may be, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 1000;
/// The largest manifest read, in bytes.
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// The most README bytes returned to the page.
pub const MAX_README_BYTES: usize = 256 * 1024;
/// The largest `SKILL.md` read for its front matter, in bytes.
pub const MAX_SKILL_BYTES: u64 = 256 * 1024;
/// The longest skill name and description kept, in characters.
pub const MAX_SKILL_NAME_CHARS: usize = 200;
pub const MAX_SKILL_DESCRIPTION_CHARS: usize = 2000;

/// A valid `skillset.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub description: Option<String>,
    pub ignore: Vec<String>,
}

/// Why a folder is not a valid skill set. Each has a stable code the UI explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    ManifestMissing,
    ManifestUnreadable,
    ManifestTooLarge,
    ManifestNotJson,
    ManifestNotObject,
    NameMissing,
    NameInvalid,
    DescriptionInvalid,
    IgnoreInvalid,
    ReadmeMissing,
}

impl Problem {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ManifestMissing => "manifest_missing",
            Self::ManifestUnreadable => "manifest_unreadable",
            Self::ManifestTooLarge => "manifest_too_large",
            Self::ManifestNotJson => "manifest_not_json",
            Self::ManifestNotObject => "manifest_not_object",
            Self::NameMissing => "name_missing",
            Self::NameInvalid => "name_invalid",
            Self::DescriptionInvalid => "description_invalid",
            Self::IgnoreInvalid => "ignore_invalid",
            Self::ReadmeMissing => "readme_missing",
        }
    }

    /// Every code, for the contract's enum.
    pub const ALL: [Self; 10] = [
        Self::ManifestMissing,
        Self::ManifestUnreadable,
        Self::ManifestTooLarge,
        Self::ManifestNotJson,
        Self::ManifestNotObject,
        Self::NameMissing,
        Self::NameInvalid,
        Self::DescriptionInvalid,
        Self::IgnoreInvalid,
        Self::ReadmeMissing,
    ];
}

/// Validates the bytes of a `skillset.json`. Fields other than `name`, `description` and
/// `ignore` are allowed and ignored, so a later version can add some.
///
/// # Errors
///
/// Returns every problem found, sorted.
pub fn parse(bytes: &[u8]) -> Result<Manifest, Vec<Problem>> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Err(vec![Problem::ManifestNotJson]);
    };
    let Value::Object(object) = value else {
        return Err(vec![Problem::ManifestNotObject]);
    };
    let mut problems = Vec::new();
    let name = match object.get("name") {
        None | Some(Value::Null) => {
            problems.push(Problem::NameMissing);
            None
        }
        Some(Value::String(name)) => {
            let name = name.trim();
            let chars = name.chars().count();
            if name.is_empty() {
                problems.push(Problem::NameMissing);
                None
            } else if chars > MAX_NAME_CHARS || name.chars().any(char::is_control) {
                problems.push(Problem::NameInvalid);
                None
            } else {
                Some(name.to_owned())
            }
        }
        Some(_) => {
            problems.push(Problem::NameInvalid);
            None
        }
    };
    let description = match object.get("description") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.chars().count() <= MAX_DESCRIPTION_CHARS => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
        Some(_) => {
            problems.push(Problem::DescriptionInvalid);
            None
        }
    };
    let ignore = match object.get("ignore") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) if items.len() <= MAX_PATTERNS => {
            let patterns: Option<Vec<String>> = items
                .iter()
                .map(|item| {
                    item.as_str()
                        .filter(|pattern| ignore::check_pattern(pattern).is_ok())
                        .map(str::to_owned)
                })
                .collect();
            patterns.unwrap_or_else(|| {
                problems.push(Problem::IgnoreInvalid);
                Vec::new()
            })
        }
        Some(_) => {
            problems.push(Problem::IgnoreInvalid);
            Vec::new()
        }
    };
    match name {
        Some(name) if problems.is_empty() => Ok(Manifest {
            name,
            description,
            ignore,
        }),
        _ => {
            problems.sort();
            Err(problems)
        }
    }
}

/// Reads and validates the manifest and the README of the folder at `root`. Neither may be a
/// symbolic link.
///
/// # Errors
///
/// Returns every problem found, sorted.
pub fn read(root: &Path) -> Result<Manifest, Vec<Problem>> {
    let mut problems = Vec::new();
    let path = root.join(MANIFEST);
    let manifest = match read_regular(&path, MAX_MANIFEST_BYTES) {
        Ok(Some(bytes)) => match parse(&bytes) {
            Ok(manifest) => Some(manifest),
            Err(found) => {
                problems.extend(found);
                None
            }
        },
        Ok(None) => {
            // A regular file that cannot be read is reported as such, not as missing.
            problems.push(if is_regular_file(&path) {
                Problem::ManifestUnreadable
            } else {
                Problem::ManifestMissing
            });
            None
        }
        Err(Oversize) => {
            problems.push(Problem::ManifestTooLarge);
            None
        }
    };
    if !is_regular_file(&root.join(README)) {
        problems.push(Problem::ReadmeMissing);
    }
    match manifest {
        Some(manifest) if problems.is_empty() => Ok(manifest),
        _ => {
            problems.sort();
            problems.dedup();
            Err(problems)
        }
    }
}

/// The files Cloudless writes into a folder that has no `skillset.json`: the manifest, and a
/// short README for a folder that has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The validated manifest the bytes describe.
    pub manifest: Manifest,
    /// Pretty-printed JSON ending in a newline: `name`, then `description` when there is one.
    pub manifest_bytes: Vec<u8>,
    /// `# <name>`, then the description when there is one.
    pub readme: String,
}

/// The manifest and README Cloudless would write for `name` and `description`, checked by the
/// same rules [`parse`] applies to a `skillset.json`. Blank text is trimmed; a blank description
/// is left out.
///
/// # Errors
///
/// Returns every problem found, sorted: `name_missing`, `name_invalid` or `description_invalid`.
pub fn draft(name: &str, description: Option<&str>) -> Result<Draft, Vec<Problem>> {
    #[derive(serde::Serialize)]
    struct Written<'a> {
        name: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<&'a str>,
    }
    let given = serde_json::json!({ "name": name, "description": description });
    let checked = parse(given.to_string().as_bytes())?;
    let written = Written {
        name: &checked.name,
        description: checked.description.as_deref(),
    };
    let mut manifest_bytes =
        serde_json::to_vec_pretty(&written).map_err(|_| vec![Problem::NameInvalid])?;
    manifest_bytes.push(b'\n');
    let manifest = parse(&manifest_bytes)?;
    let readme = match &manifest.description {
        Some(description) => format!("# {}\n\n{description}\n", manifest.name),
        None => format!("# {}\n", manifest.name),
    };
    Ok(Draft {
        manifest,
        manifest_bytes,
        readme,
    })
}

/// The name to offer for a folder that has no `skillset.json`: the README's first `# ` heading,
/// or else the folder's name, as one line of at most [`MAX_NAME_CHARS`] characters.
#[must_use]
pub fn suggested_name(root: &Path) -> String {
    let heading = readme(root).and_then(|(text, _)| first_heading(&text));
    let folder = root
        .file_name()
        .map(|name| one_line(&name.to_string_lossy()))
        .filter(|name| !name.is_empty());
    heading.or(folder).unwrap_or_else(|| "My skills".to_owned())
}

/// The text of the first level-one ATX heading (`# Title`) outside fenced code.
fn first_heading(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            continue;
        }
        if line.len() - trimmed.len() > 3 {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("# ") else {
            continue;
        };
        let title = one_line(rest.trim().trim_end_matches('#'));
        if !title.is_empty() {
            return Some(title);
        }
    }
    None
}

/// `text` without control characters, trimmed, cut to [`MAX_NAME_CHARS`] characters.
fn one_line(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    clean
        .trim()
        .chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Whether nothing at all, not even a link or a folder, is at `path`.
#[must_use]
pub fn is_absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// The compiled ignore rules for a manifest, or the defaults when there is none.
#[must_use]
pub fn ignore_rules(manifest: Option<&Manifest>) -> ignore::Ignore {
    manifest
        .and_then(|manifest| ignore::Ignore::new(&manifest.ignore).ok())
        .unwrap_or_else(ignore::Ignore::defaults)
}

/// A file too large to read.
struct Oversize;

/// The bytes of a regular file of at most `limit` bytes; `None` when there is no regular file
/// (missing, a link, a folder) or it cannot be read.
fn read_regular(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, Oversize> {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return Ok(None);
    };
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > limit {
        return Err(Oversize);
    }
    Ok(read_bounded(path, limit).ok().map(|(bytes, _)| bytes))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Reads at most `limit` bytes of `path`, and whether there were more.
fn read_bounded(path: &Path, limit: u64) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() as u64 > limit;
    bytes.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok((bytes, truncated))
}

/// The README as text, at most [`MAX_README_BYTES`], and whether it was cut. `None` when there is
/// no readable regular `README.md`.
#[must_use]
pub fn readme(root: &Path) -> Option<(String, bool)> {
    let path = root.join(README);
    if !is_regular_file(&path) {
        return None;
    }
    let (bytes, truncated) = read_bounded(&path, MAX_README_BYTES as u64).ok()?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated {
        // A cut can split a character; drop the replacement it leaves.
        while text.ends_with('\u{FFFD}') {
            text.pop();
        }
    }
    Some((text, truncated))
}

/// One skill: a folder `skills/<folder>/` holding a `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// The skill's folder relative to the root, such as `skills/plan`.
    pub path: String,
    /// The front matter `name`, or the folder name when there is none.
    pub name: String,
    pub description: Option<String>,
    /// Why the front matter is not complete: `front_matter_missing`, `name_missing`,
    /// `description_missing` or `unreadable`.
    pub problem: Option<&'static str>,
}

/// The skill file's name.
pub const SKILL_FILE: &str = "SKILL.md";

/// The skill folder `skills/<name>/` that `path` is the `SKILL.md` of, or `None`.
fn skill_folder(path: &str) -> Option<String> {
    let folder = path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")?;
    (!folder.is_empty() && !folder.contains('/')).then(|| format!("skills/{folder}/"))
}

/// The skill folders among `files`: each `skills/<name>/` that holds a `SKILL.md`.
fn skill_folders(files: &[&str]) -> Vec<String> {
    files.iter().filter_map(|path| skill_folder(path)).collect()
}

/// Whether `path` lies in a subfolder of one of `skills`, such as a skill's template.
fn inside_a_skill(path: &str, skills: &[String]) -> bool {
    skills.iter().any(|folder| {
        path.strip_prefix(folder.as_str())
            .is_some_and(|rest| rest.contains('/'))
    })
}

/// How many `SKILL.md` files among `files` (paths relative to the root, ignored paths already
/// left out) Skill Sets does not read as skills: those outside `skills/<name>/SKILL.md`, such as
/// `<name>/SKILL.md` at the top level. A `SKILL.md` deeper inside a skill's own folder is that
/// skill's file, such as a template, and is not counted.
#[must_use]
pub fn outside_skills<'a>(files: impl IntoIterator<Item = &'a str>) -> usize {
    let found: Vec<&str> = files
        .into_iter()
        .filter(|path| *path == SKILL_FILE || path.ends_with("/SKILL.md"))
        .collect();
    let skills = skill_folders(&found);
    found
        .iter()
        .filter(|path| skill_folder(path).is_none())
        .filter(|path| {
            !skills
                .iter()
                .any(|folder| path.starts_with(folder.as_str()))
        })
        .count()
}

/// How many files among `files` are named `SKILL.md` in another case, such as `skill.md` or
/// `Skill.md`, in the layout or outside it. Skill Sets does not read them, because harnesses
/// expect `SKILL.md`; the page and the Ports' `skillset.list` (`problem: "skill_md_case"`) ask for
/// a rename instead. A file in a subfolder of a skill, such as a template, is not counted.
#[must_use]
pub fn misnamed_skills<'a>(files: impl IntoIterator<Item = &'a str>) -> usize {
    let files: Vec<&str> = files.into_iter().collect();
    let skills = skill_folders(&files);
    files
        .iter()
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            name != SKILL_FILE && name.eq_ignore_ascii_case(SKILL_FILE)
        })
        .filter(|path| !inside_a_skill(path, &skills))
        .count()
}

/// The skills among `files` (paths relative to `root`), read from their `SKILL.md`, by path.
#[must_use]
pub fn skills<'a>(root: &Path, files: impl IntoIterator<Item = &'a str>) -> Vec<Skill> {
    let mut skills: Vec<Skill> = files
        .into_iter()
        .filter_map(|path| {
            let folder = path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")?;
            (!folder.is_empty() && !folder.contains('/')).then_some((path, folder))
        })
        .map(|(path, folder)| {
            let skill_path = format!("skills/{folder}");
            let text = match read_regular(&root.join(path), MAX_SKILL_BYTES) {
                Ok(Some(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
                _ => {
                    return Skill {
                        path: skill_path,
                        name: folder.to_owned(),
                        description: None,
                        problem: Some("unreadable"),
                    };
                }
            };
            skill_from(skill_path, folder, &text)
        })
        .collect();
    skills.sort_by(|a, b| a.path.cmp(&b.path));
    skills
}

fn skill_from(path: String, folder: &str, text: &str) -> Skill {
    let Some(fields) = front_matter(text) else {
        return Skill {
            path,
            name: folder.to_owned(),
            description: None,
            problem: Some("front_matter_missing"),
        };
    };
    let clip = |value: Option<String>, max: usize| {
        value
            .map(|text| text.trim().chars().take(max).collect::<String>())
            .filter(|text| !text.is_empty())
    };
    let name = clip(fields.name, MAX_SKILL_NAME_CHARS);
    let description = clip(fields.description, MAX_SKILL_DESCRIPTION_CHARS);
    let problem = if name.is_none() {
        Some("name_missing")
    } else if description.is_none() {
        Some("description_missing")
    } else {
        None
    };
    Skill {
        path,
        name: name.unwrap_or_else(|| folder.to_owned()),
        description,
        problem,
    }
}

/// The `name` and `description` of a YAML front matter block.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FrontMatter {
    pub name: Option<String>,
    pub description: Option<String>,
}

/// Parses the front matter at the start of `text`: a `---` line, `key: value` lines, and a
/// closing `---` (or `...`) line. Only `name` and `description` are read. Values may be plain,
/// single- or double-quoted, plain over several indented lines, or `|` / `>` block scalars.
/// Other keys, with their indented lines, are skipped. `None` when there is no closed block.
#[must_use]
pub fn front_matter(text: &str) -> Option<FrontMatter> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut body = Vec::new();
    let mut closed = false;
    for line in lines {
        let trimmed = line.trim_end();
        if trimmed == "---" || trimmed == "..." {
            closed = true;
            break;
        }
        body.push(line);
    }
    if !closed {
        return None;
    }
    let mut fields = FrontMatter::default();
    let mut index = 0;
    while index < body.len() {
        let line = body[index];
        index += 1;
        if line.starts_with([' ', '\t']) || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        // The lines that belong to this key: indented, or blank before more indented lines.
        let start = index;
        while index < body.len()
            && (body[index].starts_with([' ', '\t']) || body[index].trim().is_empty())
        {
            index += 1;
        }
        let continuation = &body[start..index];
        let slot = match key {
            "name" => &mut fields.name,
            "description" => &mut fields.description,
            _ => continue,
        };
        *slot = scalar(rest.trim(), continuation);
    }
    Some(fields)
}

/// One YAML scalar: `first` is the text after the colon, `more` the lines that follow it.
fn scalar(first: &str, more: &[&str]) -> Option<String> {
    let first = strip_comment(first);
    if first.starts_with(['|', '>']) {
        let lines: Vec<&str> = more.iter().map(|line| line.trim()).collect();
        let text = if first.starts_with('|') {
            lines.join("\n")
        } else {
            fold(&lines)
        };
        return Some(text.trim().to_owned());
    }
    if let Some(quoted) = first.strip_prefix('"') {
        let mut joined = quoted.to_owned();
        for line in more {
            joined.push(' ');
            joined.push_str(line.trim());
        }
        return Some(unescape_double(&joined));
    }
    if let Some(quoted) = first.strip_prefix('\'') {
        let mut joined = quoted.to_owned();
        for line in more {
            joined.push(' ');
            joined.push_str(line.trim());
        }
        let end = single_quote_end(&joined).unwrap_or(joined.len());
        return Some(joined[..end].replace("''", "'"));
    }
    let mut lines: Vec<&str> = vec![first];
    lines.extend(more.iter().map(|line| strip_comment(line.trim())));
    let text = fold(&lines).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// YAML folding: lines join with a space, and a blank line becomes a line break.
fn fold(lines: &[&str]) -> String {
    let mut text = String::new();
    let mut pending_break = false;
    for line in lines {
        if line.is_empty() {
            pending_break = true;
            continue;
        }
        if !text.is_empty() {
            text.push(if pending_break { '\n' } else { ' ' });
        }
        text.push_str(line);
        pending_break = false;
    }
    text
}

/// Drops a ` #` comment from a plain value.
fn strip_comment(value: &str) -> &str {
    if value.starts_with(['"', '\'']) {
        return value;
    }
    value.find(" #").map_or(value, |at| value[..at].trim_end())
}

fn single_quote_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\'' {
            if bytes.get(index + 1) == Some(&b'\'') {
                index += 2;
                continue;
            }
            return Some(index);
        }
        index += 1;
    }
    None
}

fn unescape_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests;
