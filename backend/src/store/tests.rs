use rusqlite::{Connection, params};

use super::{
    DATABASE_NAME, IndexedFile, LATEST_SCHEMA_VERSION, MappingError, ScanRecord, SkillSetSummary,
    Store, StoreError,
};
use crate::secrets::Finding;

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
                agent_enabled: true,
                problem: None,
                sharing: "private",
                revision: None,
                joining: false,
                incoming: None,
                edited: false,
                split: false,
                outside_skills: 0,
                misnamed_skills: 0,
            },
            SkillSetSummary {
                id: ID_A.to_owned(),
                name: "zeta".to_owned(),
                folder: Some("/home/someone/zeta".to_owned()),
                agent_enabled: true,
                problem: None,
                sharing: "private",
                revision: None,
                joining: false,
                incoming: None,
                edited: false,
                split: false,
                outside_skills: 0,
                misnamed_skills: 0,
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

#[test]
fn a_version_1_database_upgrades_and_keeps_its_rows() {
    let directory = tempfile::tempdir().unwrap();
    {
        let mut raw = Connection::open(directory.path().join(DATABASE_NAME)).unwrap();
        let transaction = raw.transaction().unwrap();
        transaction
            .execute_batch(include_str!("../../migrations/0001_init.sql"))
            .unwrap();
        transaction.pragma_update(None, "user_version", 1).unwrap();
        transaction
            .execute(
                "INSERT INTO skill_sets (id, name, created_at) VALUES (?1, 'Old', 1)",
                params![ID_A],
            )
            .unwrap();
        transaction
            .execute(
                "INSERT INTO mappings (skill_set_id, folder, mapped_at) VALUES (?1, '/old', 1)",
                params![ID_A],
            )
            .unwrap();
        transaction.commit().unwrap();
    }
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(user_version(directory.path()), LATEST_SCHEMA_VERSION);
    let row = store.skill_set(ID_A).unwrap().unwrap();
    assert_eq!(row.name, "Old");
    assert!(row.agent_enabled, "the switch defaults to on");
    assert_eq!(row.mapping.unwrap().folder, "/old");
    assert!(store.files(ID_A).unwrap().is_empty());
}

fn file(path: &str, byte: u8) -> IndexedFile {
    IndexedFile {
        path: path.to_owned(),
        sha256: [byte; 32],
        size: u64::from(byte),
        executable: byte % 2 == 1,
        secrets: if byte == 3 {
            vec![Finding {
                line: 2,
                label: "Private key".to_owned(),
            }]
        } else {
            Vec::new()
        },
    }
}

#[test]
fn create_map_unmap_and_the_agent_switch() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store
        .create(ID_A, "/folders/a", "Kit", Some("Design"))
        .unwrap();
    let row = store.skill_set(ID_A).unwrap().unwrap();
    assert_eq!(
        (row.name.as_str(), row.description.as_deref()),
        ("Kit", Some("Design"))
    );
    assert!(row.agent_enabled);
    assert_eq!(row.mapping.as_ref().unwrap().folder, "/folders/a");
    assert_eq!(
        store.mapped_folders().unwrap(),
        [(ID_A.to_owned(), "/folders/a".to_owned())]
    );

    // The same folder cannot be mapped twice.
    assert!(matches!(
        store.create(ID_B, "/folders/a", "Other", None),
        Err(MappingError::FolderTaken)
    ));
    assert!(
        store.skill_set(ID_B).unwrap().is_none(),
        "nothing half-created"
    );

    assert!(store.set_agent_enabled(ID_A, false).unwrap());
    assert!(!store.skill_set(ID_A).unwrap().unwrap().agent_enabled);
    assert!(!store.set_agent_enabled(ID_B, false).unwrap());

    store
        .record_scan(
            ID_A,
            &ScanRecord {
                files: Some(vec![file("a", 1)]),
                ..ScanRecord::default()
            },
        )
        .unwrap();
    assert_eq!(store.unmap(ID_A).unwrap(), "/folders/a");
    let unmapped = store.skill_set(ID_A).unwrap().unwrap();
    assert_eq!(unmapped.mapping, None);
    assert_eq!(unmapped.last_folder.as_deref(), Some("/folders/a"));
    assert!(
        store.files(ID_A).unwrap().is_empty(),
        "the index goes with the mapping"
    );
    assert!(matches!(store.unmap(ID_A), Err(MappingError::NotMapped)));
    assert!(matches!(store.unmap(ID_B), Err(MappingError::NotFound)));

    store.map(ID_A, "/folders/a2").unwrap();
    assert_eq!(
        store
            .skill_set(ID_A)
            .unwrap()
            .unwrap()
            .last_folder
            .as_deref(),
        Some("/folders/a2")
    );
    assert!(matches!(
        store.map(ID_A, "/folders/a3"),
        Err(MappingError::AlreadyMapped)
    ));
    assert!(matches!(
        store.map(ID_B, "/folders/b"),
        Err(MappingError::NotFound)
    ));
}

