//! Two Installations in one scripted Workspace (plan decision D5): A shares and publishes, B
//! sees the skill set, joins it into an empty folder and gets the files with their executable
//! flags, and publishing from a stale base is refused.

mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::{Node, World, create, skill_set_folder};

const ANA: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const BEN: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn data(root: &Path, name: &str) -> std::path::PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn idle(got: &Value) -> bool {
    got["sharing"]["publication"].is_null()
}

async fn list(node: &mut Node) -> Vec<Value> {
    node.request("skillsets.list", json!({})).await.unwrap()["skillSets"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_shares_and_publishes_and_b_joins_into_an_empty_folder() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    world.person(ANA, "Ana");
    world.person(BEN, "Ben");
    let mut a = Node::start(&world, ANA, &data(dir.path(), "a-data")).await;
    let mut b = Node::start(&world, BEN, &data(dir.path(), "b-data")).await;
    a.sync(&world).await;
    b.sync(&world).await;

    // A shares a private skill set.
    let a_folder = dir.path().join("a-kit");
    skill_set_folder(&a_folder, "Kit");
    let id = create(&mut a, &a_folder).await;
    a.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    a.until(&id, "the share", idle).await;
    a.sync(&world).await;
    b.sync(&world).await;
    let shared = a
        .until(&id, "A to see revision 1", |got| {
            got["sharing"]["state"] == "shared" && got["sharing"]["onLatest"] == true
        })
        .await;
    assert_eq!(shared["sharing"]["latest"]["number"], 1);

    // B sees it as available, by its name from the revision.
    let listed = loop {
        let listed = list(&mut b).await;
        if !listed.is_empty() {
            break listed;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["name"], "Kit");
    assert_eq!(listed[0]["sharing"], "available");
    assert_eq!(listed[0]["revision"], 1);
    assert_eq!(listed[0]["folder"], Value::Null);
    let available = b.get(&id).await;
    assert_eq!(available["sharing"]["state"], "available");
    assert_eq!(available["sharing"]["latest"]["publisher"], "Ana");

    // A folder that holds anything is refused.
    let full = dir.path().join("b-full");
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("keep.txt"), "mine").unwrap();
    let refused = b
        .request(
            "skillset.join.preview",
            json!({ "skillSetId": id, "path": full.to_string_lossy() }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "skillsets.mapping_refused");
    assert_eq!(refused.details()["reason"], "not_empty");

    // The review lists the files and marks the scripts.
    let b_folder = dir.path().join("b-kit");
    let review = b
        .request(
            "skillset.join.preview",
            json!({ "skillSetId": id, "path": b_folder.to_string_lossy() }),
        )
        .await
        .unwrap()["review"]
        .clone();
    assert_eq!(review["folderExists"], false);
    assert_eq!(review["number"], 1);
    let files: Vec<(String, bool, bool)> = review["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["script"].as_bool().unwrap(),
                file["executable"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        files,
        vec![
            ("README.md".to_owned(), false, false),
            ("install".to_owned(), true, cfg!(unix)),
            ("skills/plan/SKILL.md".to_owned(), false, false),
            ("skills/plan/scripts/cli.mjs".to_owned(), true, false),
            ("skillset.json".to_owned(), false, false),
        ]
    );
    assert_eq!(review["scripts"], 2);

    // Joining downloads, checks and writes the files, keeping the executable flag.
    b.request(
        "skillset.join",
        json!({
            "skillSetId": id,
            "path": b_folder.to_string_lossy(),
            "revisionId": review["revisionId"],
        }),
    )
    .await
    .unwrap();
    let joined = b
        .until(&id, "the join", |got| {
            got["sharing"]["state"] == "shared" && got["sharing"]["join"].is_null()
        })
        .await;
    assert_eq!(joined["sharing"]["onLatest"], true);
    assert_eq!(joined["skillSet"]["name"], "Kit");
    for path in [
        "README.md",
        "install",
        "skills/plan/SKILL.md",
        "skills/plan/scripts/cli.mjs",
        "skillset.json",
    ] {
        assert_eq!(
            std::fs::read(b_folder.join(path)).unwrap(),
            std::fs::read(a_folder.join(path)).unwrap(),
            "{path}"
        );
    }
    #[cfg(unix)]
    {
        assert!(support::executable(&b_folder.join("install")));
        assert!(!support::executable(&b_folder.join("README.md")));
    }
    assert!(
        b.blob_calls("prefer_fetch")
            .iter()
            .chain(b.blob_calls("retain").iter())
            .any(|call| call["owner"].as_str().unwrap().starts_with("revision:"))
    );
    let listed = list(&mut b).await;
    assert_eq!(listed[0]["sharing"], "shared");
    assert_eq!(listed[0]["joining"], false);

    // Nothing changed on A: nothing to publish.
    assert_eq!(
        a.request(
            "skillset.publish",
            json!({ "skillSetId": id, "summary": "No change" })
        )
        .await
        .unwrap_err()
        .code(),
        "skillsets.nothing_to_publish"
    );

    // A publishes revision 2 on revision 1.
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nClearer.\n").unwrap();
    a.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": "Clearer README" }),
    )
    .await
    .unwrap();
    a.until(&id, "the publish", idle).await;
    a.sync(&world).await;
    b.sync(&world).await;
    a.until(&id, "A on revision 2", |got| {
        got["sharing"]["latest"]["number"] == 2 && got["sharing"]["onLatest"] == true
    })
    .await;

    // B's copy is based on revision 1, so B cannot publish until it takes revision 2.
    let stale = b
        .until(&id, "B to know revision 2", |got| {
            got["sharing"]["latest"]["number"] == 2
        })
        .await;
    assert_eq!(stale["sharing"]["onLatest"], false);
    assert_eq!(stale["sharing"]["baseNumber"], 1);
    std::fs::write(b_folder.join("README.md"), "# Kit\n\nMine.\n").unwrap();
    let refused = b
        .request(
            "skillset.publish",
            json!({ "skillSetId": id, "summary": "From a stale base" }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "skillsets.not_on_latest");
    assert_eq!(refused.details()["latestNumber"], 2);
    assert_eq!(refused.details()["baseNumber"], 1);

    // Both see the same revisions, with publisher, time sent, summary and script changes.
    for node in [&mut a, &mut b] {
        let revisions = node
            .request("skillset.revisions", json!({ "skillSetId": id }))
            .await
            .unwrap()["revisions"]
            .clone();
        let revisions = revisions.as_array().unwrap();
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[0]["number"], 2);
        assert_eq!(revisions[0]["summary"], "Clearer README");
        assert_eq!(revisions[0]["publisher"], "Ana");
        assert_eq!(revisions[0]["changesScripts"], false);
        assert_eq!(revisions[0]["signed"], true);
        assert_eq!(revisions[0]["latest"], true);
        assert_eq!(revisions[0]["parentId"], revisions[1]["revisionId"]);
        assert_eq!(revisions[1]["number"], 1);
        assert_eq!(revisions[1]["changesScripts"], true);
        assert!(revisions[1]["sentAt"].as_u64().unwrap() > 1_700_000_000_000);
        assert!(revisions[0]["sentAt"].as_u64() >= revisions[1]["sentAt"].as_u64());
    }

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn a_join_reports_waiting_for_the_key_and_a_missing_peer() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    world.person(ANA, "Ana");
    world.person(BEN, "Ben");
    let mut a = Node::start(&world, ANA, &data(dir.path(), "a-data")).await;
    let mut b = Node::start(&world, BEN, &data(dir.path(), "b-data")).await;
    a.sync(&world).await;
    let a_folder = dir.path().join("a-kit");
    skill_set_folder(&a_folder, "Kit");
    let id = create(&mut a, &a_folder).await;
    a.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    a.until(&id, "the share", idle).await;
    b.sync(&world).await;
    b.until(&id, "B to see it", |got| {
        got["sharing"]["state"] == "available"
    })
    .await;

    world.faults.lock().unwrap().blob_state = Some("waiting_for_key".to_owned());
    let b_folder = dir.path().join("b-kit");
    std::fs::create_dir_all(&b_folder).unwrap();
    let review = b
        .request(
            "skillset.join.preview",
            json!({ "skillSetId": id, "path": b_folder.to_string_lossy() }),
        )
        .await
        .unwrap()["review"]
        .clone();
    assert_eq!(review["folderExists"], true);
    b.request(
        "skillset.join",
        json!({ "skillSetId": id, "path": b_folder.to_string_lossy(), "revisionId": review["revisionId"] }),
    )
    .await
    .unwrap();
    b.until(&id, "waiting for the key", |got| {
        got["sharing"]["join"]["progress"] == "waiting_for_key"
    })
    .await;
    world.faults.lock().unwrap().blob_state = Some("unavailable".to_owned());
    b.until(&id, "no peer", |got| {
        got["sharing"]["join"]["progress"] == "unavailable"
    })
    .await;
    assert_eq!(list(&mut b).await[0]["joining"], true);
    assert!(std::fs::read_dir(&b_folder).unwrap().next().is_none());
    world.faults.lock().unwrap().blob_state = None;
    b.until(&id, "the join", |got| got["sharing"]["state"] == "shared")
        .await;
    assert!(b_folder.join("skillset.json").is_file());

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}
