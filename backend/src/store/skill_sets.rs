//! Private skill sets: their rows, their mappings, and the file index of each mapped folder.

use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};

use super::{Store, StoreError};
use crate::folder::FileHash;
use crate::secrets::Finding;

/// One file of a mapped folder as the latest scan found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    pub path: String,
    pub sha256: FileHash,
    pub size: u64,
    pub executable: bool,
    pub secrets: Vec<Finding>,
}

/// What one scan found, ready to record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanRecord {
    /// `folder_missing`, `manifest_invalid` or `unreadable`, or `None` when the folder is usable.
    pub problem: Option<&'static str>,
    /// The name and description from a valid manifest. `None` keeps the stored ones: there is no
    /// local rename, and a broken manifest does not blank the name.
    pub identity: Option<(String, Option<String>)>,
    pub manifest_problems: Vec<String>,
    pub manifest_ignore: Vec<String>,
    /// `None` keeps the stored index, for a folder that cannot be read now.
    pub files: Option<Vec<IndexedFile>>,
    pub symlinks: Vec<String>,
    pub unreadable: Vec<String>,
    pub ignored: u64,
    pub truncated: bool,
}

/// A mapping and its latest scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingRow {
    pub folder: String,
    pub problem: Option<String>,
    pub manifest_problems: Vec<String>,
    pub manifest_ignore: Vec<String>,
    pub symlinks: Vec<String>,
    pub unreadable: Vec<String>,
    pub ignored: u64,
    pub truncated: bool,
}

/// One skill set on this Installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSetRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub agent_enabled: bool,
    pub last_folder: Option<String>,
    pub mapping: Option<MappingRow>,
}

/// Why a mapping change was refused.
#[derive(Debug)]
pub enum MappingError {
    NotFound,
    AlreadyMapped,
    NotMapped,
    /// Another skill set is mapped to this folder.
    FolderTaken,
    Store(StoreError),
}

impl From<rusqlite::Error> for MappingError {
    fn from(cause: rusqlite::Error) -> Self {
        Self::Store(StoreError::Storage(cause))
    }
}

fn json_list(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned())
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(cause, _) if cause.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

const ROW_COLUMNS: &str = "s.id, s.name, s.description, s.agent_enabled, s.last_folder,
     m.folder, m.problem, m.manifest_problems, m.manifest_ignore, m.symlinks, m.unreadable,
     m.ignored, m.truncated";

fn skill_set_row(row: &Row<'_>) -> rusqlite::Result<SkillSetRow> {
    let folder: Option<String> = row.get(5)?;
    let mapping = match folder {
        None => None,
        Some(folder) => Some(MappingRow {
            folder,
            problem: row.get(6)?,
            manifest_problems: json_list(&row.get::<_, String>(7)?),
            manifest_ignore: json_list(&row.get::<_, String>(8)?),
            symlinks: json_list(&row.get::<_, String>(9)?),
            unreadable: json_list(&row.get::<_, String>(10)?),
            ignored: u64::try_from(row.get::<_, i64>(11)?).unwrap_or(0),
            truncated: row.get(12)?,
        }),
    };
    Ok(SkillSetRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        agent_enabled: row.get(3)?,
        last_folder: row.get(4)?,
        mapping,
    })
}