#[test]
fn record_scan_reports_only_real_changes() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store.create(ID_A, "/folders/a", "Kit", None).unwrap();

    let scan = ScanRecord {
        identity: Some(("Kit".to_owned(), None)),
        files: Some(vec![file("a.md", 2), file("run.sh", 3)]),
        symlinks: vec!["link".to_owned()],
        ignored: 2,
        ..ScanRecord::default()
    };
    assert!(store.record_scan(ID_A, &scan).unwrap());
    assert!(
        !store.record_scan(ID_A, &scan).unwrap(),
        "the same scan changes nothing"
    );
    assert_eq!(
        store.files(ID_A).unwrap(),
        [file("a.md", 2), file("run.sh", 3)]
    );
    assert_eq!(
        store
            .skill_set(ID_A)
            .unwrap()
            .unwrap()
            .mapping
            .unwrap()
            .symlinks,
        ["link"]
    );

    let renamed = ScanRecord {
        identity: Some(("Kit 2".to_owned(), Some("New".to_owned()))),
        ..scan.clone()
    };
    assert!(store.record_scan(ID_A, &renamed).unwrap());
    assert_eq!(store.skill_set(ID_A).unwrap().unwrap().name, "Kit 2");

    // A broken manifest keeps the name and the index, and records the problem.
    let broken = ScanRecord {
        problem: Some("manifest_invalid"),
        identity: None,
        manifest_problems: vec!["name_missing".to_owned()],
        files: None,
        ..ScanRecord::default()
    };
    assert!(store.record_scan(ID_A, &broken).unwrap());
    let row = store.skill_set(ID_A).unwrap().unwrap();
    assert_eq!(row.name, "Kit 2");
    let mapping = row.mapping.unwrap();
    assert_eq!(mapping.problem.as_deref(), Some("manifest_invalid"));
    assert_eq!(mapping.manifest_problems, ["name_missing"]);
    assert_eq!(store.files(ID_A).unwrap().len(), 2);
    assert_eq!(
        store.list().unwrap()[0].problem.as_deref(),
        Some("manifest_invalid")
    );

    // An unknown or unmapped skill set is left alone.
    assert!(!store.record_scan(ID_B, &scan).unwrap());
}

