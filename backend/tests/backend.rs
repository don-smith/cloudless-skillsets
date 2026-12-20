//! The Backend through the SDK harness: no frames, a real directory, real persistence.

use std::path::Path;

use cloudless_generated_package_backend::store::{DATABASE_NAME, LATEST_SCHEMA_VERSION};
use cloudless_generated_package_backend::{
    CHANGED, LIST, MAX_LAYOUT_PANELS, STORAGE_UNSUPPORTED, UI_STATE_GET, UI_STATE_PUT,
    UI_STATE_TOO_LARGE, router,
};
use cloudless_package_sdk::testing::{Harness, HarnessBuilder, assert_router_matches_contract};

/// Any identity works: the Backend takes its identity from the Host, never from its source.
const IDENTITY: &str = "team.example.reidentified";

fn empty() -> serde_json::Value {
    serde_json::json!({})
}

async fn start(directory: &Path) -> Harness {
    HarnessBuilder::new(router().into_backend())
        .package_identity(IDENTITY)
        .data_directory(directory)
        .start()
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_is_empty_on_a_new_installation() {
    let directory = tempfile::tempdir().unwrap();
    let mut harness = start(directory.path()).await;

    let inactive = harness.request(LIST, empty()).await.unwrap_err();
    assert_eq!(inactive.code(), "package.not_active");

    harness.activate().await.unwrap();
    let listed = harness.request(LIST, empty()).await.unwrap();
    assert_eq!(listed, serde_json::json!({ "skillSets": [] }));
    assert!(directory.path().join(DATABASE_NAME).is_file());

    let unknown = harness
        .request("skillsets.unknown", empty())
        .await
        .unwrap_err();
    assert_eq!(unknown.code(), "package.unknown_operation");

    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_database_survives_a_new_process_generation() {
    let directory = tempfile::tempdir().unwrap();
    let mut first = start(directory.path()).await;
    first.activate().await.unwrap();
    first.shutdown().await.unwrap();

    let mut second = start(directory.path()).await;
    second.recover().await.unwrap();
    let listed = second.request(LIST, empty()).await.unwrap();
    assert_eq!(listed["skillSets"], serde_json::json!([]));
    second.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn activation_refuses_a_database_from_a_newer_version() {
    let directory = tempfile::tempdir().unwrap();
    rusqlite::Connection::open(directory.path().join(DATABASE_NAME))
        .unwrap()
        .pragma_update(None, "user_version", LATEST_SCHEMA_VERSION + 1)
        .unwrap();
    let mut harness = start(directory.path()).await;

    let refused = harness.activate().await.unwrap_err();
    assert_eq!(refused.code(), STORAGE_UNSUPPORTED);
    assert!(!refused.retryable());

    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_opens_a_confirmed_subscription() {
    let directory = tempfile::tempdir().unwrap();
    let mut harness = HarnessBuilder::new(router().into_backend())
        .package_identity(IDENTITY)
        .process_minor(1)
        .data_directory(directory.path())
        .start()
        .await;
    harness.activate().await.unwrap();

    let mut subscription = harness.subscribe_confirmed(CHANGED, empty()).await.unwrap();
    subscription.close().await;

    let Err(refused) = harness
        .subscribe_confirmed(CHANGED, serde_json::json!({ "unexpected": 1 }))
        .await
    else {
        panic!("a subscription with an unknown field must be refused");
    };
    assert_eq!(refused.code(), "package.invalid_payload");

    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ui_state_is_remembered_in_memory_and_never_persisted() {
    let directory = tempfile::tempdir().unwrap();
    let mut first = start(directory.path()).await;
    first.activate().await.unwrap();

    let empty_state = first.request(UI_STATE_GET, empty()).await.unwrap();
    assert_eq!(empty_state, serde_json::json!({ "state": null }));

    let state = serde_json::json!({
        "layout": { "skill-sets": { "width": 300, "collapsed": true } }
    });
    let stored = first
        .request(UI_STATE_PUT, serde_json::json!({ "state": state }))
        .await
        .unwrap();
    assert_eq!(stored, empty());
    let remembered = first.request(UI_STATE_GET, empty()).await.unwrap();
    assert_eq!(remembered["state"], state);

    let too_many: serde_json::Map<String, serde_json::Value> = (0..=MAX_LAYOUT_PANELS)
        .map(|index| {
            (
                format!("panel-{index}"),
                serde_json::json!({ "width": 200, "collapsed": false }),
            )
        })
        .collect();
    let refused = first
        .request(
            UI_STATE_PUT,
            serde_json::json!({ "state": { "layout": too_many } }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), UI_STATE_TOO_LARGE);
    assert!(!refused.retryable());
    first.shutdown().await.unwrap();

    // A new process generation starts from the UI's defaults: nothing was written to disk.
    let mut second = start(directory.path()).await;
    second.recover().await.unwrap();
    let fresh = second.request(UI_STATE_GET, empty()).await.unwrap();
    assert_eq!(fresh, serde_json::json!({ "state": null }));
    second.shutdown().await.unwrap();
}

#[test]
fn router_matches_the_ui_contract() {
    assert_router_matches_contract(
        &router().operations(),
        include_str!("../../ui-contract.json"),
    );
}
