//! This Installation's local state, in one SQLite database in the Package Data Directory.
//!
//! The database holds what only this Installation knows: which skill sets it has, which folder
//! each one is mapped to, the index of each mapped folder's files (path, hash, size, executable
//! flag, possible secrets), and its own settings. The files of a skill set stay in its folder;
//! their contents are never copied here.

mod applying;
pub mod migration;
mod sharing;
mod skill_sets;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use serde::Serialize;

pub use applying::ApplyRow;
pub use migration::{LATEST_SCHEMA_VERSION, MigrationError};
pub use sharing::{Capture, CapturedFile, Delivered, Intent, JoinRow, SealedInput};
pub use skill_sets::{IndexedFile, MappingError, MappingRow, ScanRecord, SkillSetRow};

/// The database's file name inside the Package Data Directory.
pub const DATABASE_NAME: &str = "skillsets.sqlite3";

/// How long a statement waits for another connection's lock before it fails.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Why the store could not do what it was asked.
#[derive(Debug)]
pub enum StoreError {
    Storage(rusqlite::Error),
    /// The database was written by a newer version of this Package.
    UnsupportedSchema(i64),
    /// The write contradicts what is stored: a record delivered twice with different bytes, a
    /// second pending publication, or a folder reserved twice.
    Conflict,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(cause) => write!(f, "{cause}"),
            Self::UnsupportedSchema(version) => write!(f, "unsupported schema version {version}"),
            Self::Conflict => write!(f, "conflicting write"),
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(cause: rusqlite::Error) -> Self {
        Self::Storage(cause)
    }
}

impl From<MigrationError> for StoreError {
    fn from(cause: MigrationError) -> Self {
        match cause {
            MigrationError::Storage(cause) => Self::Storage(cause),
            MigrationError::UnsupportedSchema(version) => Self::UnsupportedSchema(version),
        }
    }
}

/// One skill set as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSetSummary {
    pub id: String,
    pub name: String,
    /// The folder it is mapped to on this Installation, or `None` when it is not mapped here.
    pub folder: Option<String>,
    /// In-app Agent can use this skill set.
    pub agent_enabled: bool,
    /// What the latest scan found wrong with the folder, if anything.
    pub problem: Option<String>,
    /// `private`, `shared`, or `available` (shared by someone, not on this Installation yet).
    pub sharing: &'static str,
    /// The number of the latest revision, for a shared skill set.
    pub revision: Option<u64>,
    /// A join is downloading it into a folder.
    pub joining: bool,
    /// What waits for the latest revision of a shared skill set mapped here: `held`,
    /// `needs_ack`, `applying` or `failed`. `None` in step.
    pub incoming: Option<&'static str>,
    /// The mapped folder differs from the revision it is based on.
    pub edited: bool,
    /// The shared history has more than one tip.
    pub split: bool,
    /// How many `SKILL.md` files the mapped folder holds outside `skills/<name>/SKILL.md`, which
    /// Skill Sets does not read. Not part of the UI list.
    #[serde(skip)]
    pub outside_skills: u64,
    /// How many files the mapped folder holds named `SKILL.md` in another case, such as
    /// `skill.md`, which Skill Sets does not read. Not part of the UI list.
    #[serde(skip)]
    pub misnamed_skills: u64,
}

/// The open database.
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens the database in `directory`, creating it when it does not exist, and brings its
    /// schema to the latest version.
    ///
    /// # Errors
    ///
    /// Returns `UnsupportedSchema` for a database written by a newer version of this Package, and
    /// `Storage` when SQLite fails.
    pub fn open(directory: &Path) -> Result<Self, StoreError> {
        let mut connection = Connection::open(directory.join(DATABASE_NAME))?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        migration::apply(&mut connection)?;
        Ok(Self { connection })
    }

    /// Every skill set this Installation knows, by name, then ID.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn list(&self) -> Result<Vec<SkillSetSummary>, StoreError> {
        let counts = self.skill_file_counts()?;
        let mut statement = self.connection.prepare(
            "SELECT s.id, s.name, m.folder, s.agent_enabled, m.problem
               FROM skill_sets s LEFT JOIN mappings m ON m.skill_set_id = s.id
              ORDER BY s.name COLLATE NOCASE, s.id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SkillSetSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                folder: row.get(2)?,
                agent_enabled: row.get(3)?,
                problem: row.get(4)?,
                sharing: "private",
                revision: None,
                joining: false,
                incoming: None,
                edited: false,
                split: false,
                outside_skills: 0,
                misnamed_skills: 0,
            })
        })?;
        let mut list: Vec<SkillSetSummary> = rows.collect::<Result<_, _>>()?;
        for summary in &mut list {
            let (outside, misnamed) = counts.get(&summary.id).copied().unwrap_or((0, 0));
            summary.outside_skills = outside;
            summary.misnamed_skills = misnamed;
        }
        Ok(list)
    }

    /// For each mapped skill set with any, how many `SKILL.md` files of its file index lie
    /// outside `skills/<name>/SKILL.md`, and how many are named `SKILL.md` in another case, such
    /// as `skill.md`. SQLite's `LIKE` ignores ASCII case, so the query finds both; the counting
    /// rules in `manifest` tell them apart. Reads only the indexed paths, so ignored paths and
    /// `.git` are never counted.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    fn skill_file_counts(&self) -> Result<HashMap<String, (u64, u64)>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT skill_set_id, path FROM files WHERE path LIKE '%skill.md'
              ORDER BY skill_set_id, path",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut paths: HashMap<String, Vec<String>> = HashMap::new();
        for row in rows {
            let (id, path) = row?;
            paths.entry(id).or_default().push(path);
        }
        let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
        Ok(paths
            .into_iter()
            .filter_map(|(id, paths)| {
                let outside = crate::manifest::outside_skills(paths.iter().map(String::as_str));
                let misnamed = crate::manifest::misnamed_skills(paths.iter().map(String::as_str));
                (outside > 0 || misnamed > 0).then(|| (id, (count(outside), count(misnamed))))
            })
            .collect())
    }
}