#[test]
fn a_version_2_database_upgrades_with_no_base_and_no_shared_records() {
    let directory = tempfile::tempdir().unwrap();
    {
        let mut raw = Connection::open(directory.path().join(DATABASE_NAME)).unwrap();
        let transaction = raw.transaction().unwrap();
        transaction
            .execute_batch(include_str!("../../migrations/0001_init.sql"))
            .unwrap();
        transaction
            .execute_batch(include_str!("../../migrations/0002_private_skill_sets.sql"))
            .unwrap();
        transaction.pragma_update(None, "user_version", 2).unwrap();
        transaction
            .execute(
                "INSERT INTO skill_sets (id, name, created_at) VALUES (?1, 'Old', 1)",
                params![ID_A],
            )
            .unwrap();
        transaction
            .execute(
                "INSERT INTO mappings (skill_set_id, folder, mapped_at) VALUES (?1, '/old', 1)",
                params![ID_A],
            )
            .unwrap();
        transaction.commit().unwrap();
    }
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(user_version(directory.path()), LATEST_SCHEMA_VERSION);
    assert_eq!(store.base_revision(ID_A).unwrap(), None);
    assert_eq!(store.shared_cursor().unwrap(), None);
    assert!(store.shared_inputs(0).unwrap().is_empty());
}

fn delivered<'a>(cursor: &'a str, id: &'a str, sealed: &'a [u8]) -> super::Delivered<'a> {
    super::Delivered {
        cursor,
        id,
        order: "01",
        author: "aa",
        purpose: "skillset.revision",
        signature: "sig",
        sealed,
    }
}

#[test]
fn the_inbox_takes_a_record_twice_only_when_it_is_the_same() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    let id = "a".repeat(64);
    store.ingest(&delivered("c1", &id, b"sealed")).unwrap();
    store.ingest(&delivered("c2", &id, b"sealed")).unwrap();
    assert_eq!(store.shared_cursor().unwrap().as_deref(), Some("c2"));
    assert_eq!(store.shared_inputs(0).unwrap().len(), 1);
    assert!(matches!(
        store.ingest(&delivered("c3", &id, b"other")),
        Err(StoreError::Conflict)
    ));
    assert_eq!(store.shared_cursor().unwrap().as_deref(), Some("c2"));
    store.reset_shared_cursor().unwrap();
    assert_eq!(store.shared_cursor().unwrap(), None);
}

fn capture() -> super::Capture {
    super::Capture {
        name: "Kit".to_owned(),
        summary: String::new(),
        parent: None,
        closes: Vec::new(),
        nonce: "0".repeat(32),
        sent_at: 1,
        files: vec![super::CapturedFile {
            path: "README.md".to_owned(),
            sha256: "b".repeat(64),
            size: 3,
            executable: false,
        }],
    }
}

#[test]
fn a_capture_keeps_its_closes_and_reads_one_captured_without_them() {
    let mut with = capture();
    with.closes = vec!["c".repeat(64), "d".repeat(64)];
    let text = serde_json::to_string(&with).unwrap();
    assert_eq!(serde_json::from_str::<super::Capture>(&text).unwrap(), with);
    // An intent captured before splits were detected has no `closes`.
    let before = serde_json::to_string(&capture()).unwrap();
    assert!(!before.contains("closes"));
    assert!(
        serde_json::from_str::<super::Capture>(&before)
            .unwrap()
            .closes
            .is_empty()
    );
}

#[test]
fn an_intent_moves_from_capture_to_complete_and_sets_the_base() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store.create(ID_A, "/kit", "Kit", None).unwrap();
    let op = "1".repeat(32);
    store
        .capture_intent(&op, ID_A, "share", "aa", &capture())
        .unwrap();
    assert!(matches!(
        store.capture_intent(&"2".repeat(32), ID_A, "share", "aa", &capture()),
        Err(StoreError::Conflict)
    ));
    assert_eq!(
        store.pending_intent(ID_A).unwrap().unwrap().state,
        "captured"
    );
    assert_eq!(store.captured_content().unwrap().len(), 1);
    store
        .save_import(&op, &"b".repeat(64), &"c".repeat(64), 3)
        .unwrap();
    store.ready_intent(&op, b"bytes").unwrap();
    store.admit_intent(&op, "generation").unwrap();
    assert!(
        !store.cancel_intent(&op).unwrap(),
        "an admitted intent is past cancelling"
    );
    store.refused_intent(&op, "capability_unavailable").unwrap();
    let intent = store.intent(&op).unwrap().unwrap();
    assert_eq!(intent.state, "ready");
    assert_eq!(intent.admitted_generation, None);
    assert_eq!(intent.error_code.as_deref(), Some("capability_unavailable"));
    store.admit_intent(&op, "generation").unwrap();
    store.committed_intent(&op, &"d".repeat(64)).unwrap();
    let swept = store.finish_intent(&op).unwrap();
    assert_eq!(swept, vec!["b".repeat(64)]);
    assert_eq!(store.base_revision(ID_A).unwrap(), Some("d".repeat(64)));
    assert!(store.pending_intent(ID_A).unwrap().is_none());
    assert!(store.captured_content().unwrap().is_empty());
    assert!(store.imported_blobs(&op).unwrap().is_empty());
}

