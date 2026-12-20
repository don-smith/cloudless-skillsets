//! Sharing state: the sealed inbox, the publication intents, retained revisions, mapping bases
//! and joins in progress.
//!
//! Every method is one statement or one transaction. The record log session commits each record
//! here before it credits the host, so a crash between the two delivers the record again, and
//! `ingest` takes the same record twice without effect.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::{Store, StoreError};

/// One record as it arrived, still sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedInput {
    pub ordinal: i64,
    pub id: String,
    pub order: String,
    pub author: String,
    pub purpose: String,
    pub signature: String,
    pub sealed: Vec<u8>,
}

/// What the record log delivered, as the inbox stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivered<'a> {
    pub cursor: &'a str,
    pub id: &'a str,
    pub order: &'a str,
    pub author: &'a str,
    pub purpose: &'a str,
    pub signature: &'a str,
    pub sealed: &'a [u8],
}

/// One file copied into the content store when a publication was captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedFile {
    pub path: String,
    /// Lowercase hexadecimal.
    pub sha256: String,
    pub size: u64,
    pub executable: bool,
}

/// Everything a publication needs to build its record, fixed when it is captured so a retry
/// produces the same bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Capture {
    pub name: String,
    pub summary: String,
    /// The parent record ID; `None` when sharing.
    pub parent: Option<String>,
    /// The other tips this revision closes, ascending (at most 16). Absent in intents captured
    /// before splits were detected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closes: Vec<String>,
    /// 16 random bytes, lowercase hexadecimal.
    pub nonce: String,
    pub sent_at: u64,
    pub files: Vec<CapturedFile>,
}

/// One publication intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    pub operation_id: String,
    pub skill_set_id: String,
    /// `share` or `publish`.
    pub kind: String,
    pub author: String,
    pub capture: Option<Capture>,
    pub canonical: Option<Vec<u8>>,
    /// `captured`, `ready`, `admitted`, `committed`, `complete` or `cancelled`.
    pub state: String,
    pub admitted_generation: Option<String>,
    pub record_id: Option<String>,
    pub error_code: Option<String>,
}

/// A join in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRow {
    pub skill_set_id: String,
    pub folder: String,
    pub revision_id: String,
    /// `queued`, `waiting_for_key`, `fetching`, `unavailable`, `writing` or `failed`.
    pub progress: String,
    pub present: u64,
    pub total: u64,
    pub error_code: Option<String>,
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

fn to_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

const INTENT_COLUMNS: &str = "operation_id, skill_set_id, kind, author, capture, canonical, state,
     admitted_generation, record_id, error_code";

fn intent_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Intent> {
    let capture: Option<String> = row.get(4)?;
    Ok(Intent {
        operation_id: row.get(0)?,
        skill_set_id: row.get(1)?,
        kind: row.get(2)?,
        author: row.get(3)?,
        // A capture this build wrote always reads back; anything else counts as none.
        capture: capture.and_then(|text| serde_json::from_str(&text).ok()),
        canonical: row.get(5)?,
        state: row.get(6)?,
        admitted_generation: row.get(7)?,
        record_id: row.get(8)?,
        error_code: row.get(9)?,
    })
}

