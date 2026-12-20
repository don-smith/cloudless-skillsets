//! Brings the database schema to the latest version, one migration file per version.
//!
//! `PRAGMA user_version` records the version. Every migration runs inside one `IMMEDIATE`
//! transaction, so a crash leaves the old version or the new one, never a mix. A database written
//! by a newer version of this Package is refused rather than guessed at.

use rusqlite::{Connection, TransactionBehavior};

/// The schema version this build writes.
pub const LATEST_SCHEMA_VERSION: i64 = 4;

/// Each version's migration, in order. Entry `n` brings version `n` to version `n + 1`.
const MIGRATIONS: [&str; 4] = [
    include_str!("../../migrations/0001_init.sql"),
    include_str!("../../migrations/0002_private_skill_sets.sql"),
    include_str!("../../migrations/0003_sharing.sql"),
    include_str!("../../migrations/0004_applying.sql"),
];

/// Why the schema could not be brought to the latest version.
#[derive(Debug)]
pub enum MigrationError {
    Storage(rusqlite::Error),
    /// The database was written by a newer version of this Package.
    UnsupportedSchema(i64),
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(cause) => write!(f, "{cause}"),
            Self::UnsupportedSchema(version) => write!(f, "unsupported schema version {version}"),
        }
    }
}

pub(super) fn apply(connection: &mut Connection) -> Result<(), MigrationError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(MigrationError::Storage)?;
    let current = transaction
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .map_err(MigrationError::Storage)?;
    if current > LATEST_SCHEMA_VERSION {
        return Err(MigrationError::UnsupportedSchema(current));
    }
    for (version, migration) in (0_i64..).zip(MIGRATIONS) {
        if current <= version {
            transaction
                .execute_batch(migration)
                .map_err(MigrationError::Storage)?;
        }
    }
    transaction
        .pragma_update(None, "user_version", LATEST_SCHEMA_VERSION)
        .map_err(MigrationError::Storage)?;
    transaction.commit().map_err(MigrationError::Storage)
}