#[test]
fn a_join_reserves_its_folder_and_becomes_a_mapping() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store
        .insert_join(ID_B, "/joined", &"e".repeat(64), 2)
        .unwrap();
    assert!(matches!(
        store.insert_join(ID_A, "/joined", &"e".repeat(64), 2),
        Err(StoreError::Conflict)
    ));
    assert!(
        store
            .reserved_folders()
            .unwrap()
            .contains(&(ID_B.to_owned(), "/joined".to_owned()))
    );
    assert!(store.update_join(ID_B, "fetching", 1, None).unwrap());
    assert!(!store.update_join(ID_B, "fetching", 1, None).unwrap());
    store.complete_join(ID_B, "Joined", None).unwrap();
    assert!(store.joins().unwrap().is_empty());
    let row = store.skill_set(ID_B).unwrap().unwrap();
    assert_eq!(row.mapping.unwrap().folder, "/joined");
    assert_eq!(store.base_revision(ID_B).unwrap(), Some("e".repeat(64)));
}

fn op(path: &str) -> crate::apply::executor::Op {
    crate::apply::executor::Op {
        path: path.to_owned(),
        expected: Some("a".repeat(64)),
        target: Some(crate::apply::executor::Target {
            sha256: "b".repeat(64),
            blob_id: "c".repeat(64),
            size: 3,
            executable: true,
        }),
    }
}

#[test]
fn an_apply_survives_a_restart_and_moves_the_base_only_on_completion() {
    let directory = tempfile::tempdir().unwrap();
    let target = "e".repeat(64);
    {
        let mut store = Store::open(directory.path()).unwrap();
        store.create(ID_A, "/kit", "Kit", None).unwrap();
        store
            .connection
            .execute(
                "UPDATE mappings SET base_revision = ?1 WHERE skill_set_id = ?2",
                params!["d".repeat(64), ID_A],
            )
            .unwrap();
        store
            .start_apply(ID_A, "/kit", &target, "apply", None)
            .unwrap();
        assert!(matches!(
            store.start_apply(ID_A, "/kit", &target, "overwrite", Some(&[op("x")])),
            Err(StoreError::Conflict)
        ));
        assert!(store.apply_progress(ID_A, 1, 2).unwrap());
        assert!(!store.apply_progress(ID_A, 1, 2).unwrap());
        // Writing starts only after the intended result is recorded.
        store.apply_writing(ID_A, &[op("README.md")]).unwrap();
    }
    // A restart finds the plan as it was recorded.
    let mut store = Store::open(directory.path()).unwrap();
    let apply = store.apply_of(ID_A).unwrap().unwrap();
    assert_eq!(apply.state, "writing");
    assert_eq!(apply.ops, Some(vec![op("README.md")]));
    assert_eq!(store.base_revision(ID_A).unwrap(), Some("d".repeat(64)));
    assert!(store.revisions_in_use().unwrap().contains(&target));
    store.acknowledge(ID_A, &target).unwrap();
    store.complete_apply(ID_A, &target).unwrap();
    assert_eq!(store.base_revision(ID_A).unwrap(), Some(target.clone()));
    assert!(store.apply_of(ID_A).unwrap().is_none());
    assert!(!store.acknowledged(ID_A, &target).unwrap());
    assert!(matches!(
        store.complete_apply(ID_A, &target),
        Err(StoreError::Conflict)
    ));
}

