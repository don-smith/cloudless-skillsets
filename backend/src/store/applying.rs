//! Applying incoming revisions: acknowledgements, the apply of each skill set, and the
//! revisions whose files are released.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{Store, StoreError};
use crate::apply::executor::Op;

/// The apply of one skill set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyRow {
    pub skill_set_id: String,
    pub folder: String,
    pub revision_id: String,
    /// `apply` or `overwrite`.
    pub kind: String,
    /// `fetching`, `writing` or `failed`.
    pub state: String,
    /// The intended result, once known.
    pub ops: Option<Vec<Op>>,
    pub present: u64,
    pub total: u64,
    pub error_code: Option<String>,
    pub error_path: Option<String>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

const APPLY_COLUMNS: &str = "skill_set_id, folder, revision_id, kind, state, ops, present, total,
     error_code, error_path";

fn apply_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApplyRow> {
    let ops: Option<String> = row.get(5)?;
    Ok(ApplyRow {
        skill_set_id: row.get(0)?,
        folder: row.get(1)?,
        revision_id: row.get(2)?,
        kind: row.get(3)?,
        state: row.get(4)?,
        // A plan this build wrote always reads back; anything else counts as none.
        ops: ops.and_then(|text| serde_json::from_str(&text).ok()),
        present: u64::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
        total: u64::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
        error_code: row.get(8)?,
        error_path: row.get(9)?,
    })
}

fn ops_text(ops: &[Op]) -> Result<String, StoreError> {
    serde_json::to_string(ops).map_err(|_| StoreError::Conflict)
}

impl Store {
    // ----- acknowledgements -----

    /// Records that this Installation's Person acknowledged a revision of a skill set.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn acknowledge(&self, skill_set_id: &str, revision_id: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO acknowledgements (skill_set_id, revision_id, acknowledged_at)
             VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![skill_set_id, revision_id, now_ms()],
        )?;
        Ok(())
    }

    /// Whether a revision of a skill set was acknowledged here.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn acknowledged(&self, skill_set_id: &str, revision_id: &str) -> Result<bool, StoreError> {
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM acknowledgements WHERE skill_set_id = ?1 AND revision_id = ?2",
                params![skill_set_id, revision_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    // ----- applies -----

    /// The apply of a skill set, if any.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn apply_of(&self, skill_set_id: &str) -> Result<Option<ApplyRow>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {APPLY_COLUMNS} FROM applies WHERE skill_set_id = ?1"),
                params![skill_set_id],
                apply_row,
            )
            .optional()?)
    }

    /// Every apply.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn applies(&self) -> Result<Vec<ApplyRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {APPLY_COLUMNS} FROM applies ORDER BY skill_set_id"
        ))?;
        let rows = statement.query_map([], apply_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Starts an apply that fetches the target's files first. An overwrite records its plan
    /// now, from the copy the person confirmed; an automatic apply records it before writing.
    /// A failed apply of the skill set is replaced; any other refuses.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` when the skill set has an apply in progress, or `Storage`.
    pub fn start_apply(
        &mut self,
        skill_set_id: &str,
        folder: &str,
        revision_id: &str,
        kind: &str,
        ops: Option<&[Op]>,
    ) -> Result<(), StoreError> {
        let text = ops.map(ops_text).transpose()?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "DELETE FROM applies WHERE skill_set_id = ?1 AND state = 'failed'",
            params![skill_set_id],
        )?;
        let inserted = transaction.execute(
            "INSERT INTO applies (skill_set_id, folder, revision_id, kind, state, ops, created_at)
             VALUES (?1, ?2, ?3, ?4, 'fetching', ?5, ?6) ON CONFLICT DO NOTHING",
            params![skill_set_id, folder, revision_id, kind, text, now_ms()],
        )?;
        if inserted == 0 {
            return Err(StoreError::Conflict);
        }
        transaction.commit()?;
        Ok(())
    }

    /// Records how many of the target's files are here. Returns whether anything changed.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn apply_progress(
        &self,
        skill_set_id: &str,
        present: u64,
        total: u64,
    ) -> Result<bool, StoreError> {
        Ok(self.connection.execute(
            "UPDATE applies SET present = ?2, total = ?3
              WHERE skill_set_id = ?1 AND state = 'fetching' AND (present <> ?2 OR total <> ?3)",
            params![skill_set_id, to_i64(present), to_i64(total)],
        )? == 1)
    }

    /// Records the intended result and starts writing. Nothing is written before this.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn apply_writing(&self, skill_set_id: &str, ops: &[Op]) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE applies SET state = 'writing', ops = ?2
              WHERE skill_set_id = ?1 AND state = 'fetching'",
            params![skill_set_id, ops_text(ops)?],
        )?;
        Ok(())
    }

    /// Stops an apply: a path held something it did not expect, or could not be written.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn fail_apply(&self, skill_set_id: &str, code: &str, path: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE applies SET state = 'failed', error_code = ?2, error_path = ?3
              WHERE skill_set_id = ?1",
            params![
                skill_set_id,
                code,
                path.chars().take(4096).collect::<String>()
            ],
        )?;
        Ok(())
    }

    /// Drops the apply of a skill set; with `only_failed`, only a failed one. Returns whether
    /// one was dropped.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn drop_apply(&self, skill_set_id: &str, only_failed: bool) -> Result<bool, StoreError> {
        Ok(self.connection.execute(
            "DELETE FROM applies WHERE skill_set_id = ?1 AND (?2 = 0 OR state = 'failed')",
            params![skill_set_id, only_failed],
        )? == 1)
    }

    /// Finishes an apply whose folder matches its target: the target becomes the mapping's
    /// base, and the skill set's acknowledgements are no longer needed.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` when the apply or its mapping changed meanwhile, or `Storage`.
    pub fn complete_apply(
        &mut self,
        skill_set_id: &str,
        revision_id: &str,
    ) -> Result<(), StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let folder: Option<String> = transaction
            .query_row(
                "SELECT folder FROM applies
                  WHERE skill_set_id = ?1 AND revision_id = ?2 AND state = 'writing'",
                params![skill_set_id, revision_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(folder) = folder else {
            return Err(StoreError::Conflict);
        };
        let updated = transaction.execute(
            "UPDATE mappings SET base_revision = ?2 WHERE skill_set_id = ?1 AND folder = ?3",
            params![skill_set_id, revision_id, folder],
        )?;
        if updated != 1 {
            return Err(StoreError::Conflict);
        }
        transaction.execute(
            "DELETE FROM applies WHERE skill_set_id = ?1",
            params![skill_set_id],
        )?;
        transaction.execute(
            "DELETE FROM acknowledgements WHERE skill_set_id = ?1",
            params![skill_set_id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    // ----- retention -----

    /// Every revision whose files this Installation asked the blob store to keep.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn retained_owners(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT record_id FROM revision_owners ORDER BY record_id")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forgets a revision whose files were released.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn owner_released(&self, record_id: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "DELETE FROM revision_owners WHERE record_id = ?1",
            params![record_id],
        )?;
        Ok(())
    }

    /// The record IDs of publications appended but not complete yet, and of joins in progress:
    /// their revisions stay retained whatever the projection shows.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn revisions_in_use(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT record_id FROM publications WHERE state = 'committed' AND record_id IS NOT NULL
             UNION SELECT revision_id FROM joins
             UNION SELECT revision_id FROM applies",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