impl Store {
    /// One skill set, or `None` when this Installation does not know it.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn skill_set(&self, id: &str) -> Result<Option<SkillSetRow>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "SELECT {ROW_COLUMNS} FROM skill_sets s
                       LEFT JOIN mappings m ON m.skill_set_id = s.id WHERE s.id = ?1"
                ),
                params![id],
                skill_set_row,
            )
            .optional()?)
    }

    /// Every mapped skill set and its folder, by ID.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn mapped_folders(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT skill_set_id, folder FROM mappings ORDER BY skill_set_id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The file index of a mapped skill set, by path. Empty when it is not mapped.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn files(&self, id: &str) -> Result<Vec<IndexedFile>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT path, sha256, size, executable, secrets FROM files
              WHERE skill_set_id = ?1 ORDER BY path",
        )?;
        let rows = statement.query_map(params![id], |row| {
            let sha: Vec<u8> = row.get(1)?;
            let secrets: String = row.get(4)?;
            Ok(IndexedFile {
                path: row.get(0)?,
                sha256: sha.try_into().unwrap_or([0; 32]),
                size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                executable: row.get(3)?,
                secrets: serde_json::from_str(&secrets).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Creates a private skill set mapped to `folder`, with the Agent switch on.
    ///
    /// # Errors
    ///
    /// Returns `FolderTaken` when another skill set is mapped to `folder`.
    pub fn create(
        &mut self,
        id: &str,
        folder: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<(), MappingError> {
        let now = now_ms();
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO skill_sets (id, name, created_at, description, agent_enabled, last_folder)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            params![id, name, now, description, folder],
        )?;
        insert_mapping(&transaction, id, folder, now)?;
        transaction.commit()?;
        Ok(())
    }

    /// Maps an unmapped skill set to `folder`.
    ///
    /// # Errors
    ///
    /// Returns `NotFound`, `AlreadyMapped`, or `FolderTaken`.
    pub fn map(&mut self, id: &str, folder: &str) -> Result<(), MappingError> {
        let now = now_ms();
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mapped: Option<bool> = transaction
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM mappings WHERE skill_set_id = s.id) FROM skill_sets s WHERE s.id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        match mapped {
            None => return Err(MappingError::NotFound),
            Some(true) => return Err(MappingError::AlreadyMapped),
            Some(false) => {}
        }
        insert_mapping(&transaction, id, folder, now)?;
        transaction.execute(
            "UPDATE skill_sets SET last_folder = ?2 WHERE id = ?1",
            params![id, folder],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Removes the mapping of a skill set and returns the folder it was mapped to. The folder and
    /// its files are left alone.
    ///
    /// # Errors
    ///
    /// Returns `NotFound` or `NotMapped`.
    pub fn unmap(&mut self, id: &str) -> Result<String, MappingError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: Option<Option<String>> = transaction
            .query_row(
                "SELECT m.folder FROM skill_sets s LEFT JOIN mappings m ON m.skill_set_id = s.id WHERE s.id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        let folder = match found {
            None => return Err(MappingError::NotFound),
            Some(None) => return Err(MappingError::NotMapped),
            Some(Some(folder)) => folder,
        };
        transaction.execute("DELETE FROM mappings WHERE skill_set_id = ?1", params![id])?;
        transaction.execute(
            "UPDATE skill_sets SET last_folder = ?2 WHERE id = ?1",
            params![id, folder],
        )?;
        transaction.commit()?;
        Ok(folder)
    }

    /// Turns the in-app Agent switch of a skill set on or off. `false` when there is no such
    /// skill set.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn set_agent_enabled(&self, id: &str, enabled: bool) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE skill_sets SET agent_enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        Ok(changed == 1)
    }

    /// Records a scan of a mapped skill set. Returns whether anything the page shows changed;
    /// nothing is written when nothing did. A skill set that is no longer mapped is left alone.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn record_scan(&mut self, id: &str, scan: &ScanRecord) -> Result<bool, StoreError> {
        let Some(current) = self.skill_set(id)? else {
            return Ok(false);
        };
        let Some(mapping) = &current.mapping else {
            return Ok(false);
        };
        let identity_changed = scan.identity.as_ref().is_some_and(|(name, description)| {
            *name != current.name || *description != current.description
        });
        let next = MappingRow {
            folder: mapping.folder.clone(),
            problem: scan.problem.map(str::to_owned),
            manifest_problems: scan.manifest_problems.clone(),
            manifest_ignore: scan.manifest_ignore.clone(),
            symlinks: scan.symlinks.clone(),
            unreadable: scan.unreadable.clone(),
            ignored: scan.ignored,
            truncated: scan.truncated,
        };
        let mapping_changed = next != *mapping;
        let files_changed = match &scan.files {
            None => false,
            Some(files) => *files != self.files(id)?,
        };
        if !(identity_changed || mapping_changed || files_changed) {
            return Ok(false);
        }

        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((name, description)) = scan.identity.as_ref().filter(|_| identity_changed) {
            transaction.execute(
                "UPDATE skill_sets SET name = ?2, description = ?3 WHERE id = ?1",
                params![id, name, description],
            )?;
        }
        if mapping_changed {
            transaction.execute(
                "UPDATE mappings SET problem = ?2, manifest_problems = ?3, manifest_ignore = ?4,
                        symlinks = ?5, unreadable = ?6, ignored = ?7, truncated = ?8
                  WHERE skill_set_id = ?1",
                params![
                    id,
                    next.problem,
                    to_json(&next.manifest_problems),
                    to_json(&next.manifest_ignore),
                    to_json(&next.symlinks),
                    to_json(&next.unreadable),
                    i64::try_from(next.ignored).unwrap_or(i64::MAX),
                    next.truncated,
                ],
            )?;
        }
        if let Some(files) = scan.files.as_ref().filter(|_| files_changed) {
            transaction.execute("DELETE FROM files WHERE skill_set_id = ?1", params![id])?;
            let mut insert = transaction.prepare(
                "INSERT INTO files (skill_set_id, path, sha256, size, executable, secrets)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for file in files {
                insert.execute(params![
                    id,
                    file.path,
                    file.sha256.as_slice(),
                    i64::try_from(file.size).unwrap_or(i64::MAX),
                    file.executable,
                    to_json(&file.secrets),
                ])?;
            }
            drop(insert);
        }
        transaction.commit()?;
        Ok(true)
    }
}

fn insert_mapping(
    transaction: &rusqlite::Transaction<'_>,
    id: &str,
    folder: &str,
    now: i64,
) -> Result<(), MappingError> {
    transaction
        .execute(
            "INSERT INTO mappings (skill_set_id, folder, mapped_at) VALUES (?1, ?2, ?3)",
            params![id, folder, now],
        )
        .map_err(|error| {
            if is_unique_violation(&error) {
                MappingError::FolderTaken
            } else {
                MappingError::Store(StoreError::Storage(error))
            }
        })?;
    Ok(())
}