#[test]
fn a_failed_apply_is_kept_until_dismissed_or_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store.create(ID_A, "/kit", "Kit", None).unwrap();
    let target = "e".repeat(64);
    store
        .start_apply(ID_A, "/kit", &target, "apply", None)
        .unwrap();
    assert!(!store.drop_apply(ID_A, true).unwrap(), "only a failed one");
    store.fail_apply(ID_A, "folder_changed", "run.sh").unwrap();
    let failed = store.apply_of(ID_A).unwrap().unwrap();
    assert_eq!(failed.state, "failed");
    assert_eq!(failed.error_path.as_deref(), Some("run.sh"));
    // An overwrite replaces the failed apply.
    store
        .start_apply(ID_A, "/kit", &target, "overwrite", Some(&[op("run.sh")]))
        .unwrap();
    let replaced = store.apply_of(ID_A).unwrap().unwrap();
    assert_eq!(
        (replaced.kind.as_str(), replaced.state.as_str()),
        ("overwrite", "fetching")
    );
    store.fail_apply(ID_A, "folder_changed", "").unwrap();
    assert!(store.drop_apply(ID_A, true).unwrap());
    assert!(store.apply_of(ID_A).unwrap().is_none());
}

#[test]
fn acknowledgements_are_per_skill_set_and_revision() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    store.create(ID_A, "/a", "A", None).unwrap();
    store.create(ID_B, "/b", "B", None).unwrap();
    store.acknowledge(ID_A, &"1".repeat(64)).unwrap();
    store.acknowledge(ID_A, &"1".repeat(64)).unwrap();
    assert!(store.acknowledged(ID_A, &"1".repeat(64)).unwrap());
    assert!(!store.acknowledged(ID_A, &"2".repeat(64)).unwrap());
    assert!(!store.acknowledged(ID_B, &"1".repeat(64)).unwrap());
}

#[test]
fn released_owners_are_forgotten() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    store.owner_retained(&"1".repeat(64), true).unwrap();
    store.owner_retained(&"2".repeat(64), false).unwrap();
    assert_eq!(
        store.retained_owners().unwrap(),
        vec!["1".repeat(64), "2".repeat(64)]
    );
    store.owner_released(&"1".repeat(64)).unwrap();
    assert_eq!(store.retained_owners().unwrap(), vec!["2".repeat(64)]);
    assert_eq!(store.owner(&"1".repeat(64)).unwrap(), None);
}

#[test]
fn a_version_3_database_upgrades_keeping_its_base_with_no_apply() {
    let directory = tempfile::tempdir().unwrap();
    let base = "d".repeat(64);
    {
        let mut raw = Connection::open(directory.path().join(DATABASE_NAME)).unwrap();
        let transaction = raw.transaction().unwrap();
        for migration in [
            include_str!("../../migrations/0001_init.sql"),
            include_str!("../../migrations/0002_private_skill_sets.sql"),
            include_str!("../../migrations/0003_sharing.sql"),
        ] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction.pragma_update(None, "user_version", 3).unwrap();
        transaction
            .execute(
                "INSERT INTO skill_sets (id, name, created_at) VALUES (?1, 'Old', 1)",
                params![ID_A],
            )
            .unwrap();
        transaction
            .execute(
                "INSERT INTO mappings (skill_set_id, folder, mapped_at, base_revision)
                 VALUES (?1, '/old', 1, ?2)",
                params![ID_A, base],
            )
            .unwrap();
        transaction.commit().unwrap();
    }
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(user_version(directory.path()), LATEST_SCHEMA_VERSION);
    assert_eq!(store.base_revision(ID_A).unwrap(), Some(base.clone()));
    assert!(store.apply_of(ID_A).unwrap().is_none());
    assert!(!store.acknowledged(ID_A, &base).unwrap());
}