fn is_constraint(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(cause, _) if cause.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

impl Store {
    /// The cursor of the last record the inbox committed.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn shared_cursor(&self) -> Result<Option<String>, StoreError> {
        Ok(self.connection.query_row(
            "SELECT cursor FROM shared_state WHERE singleton = 1",
            [],
            |row| row.get(0),
        )?)
    }

    /// Forgets the cursor, so the next session replays from the beginning.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn reset_shared_cursor(&self) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE shared_state SET cursor = NULL WHERE singleton = 1",
            [],
        )?;
        Ok(())
    }

    /// Commits one delivered record and its cursor together. A record delivered again is
    /// accepted only when it is byte for byte the one stored.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` for a record ID delivered with different contents, or `Storage`.
    pub fn ingest(&mut self, record: &Delivered<'_>) -> Result<(), StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let known: Option<(String, String, String, String, Vec<u8>)> = transaction
            .query_row(
                "SELECT order_key, author, purpose, signature, sealed_record FROM shared_records
                  WHERE record_id = ?1",
                params![record.id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?;
        match known {
            Some(known) => {
                if known
                    != (
                        record.order.to_owned(),
                        record.author.to_owned(),
                        record.purpose.to_owned(),
                        record.signature.to_owned(),
                        record.sealed.to_vec(),
                    )
                {
                    return Err(StoreError::Conflict);
                }
            }
            None => {
                transaction.execute(
                    "INSERT INTO shared_records
                        (record_id, order_key, author, purpose, signature, sealed_record)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        record.id,
                        record.order,
                        record.author,
                        record.purpose,
                        record.signature,
                        record.sealed
                    ],
                )?;
            }
        }
        transaction.execute(
            "UPDATE shared_state SET cursor = ?1 WHERE singleton = 1",
            params![record.cursor],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Up to 32 sealed records after `after`, in arrival order.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn shared_inputs(&self, after: i64) -> Result<Vec<SealedInput>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT ordinal, record_id, order_key, author, purpose, signature, sealed_record
               FROM shared_records WHERE ordinal > ?1 ORDER BY ordinal LIMIT 32",
        )?;
        let rows = statement.query_map(params![after], |row| {
            Ok(SealedInput {
                ordinal: row.get(0)?,
                id: row.get(1)?,
                order: row.get(2)?,
                author: row.get(3)?,
                purpose: row.get(4)?,
                signature: row.get(5)?,
                sealed: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Records why each opened record is or is not shown.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn set_dispositions(
        &mut self,
        dispositions: &BTreeMap<String, &'static str>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        {
            let mut update = transaction.prepare(
                "UPDATE shared_records SET disposition = ?2
                  WHERE record_id = ?1 AND disposition <> ?2",
            )?;
            for (id, code) in dispositions {
                update.execute(params![id, code])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The disposition of every stored record, by record ID.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn dispositions(&self) -> Result<BTreeMap<String, String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT record_id, disposition FROM shared_records")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ----- publication intents -----

    /// Records a captured publication.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` when the skill set has a pending publication already, or `Storage`.
    pub fn capture_intent(
        &self,
        operation_id: &str,
        skill_set_id: &str,
        kind: &str,
        author: &str,
        capture: &Capture,
    ) -> Result<(), StoreError> {
        let text = serde_json::to_string(capture).map_err(|_| StoreError::Conflict)?;
        self.connection
            .execute(
                "INSERT INTO publications
                    (operation_id, skill_set_id, kind, author, capture, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'captured', ?6)",
                params![operation_id, skill_set_id, kind, author, text, now_ms()],
            )
            .map_err(|error| {
                if is_constraint(&error) {
                    StoreError::Conflict
                } else {
                    StoreError::Storage(error)
                }
            })?;
        Ok(())
    }

    /// One intent.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn intent(&self, operation_id: &str) -> Result<Option<Intent>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {INTENT_COLUMNS} FROM publications WHERE operation_id = ?1"),
                params![operation_id],
                intent_row,
            )
            .optional()?)
    }

    /// The pending publication of a skill set, if any.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn pending_intent(&self, skill_set_id: &str) -> Result<Option<Intent>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "SELECT {INTENT_COLUMNS} FROM publications
                      WHERE skill_set_id = ?1 AND state NOT IN ('complete', 'cancelled')"
                ),
                params![skill_set_id],
                intent_row,
            )
            .optional()?)
    }

    /// Up to 32 intents after `after` that still have work: not complete, or cancelled with
    /// their operation owner not yet released.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn unfinished_intents(&self, after: &str) -> Result<Vec<Intent>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {INTENT_COLUMNS} FROM publications
              WHERE (state NOT IN ('complete', 'cancelled')
                     OR (state = 'cancelled' AND capture IS NOT NULL))
                AND operation_id > ?1
              ORDER BY operation_id LIMIT 32"
        ))?;
        let rows = statement.query_map(params![after], intent_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The descriptors the puts of an operation returned, by SHA-256.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn imported_blobs(
        &self,
        operation_id: &str,
    ) -> Result<BTreeMap<String, (String, u64)>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT sha256, blob_id, size FROM publication_blobs WHERE operation_id = ?1",
        )?;
        let rows = statement.query_map(params![operation_id], |row| {
            Ok((row.get(0)?, (row.get(1)?, to_u64(row.get(2)?))))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps the descriptor one put returned.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn save_import(
        &self,
        operation_id: &str,
        sha256: &str,
        blob_id: &str,
        size: u64,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO publication_blobs (operation_id, sha256, blob_id, size)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT (operation_id, sha256) DO NOTHING",
            params![operation_id, sha256, blob_id, to_i64(size)],
        )?;
        Ok(())
    }

    /// Fixes the canonical bytes: `captured` becomes `ready`.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn ready_intent(&self, operation_id: &str, canonical: &[u8]) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE publications SET canonical = ?2, state = 'ready', error_code = NULL
              WHERE operation_id = ?1 AND state = 'captured'",
            params![operation_id, canonical],
        )?;
        Ok(())
    }

    /// Marks the intent as about to be appended in `generation`.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn admit_intent(&self, operation_id: &str, generation: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE publications SET state = 'admitted', admitted_generation = ?2
              WHERE operation_id = ?1 AND state IN ('ready', 'admitted')",
            params![operation_id, generation],
        )?;
        Ok(())
    }

    /// The append failed for certain, so nothing was appended: back to `ready`, with the error.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn refused_intent(&self, operation_id: &str, code: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE publications SET state = 'ready', admitted_generation = NULL, error_code = ?2
              WHERE operation_id = ?1 AND state = 'admitted'",
            params![operation_id, code.chars().take(128).collect::<String>()],
        )?;
        Ok(())
    }

    /// The record is in the log.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn committed_intent(&self, operation_id: &str, record_id: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE publications SET state = 'committed', record_id = ?2, error_code = NULL
              WHERE operation_id = ?1 AND state IN ('ready', 'admitted')",
            params![operation_id, record_id],
        )?;
        Ok(())
    }

    /// Remembers why the last attempt failed.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn intent_error(&self, operation_id: &str, code: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE publications SET error_code = ?2 WHERE operation_id = ?1",
            params![operation_id, code.chars().take(128).collect::<String>()],
        )?;
        Ok(())
    }

    /// Cancels an intent that has not been offered to the record log in this or an earlier
    /// generation. Returns `false` when it is past that point.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn cancel_intent(&self, operation_id: &str) -> Result<bool, StoreError> {
        Ok(self.connection.execute(
            "UPDATE publications SET state = 'cancelled'
              WHERE operation_id = ?1 AND state IN ('captured', 'ready')",
            params![operation_id],
        )? == 1)
    }

    /// Completes a committed or cancelled intent. A committed one becomes the mapping's base
    /// (when the skill set is still mapped). Returns the SHA-256 values its capture held.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn finish_intent(&mut self, operation_id: &str) -> Result<Vec<String>, StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let intent = transaction
            .query_row(
                &format!("SELECT {INTENT_COLUMNS} FROM publications WHERE operation_id = ?1"),
                params![operation_id],
                intent_row,
            )
            .optional()?;
        let Some(intent) = intent else {
            return Ok(Vec::new());
        };
        if intent.state == "committed" {
            transaction.execute(
                "UPDATE mappings SET base_revision = ?2 WHERE skill_set_id = ?1",
                params![intent.skill_set_id, intent.record_id],
            )?;
        } else if intent.state != "cancelled" {
            return Ok(Vec::new());
        }
        transaction.execute(
            "DELETE FROM publication_blobs WHERE operation_id = ?1",
            params![operation_id],
        )?;
        transaction.execute(
            "UPDATE publications
                SET state = CASE WHEN state = 'cancelled' THEN state ELSE 'complete' END,
                    capture = NULL, canonical = NULL, error_code = NULL
              WHERE operation_id = ?1",
            params![operation_id],
        )?;
        transaction.commit()?;
        Ok(intent
            .capture
            .map(|capture| capture.files.into_iter().map(|file| file.sha256).collect())
            .unwrap_or_default())
    }

    /// Every SHA-256 an unfinished intent's capture still needs from the content store.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn captured_content(&self) -> Result<BTreeSet<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT capture FROM publications WHERE capture IS NOT NULL")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut found = BTreeSet::new();
        for text in rows {
            if let Ok(capture) = serde_json::from_str::<Capture>(&text?) {
                found.extend(capture.files.into_iter().map(|file| file.sha256));
            }
        }
        Ok(found)
    }

    // ----- retained revisions -----

    /// Whether `revision:<record_id>` is retained, and with fetch.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn owner(&self, record_id: &str) -> Result<Option<(bool, bool)>, StoreError> {
        Ok(self
            .connection
            .query_row(
                "SELECT retained, fetch FROM revision_owners WHERE record_id = ?1",
                params![record_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Records that the blob store confirmed retaining a revision's files.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn owner_retained(&self, record_id: &str, fetch: bool) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO revision_owners (record_id, retained, fetch) VALUES (?1, 1, ?2)
             ON CONFLICT (record_id) DO UPDATE SET retained = 1, fetch = max(fetch, ?2)",
            params![record_id, fetch],
        )?;
        Ok(())
    }

    // ----- mapping bases -----

    /// The revision the mapped folder of a skill set is based on.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn base_revision(&self, skill_set_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .connection
            .query_row(
                "SELECT base_revision FROM mappings WHERE skill_set_id = ?1",
                params![skill_set_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Every mapped skill set's base revision, by skill set ID.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn base_revisions(&self) -> Result<BTreeMap<String, String>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT skill_set_id, base_revision FROM mappings WHERE base_revision IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ----- joins -----

    /// Every folder that is mapped or reserved by a join, with its skill set ID.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn reserved_folders(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut found = self.mapped_folders()?;
        let mut statement = self
            .connection
            .prepare("SELECT skill_set_id, folder FROM joins ORDER BY skill_set_id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        for row in rows {
            found.push(row?);
        }
        Ok(found)
    }

    /// Starts a join.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` when the skill set is being joined already or the folder is reserved,
    /// or `Storage`.
    pub fn insert_join(
        &self,
        skill_set_id: &str,
        folder: &str,
        revision_id: &str,
        total: u64,
    ) -> Result<(), StoreError> {
        self.connection
            .execute(
                "INSERT INTO joins (skill_set_id, folder, revision_id, total, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![skill_set_id, folder, revision_id, to_i64(total), now_ms()],
            )
            .map_err(|error| {
                if is_constraint(&error) {
                    StoreError::Conflict
                } else {
                    StoreError::Storage(error)
                }
            })?;
        Ok(())
    }

    /// Every join in progress.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn joins(&self) -> Result<Vec<JoinRow>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT skill_set_id, folder, revision_id, progress, present, total, error_code
               FROM joins ORDER BY skill_set_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(JoinRow {
                skill_set_id: row.get(0)?,
                folder: row.get(1)?,
                revision_id: row.get(2)?,
                progress: row.get(3)?,
                present: to_u64(row.get(4)?),
                total: to_u64(row.get(5)?),
                error_code: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Records how far a join is. Returns whether anything changed.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn update_join(
        &self,
        skill_set_id: &str,
        progress: &str,
        present: u64,
        error_code: Option<&str>,
    ) -> Result<bool, StoreError> {
        Ok(self.connection.execute(
            "UPDATE joins SET progress = ?2, present = ?3, error_code = ?4
              WHERE skill_set_id = ?1
                AND (progress <> ?2 OR present <> ?3 OR error_code IS NOT ?4)",
            params![skill_set_id, progress, to_i64(present), error_code],
        )? == 1)
    }

    /// Ends a join without mapping, leaving whatever it wrote in the folder.
    ///
    /// # Errors
    ///
    /// Returns `Storage` when SQLite fails.
    pub fn delete_join(&self, skill_set_id: &str) -> Result<bool, StoreError> {
        Ok(self.connection.execute(
            "DELETE FROM joins WHERE skill_set_id = ?1",
            params![skill_set_id],
        )? == 1)
    }

    /// Finishes a join: the skill set (created when this Installation did not know it) is mapped
    /// to the folder, based on the joined revision.
    ///
    /// # Errors
    ///
    /// Returns `Conflict` when the folder or skill set was mapped meanwhile, or `Storage`.
    pub fn complete_join(
        &mut self,
        skill_set_id: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<(), StoreError> {
        let now = now_ms();
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let join: Option<(String, String)> = transaction
            .query_row(
                "SELECT folder, revision_id FROM joins WHERE skill_set_id = ?1",
                params![skill_set_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((folder, revision_id)) = join else {
            return Err(StoreError::Conflict);
        };
        transaction.execute(
            "INSERT INTO skill_sets (id, name, created_at, description, agent_enabled, last_folder)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)
             ON CONFLICT (id) DO UPDATE SET name = ?2, description = ?4, last_folder = ?5",
            params![skill_set_id, name, now, description, folder],
        )?;
        transaction.execute(
            "DELETE FROM joins WHERE skill_set_id = ?1",
            params![skill_set_id],
        )?;
        transaction
            .execute(
                "INSERT INTO mappings (skill_set_id, folder, mapped_at, base_revision)
                 VALUES (?1, ?2, ?3, ?4)",
                params![skill_set_id, folder, now, revision_id],
            )
            .map_err(|error| {
                if is_constraint(&error) {
                    StoreError::Conflict
                } else {
                    StoreError::Storage(error)
                }
            })?;
        transaction.commit()?;
        Ok(())
    }
}
