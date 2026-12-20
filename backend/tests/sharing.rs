//! Sharing through scripted capabilities: the publication intent, its recovery from faults, and
//! the Workspace creator condition.

mod support;

use serde_json::{Value, json};
use support::{Node, World, create, skill_set_folder};

const ANA: &str = "1111111111111111111111111111111111111111111111111111111111111111";

fn publication(got: &Value) -> &Value {
    &got["sharing"]["publication"]
}

fn shared(got: &Value) -> bool {
    got["sharing"]["state"] == "shared" && publication(got).is_null()
}

async fn setup(world: &std::sync::Arc<World>, dir: &std::path::Path) -> (Node, String) {
    world.person(ANA, "Ana");
    let folder = dir.join("kit");
    skill_set_folder(&folder, "Kit");
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut node = Node::start(world, ANA, &data).await;
    let id = create(&mut node, &folder).await;
    (node, id)
}

#[tokio::test]
async fn nothing_is_appended_before_a_qualified_replay() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    node.until(&id, "the capture to be ready", |got| {
        publication(got)["state"] == "ready"
    })
    .await;
    assert_eq!(node.log_calls("append"), 0);
    assert_eq!(world.record_count(), 0);
    // Files were put under the operation owner meanwhile.
    let puts = node.blob_calls("put");
    assert_eq!(puts.len(), 5, "one put per distinct file");
    let owner = puts[0]["owner"].as_str().unwrap().to_owned();
    assert!(owner.starts_with("publication:"));

    node.sync(&world).await;
    node.until(&id, "the share to commit", |got| {
        got["sharing"]["publication"].is_null()
    })
    .await;
    assert_eq!(world.record_count(), 1);
    node.sync(&world).await;
    let got = node.until(&id, "the revision to be shown", shared).await;
    assert_eq!(got["sharing"]["latest"]["number"], 1);
    assert_eq!(got["sharing"]["latest"]["publisher"], "Ana");
    assert_eq!(got["sharing"]["onLatest"], true);
    let record = world.records.lock().unwrap()[0]["recordId"].clone();
    assert!(
        node.blob_calls("retain")
            .iter()
            .any(|call| call["owner"] == format!("revision:{}", record.as_str().unwrap()))
    );
    assert!(
        node.blob_calls("release")
            .iter()
            .any(|call| call["owner"] == owner)
    );
    // The captured copies are gone once the operation is complete.
    assert!(
        std::fs::read_dir(dir.path().join("data/content/sha256"))
            .unwrap()
            .next()
            .is_none()
    );
    assert_eq!(
        node.request("skillset.share", json!({ "skillSetId": id }))
            .await
            .unwrap_err()
            .code(),
        "skillsets.already_shared"
    );
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn an_uncertain_append_waits_for_replay_and_recovers_one_operation() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    world.faults.lock().unwrap().reply_lost = true;
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    let got = node
        .until(&id, "the lost reply", |got| {
            publication(got)["state"] == "admitted"
                && publication(got)["errorCode"] == "outcome_unknown"
        })
        .await;
    assert_eq!(world.record_count(), 1, "the record reached the log");
    assert_eq!(
        node.request("skillset.share", json!({ "skillSetId": id }))
            .await
            .unwrap_err()
            .code(),
        "skillsets.publication_pending"
    );
    assert_eq!(
        node.request("skillset.publication.cancel", json!({ "skillSetId": id }))
            .await
            .unwrap_err()
            .code(),
        "skillsets.publication_in_progress"
    );
    // The same generation never offers it again, however often the loop runs.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(node.log_calls("append"), 1);
    let operation = publication(&got)["operationId"].clone();

    // A restart: the replay shows the record, so the operation completes without a second append.
    node.harness.dispose().await.unwrap();
    drop(node);
    let mut node = Node::start(&world, ANA, &dir.path().join("data")).await;
    let pending = node.get(&id).await;
    assert_eq!(publication(&pending)["operationId"], operation);
    node.sync(&world).await;
    let got = node.until(&id, "the recovered share", shared).await;
    assert_eq!(world.record_count(), 1);
    assert_eq!(node.log_calls("append"), 0);
    assert_eq!(got["sharing"]["onLatest"], true);
    assert!(
        node.blob_calls("release")
            .iter()
            .any(|call| call["owner"] == format!("publication:{}", operation.as_str().unwrap()))
    );
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn a_lost_reply_is_settled_by_live_delivery_in_the_same_generation() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    world.faults.lock().unwrap().reply_lost = true;
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    node.until(&id, "the lost reply", |got| {
        publication(got)["errorCode"] == "outcome_unknown"
    })
    .await;
    node.sync(&world).await;
    node.until(&id, "the share", shared).await;
    assert_eq!(world.record_count(), 1);
    assert_eq!(node.log_calls("append"), 1);
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn failed_puts_are_retried_and_the_operation_owner_is_released() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    world.faults.lock().unwrap().failing_puts = 2;
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    node.until(&id, "the share to commit", |got| publication(got).is_null())
        .await;
    assert_eq!(node.blob_calls("put").len(), 5 + 2);
    assert_eq!(world.record_count(), 1);
    let releases = node.blob_calls("release");
    assert_eq!(releases.len(), 1);
    assert!(
        releases[0]["owner"]
            .as_str()
            .unwrap()
            .starts_with("publication:")
    );
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn a_captured_publication_is_unaffected_by_later_edits() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    node.until(&id, "the capture", |got| {
        publication(got)["state"] == "ready"
    })
    .await;
    std::fs::write(dir.path().join("kit/README.md"), "# Changed later\n").unwrap();
    node.sync(&world).await;
    node.until(&id, "the share", |got| publication(got).is_null())
        .await;
    let readme = world
        .blobs
        .lock()
        .unwrap()
        .values()
        .any(|bytes| bytes.as_slice() == b"# Kit\n");
    assert!(readme, "the captured README was shared, not the later edit");
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn sharing_waits_for_the_workspace_creator_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    // No Content Key yet: the blob store cannot seal, and the log waits for history access.
    world.faults.lock().unwrap().put_error = Some("capability_unavailable".to_owned());
    node.availability("waiting_for_history_access").await;
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    let got = node
        .until(&id, "the creator condition", |got| {
            publication(got)["waitingForCreator"] == true
        })
        .await;
    assert_eq!(publication(&got)["errorCode"], "capability_unavailable");
    assert_eq!(got["sharing"]["state"], "private");
    // The private skill set keeps working.
    assert_eq!(got["skillSet"]["readme"]["markdown"], "# Kit\n");
    node.request("skillset.files", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(world.record_count(), 0);

    // The creator installs the Package: the key exists, and sharing completes by itself.
    world.faults.lock().unwrap().put_error = None;
    node.availability("current").await;
    node.until(&id, "the share", |got| publication(got).is_null())
        .await;
    assert_eq!(world.record_count(), 1);
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn an_append_refused_for_the_missing_key_is_the_creator_condition_too() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    world.faults.lock().unwrap().append_error = Some("capability_unavailable".to_owned());
    node.availability("waiting_for_history_access").await;
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    let got = node
        .until(&id, "the creator condition", |got| {
            publication(got)["waitingForCreator"] == true
        })
        .await;
    // A refused append appended nothing, so the intent is ready to be offered again.
    assert_eq!(publication(&got)["state"], "ready");
    // The same refusal while the log is current is not the creator condition.
    node.availability("current").await;
    node.until(&id, "an ordinary error", |got| {
        publication(got)["waitingForCreator"] == false
            && publication(got)["errorCode"] == "capability_unavailable"
    })
    .await;
    // Sharing that waits can be given up; the skill set stays private.
    node.request("skillset.publication.cancel", json!({ "skillSetId": id }))
        .await
        .ok();
    world.faults.lock().unwrap().append_error = None;
    let got = node
        .until(&id, "the cancelled share", |got| publication(got).is_null())
        .await;
    assert_eq!(got["sharing"]["state"], "private");
    node.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn an_agent_revision_is_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut node, id) = setup(&world, dir.path()).await;
    world.agent(ANA);
    node.sync(&world).await;
    node.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    node.until(&id, "the append", |got| publication(got).is_null())
        .await;
    node.sync(&world).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let got = node.get(&id).await;
    assert_eq!(got["sharing"]["state"], "private", "{got:#}");
    let revisions = node
        .request("skillset.revisions", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(revisions["revisions"], json!([]));
    node.harness.dispose().await.unwrap();
}
