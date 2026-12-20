use rusqlite::{Connection, params};

use super::{DATABASE_NAME, LATEST_SCHEMA_VERSION, SkillSetSummary, Store, StoreError};

const ID_A: &str = "0123456789abcdef0123456789abcdef";
const ID_B: &str = "fedcba9876543210fedcba9876543210";

fn user_version(directory: &std::path::Path) -> i64 {
    Connection::open(directory.join(DATABASE_NAME))
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn a_new_store_is_empty_and_at_the_latest_schema() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(store.list().unwrap(), Vec::new());
    assert_eq!(user_version(directory.path()), LATEST_SCHEMA_VERSION);
}

#[test]
fn reopening_keeps_the_data_and_the_schema() {
    let directory = tempfile::tempdir().unwrap();
    drop(Store::open(directory.path()).unwrap());
    let raw = Connection::open(directory.path().join(DATABASE_NAME)).unwrap();
    raw.execute(
        "INSERT INTO skill_sets (id, name, created_at) VALUES (?1, 'Kept', 1)",
        params![ID_A],
    )
    .unwrap();
    drop(raw);

    let store = Store::open(directory.path()).unwrap();
    assert_eq!(store.list().unwrap().len(), 1);
    assert_eq!(user_version(directory.path()), LATEST_SCHEMA_VERSION);
}

#[test]
fn lists_skill_sets_by_name_with_their_folder_when_mapped() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    store
        .connection
        .execute_batch(&format!(
            "INSERT INTO skill_sets (id, name, created_at) VALUES ('{ID_A}', 'zeta', 1), ('{ID_B}', 'Alpha', 2);
             INSERT INTO mappings (skill_set_id, folder, mapped_at) VALUES ('{ID_A}', '/home/someone/zeta', 3);"
        ))
        .unwrap();

    assert_eq!(
        store.list().unwrap(),
        vec![
            SkillSetSummary {
                id: ID_B.to_owned(),
                name: "Alpha".to_owned(),
                folder: None,
            },
            SkillSetSummary {
                id: ID_A.to_owned(),
                name: "zeta".to_owned(),
                folder: Some("/home/someone/zeta".to_owned()),
            },
        ]
    );
}

#[test]
fn the_schema_refuses_malformed_rows() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    for (id, name) in [
        ("short", "Name"),
        ("0123456789ABCDEF0123456789ABCDEF", "Name"),
        (ID_A, ""),
    ] {
        let result = store.connection.execute(
            "INSERT INTO skill_sets (id, name, created_at) VALUES (?1, ?2, 1)",
            params![id, name],
        );
        assert!(result.is_err(), "{id:?} {name:?}");
    }
    // A mapping needs its skill set.
    let orphan = store.connection.execute(
        "INSERT INTO mappings (skill_set_id, folder, mapped_at) VALUES (?1, '/x', 1)",
        params![ID_B],
    );
    assert!(orphan.is_err());
}

#[test]
fn refuses_a_database_from_a_newer_version_and_leaves_it_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let newer = LATEST_SCHEMA_VERSION + 1;
    Connection::open(directory.path().join(DATABASE_NAME))
        .unwrap()
        .pragma_update(None, "user_version", newer)
        .unwrap();

    let refused = Store::open(directory.path());
    assert!(matches!(refused, Err(StoreError::UnsupportedSchema(version)) if version == newer));
    assert_eq!(user_version(directory.path()), newer);
}
