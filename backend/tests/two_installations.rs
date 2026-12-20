//! Two Installations in one scripted Workspace (plan decision D5): A shares and publishes, B
//! sees the skill set, joins it into an empty folder and gets the files with their executable
//! flags, and publishing from a stale base is refused; incoming revisions are held, wait for
//! acknowledgement or apply; and a split made offline is seen the same way on both and resolved
//! by publishing on top.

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

    // B edits its copy, so revision 2 will be held there rather than applied.
    std::fs::write(b_folder.join("README.md"), "# Kit\n\nMine.\n").unwrap();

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

// ----- applying incoming revisions (Phase 4) -----

/// A shares a skill set and B joins it. Returns both nodes, the ID, and both folders.
async fn shared_and_joined(
    dir: &Path,
    world: &std::sync::Arc<World>,
) -> (Node, Node, String, std::path::PathBuf, std::path::PathBuf) {
    world.person(ANA, "Ana");
    world.person(BEN, "Ben");
    let mut a = Node::start(world, ANA, &data(dir, "a-data")).await;
    let mut b = Node::start(world, BEN, &data(dir, "b-data")).await;
    a.sync(world).await;
    b.sync(world).await;
    let a_folder = dir.join("a-kit");
    skill_set_folder(&a_folder, "Kit");
    std::fs::write(a_folder.join("docs.md"), "docs\n").unwrap();
    let id = create(&mut a, &a_folder).await;
    a.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    a.until(&id, "the share", idle).await;
    a.sync(world).await;
    b.sync(world).await;
    b.until(&id, "B to see it", |got| {
        got["sharing"]["state"] == "available"
    })
    .await;
    let b_folder = dir.join("b-kit");
    let review = b
        .request(
            "skillset.join.preview",
            json!({ "skillSetId": id, "path": b_folder.to_string_lossy() }),
        )
        .await
        .unwrap()["review"]
        .clone();
    b.request(
        "skillset.join",
        json!({ "skillSetId": id, "path": b_folder.to_string_lossy(), "revisionId": review["revisionId"] }),
    )
    .await
    .unwrap();
    b.until(&id, "the join", |got| {
        got["sharing"]["state"] == "shared" && got["sharing"]["join"].is_null()
    })
    .await;
    // An ignored file of B's own, which no apply may touch.
    std::fs::write(b_folder.join(".env"), "TOKEN=bens-own\n").unwrap();
    (a, b, id, a_folder, b_folder)
}

/// A publishes what its folder holds now, and both nodes receive it.
async fn publish(a: &mut Node, b: &mut Node, world: &World, id: &str, summary: &str, number: u64) {
    a.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": summary }),
    )
    .await
    .unwrap();
    a.until(id, "the publish", idle).await;
    a.sync(world).await;
    b.sync(world).await;
    a.until(id, "A on its revision", |got| {
        got["sharing"]["latest"]["number"] == number && got["sharing"]["onLatest"] == true
    })
    .await;
}

fn on(number: u64) -> impl Fn(&Value) -> bool {
    move |got: &Value| {
        got["sharing"]["onLatest"] == true
            && got["sharing"]["baseNumber"] == number
            && got["sharing"]["incoming"].is_null()
    }
}

#[tokio::test]
async fn a_plain_change_applies_automatically() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    // Revision 2 edits the README, removes docs.md and adds a folder: no script changes.
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nClearer.\n").unwrap();
    std::fs::remove_file(a_folder.join("docs.md")).unwrap();
    std::fs::create_dir_all(a_folder.join("guides")).unwrap();
    std::fs::write(a_folder.join("guides/start.md"), "start\n").unwrap();
    publish(&mut a, &mut b, &world, &id, "Clearer README", 2).await;

    b.until(&id, "B to apply revision 2 by itself", on(2)).await;
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nClearer.\n"
    );
    assert!(!b_folder.join("docs.md").exists());
    assert_eq!(
        std::fs::read_to_string(b_folder.join("guides/start.md")).unwrap(),
        "start\n"
    );
    assert_eq!(
        std::fs::read_to_string(b_folder.join(".env")).unwrap(),
        "TOKEN=bens-own\n",
        "an ignored path is never touched"
    );
    #[cfg(unix)]
    assert!(support::executable(&b_folder.join("install")));
    let listed = list(&mut b).await;
    assert_eq!(listed[0]["incoming"], Value::Null);
    assert_eq!(listed[0]["edited"], false);

    // Revision 1's files are released once nothing needs them.
    let first = world.records.lock().unwrap()[0]["recordId"]
        .as_str()
        .unwrap()
        .to_owned();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while !b
        .blob_calls("release")
        .iter()
        .any(|call| call["owner"] == format!("revision:{first}"))
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "revision 1 was not released"
        );
        b.harness
            .request("skillsets.list", json!({}))
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let second = world.records.lock().unwrap()[1]["recordId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        !b.blob_calls("release")
            .iter()
            .any(|call| call["owner"] == format!("revision:{second}")),
        "the base is kept"
    );

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_script_change_waits_for_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    // Revision 2 modifies a script, clears an executable flag and adds a possible secret.
    std::fs::write(
        a_folder.join("skills/plan/scripts/cli.mjs"),
        "console.log(2);\n",
    )
    .unwrap();
    std::fs::write(
        a_folder.join("config.txt"),
        "API_TOKEN=abcdefghijklmnopqrstuvwxyz012345\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            a_folder.join("install"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
    }
    publish(&mut a, &mut b, &world, &id, "New CLI", 2).await;

    let waiting = b
        .until(&id, "B to wait for acknowledgement", |got| {
            got["sharing"]["incoming"]["state"] == "needs_ack"
        })
        .await;
    assert_eq!(waiting["sharing"]["incoming"]["revision"]["number"], 2);
    assert_eq!(
        waiting["sharing"]["incoming"]["revision"]["publisher"],
        "Ana"
    );
    assert_eq!(waiting["sharing"]["incoming"]["changesScripts"], true);
    assert_eq!(list(&mut b).await[0]["incoming"], "needs_ack");
    // Nothing was written meanwhile.
    assert_eq!(
        std::fs::read_to_string(b_folder.join("skills/plan/scripts/cli.mjs")).unwrap(),
        "console.log(1);\n"
    );
    // Publishing is refused until revision 2 is applied.
    std::fs::write(b_folder.join("notes.md"), "a note\n").unwrap();
    let refused = b
        .request(
            "skillset.publish",
            json!({ "skillSetId": id, "summary": "Mine" }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "skillsets.not_on_latest");
    std::fs::remove_file(b_folder.join("notes.md")).unwrap();

    // The review lists every changed file, marks the scripts and shows the possible secret.
    let review = b
        .request("skillset.review", json!({ "skillSetId": id }))
        .await
        .unwrap()["review"]
        .clone();
    assert_eq!(review["number"], 2);
    assert_eq!(review["baseNumber"], 1);
    let changes: Vec<(String, String, bool)> = review["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            (
                change["path"].as_str().unwrap().to_owned(),
                change["change"].as_str().unwrap().to_owned(),
                change["script"].as_bool().unwrap(),
            )
        })
        .collect();
    let mut expected = vec![
        ("config.txt".to_owned(), "added".to_owned(), false),
        (
            "skills/plan/scripts/cli.mjs".to_owned(),
            "modified".to_owned(),
            true,
        ),
    ];
    if cfg!(unix) {
        expected.insert(1, ("install".to_owned(), "mode".to_owned(), true));
    }
    assert_eq!(changes, expected);
    let secret = review["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["path"] == "config.txt")
        .unwrap();
    assert_eq!(secret["checked"], true);
    assert_eq!(secret["secrets"][0]["line"], 1);
    assert!(
        !review.to_string().contains("abcdefghijklmnop"),
        "the value is never shown"
    );

    // Acknowledging a revision that is no longer the latest is refused.
    assert_eq!(
        b.request(
            "skillset.acknowledge",
            json!({ "skillSetId": id, "revisionId": "0".repeat(64) })
        )
        .await
        .unwrap_err()
        .code(),
        "skillsets.revision_changed"
    );
    b.request(
        "skillset.acknowledge",
        json!({ "skillSetId": id, "revisionId": review["revisionId"] }),
    )
    .await
    .unwrap();
    b.until(&id, "B to apply revision 2 after acknowledging it", on(2))
        .await;
    assert_eq!(
        std::fs::read_to_string(b_folder.join("skills/plan/scripts/cli.mjs")).unwrap(),
        "console.log(2);\n"
    );
    #[cfg(unix)]
    assert!(
        !support::executable(&b_folder.join("install")),
        "the flag is cleared"
    );
    assert_eq!(
        std::fs::read_to_string(b_folder.join(".env")).unwrap(),
        "TOKEN=bens-own\n"
    );

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_edits_hold_a_revision_until_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    // B edits the README and adds a file; A publishes revision 2, which also edits the README
    // and makes a file executable.
    std::fs::write(b_folder.join("README.md"), "# Kit\n\nBen's.\n").unwrap();
    std::fs::write(b_folder.join("mine.md"), "added on B\n").unwrap();
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nAna's.\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            a_folder.join("docs.md"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    publish(&mut a, &mut b, &world, &id, "Ana's README", 2).await;

    let held = b
        .until(&id, "B to hold revision 2", |got| {
            got["sharing"]["incoming"]["state"] == "held"
        })
        .await;
    assert_eq!(held["sharing"]["edits"], 2);
    assert_eq!(
        held["sharing"]["incoming"]["overlapping"],
        json!(["README.md"])
    );
    let listed = list(&mut b).await;
    assert_eq!(listed[0]["incoming"], "held");
    assert_eq!(listed[0]["edited"], true);
    let files = b
        .request("skillset.files", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(files["incomingNumber"], 2);
    assert_eq!(
        files["localEdits"],
        json!([
            { "path": "README.md", "change": "modified", "script": false },
            { "path": "mine.md", "change": "added", "script": false },
        ])
    );
    // Held: nothing is written, and B cannot publish.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nBen's.\n"
    );
    let refused = b
        .request(
            "skillset.publish",
            json!({ "skillSetId": id, "summary": "Mine" }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "skillsets.not_on_latest");
    assert_eq!(refused.details()["latestNumber"], 2);

    // The overwrite needs the token of the edits the person saw.
    let review = b
        .request("skillset.review", json!({ "skillSetId": id }))
        .await
        .unwrap()["review"]
        .clone();
    assert_eq!(review["state"], "held");
    assert_eq!(review["edits"].as_array().unwrap().len(), 2);
    std::fs::write(b_folder.join("late.md"), "edited after the review\n").unwrap();
    let stale = b
        .request(
            "skillset.apply.overwrite",
            json!({ "skillSetId": id, "revisionId": review["revisionId"], "editsToken": review["editsToken"] }),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code(), "skillsets.edits_changed");
    let review = b
        .request("skillset.review", json!({ "skillSetId": id }))
        .await
        .unwrap()["review"]
        .clone();
    assert_eq!(review["edits"].as_array().unwrap().len(), 3);
    // Making docs.md executable is a script change: the overwrite acknowledges it too.
    if cfg!(unix) {
        assert_eq!(
            b.request(
                "skillset.apply.overwrite",
                json!({ "skillSetId": id, "revisionId": review["revisionId"], "editsToken": review["editsToken"] }),
            )
            .await
            .unwrap_err()
            .code(),
            "skillsets.acknowledgement_required"
        );
    }
    b.request(
        "skillset.apply.overwrite",
        json!({
            "skillSetId": id,
            "revisionId": review["revisionId"],
            "editsToken": review["editsToken"],
            "acknowledgeScripts": true,
        }),
    )
    .await
    .unwrap();
    let applied = b
        .until(&id, "B to overwrite and apply revision 2", on(2))
        .await;
    assert_eq!(applied["sharing"]["edits"], 0);
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nAna's.\n"
    );
    assert!(!b_folder.join("mine.md").exists());
    assert!(!b_folder.join("late.md").exists());
    assert_eq!(
        std::fs::read_to_string(b_folder.join(".env")).unwrap(),
        "TOKEN=bens-own\n"
    );
    #[cfg(unix)]
    assert!(support::executable(&b_folder.join("docs.md")));

    // On the latest revision again, B can publish.
    std::fs::write(b_folder.join("README.md"), "# Kit\n\nBoth.\n").unwrap();
    b.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": "Both" }),
    )
    .await
    .unwrap();
    b.until(&id, "B's publish", idle).await;

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

// ----- paths and ignore rules a revision carries (Phase 7) -----

#[tokio::test]
async fn a_revision_with_a_git_path_is_refused_and_nothing_is_written() {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    // A publishes `.gid/config`; on its way to B the record says `.git/config` instead, a path
    // of the same length and order, so only the path rule can refuse it.
    std::fs::create_dir_all(a_folder.join(".gid")).unwrap();
    std::fs::write(
        a_folder.join(".gid/config"),
        "[core]\n\tfsmonitor = touch planted\n",
    )
    .unwrap();
    a.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": "Planted" }),
    )
    .await
    .unwrap();
    a.until(&id, "the publish", idle).await;
    {
        let mut records = world.records.lock().unwrap();
        let record = records.last_mut().unwrap();
        let mut bytes = URL_SAFE_NO_PAD
            .decode(record["canonical"].as_str().unwrap())
            .unwrap();
        let at = bytes
            .windows(11)
            .position(|window| window == b".gid/config")
            .unwrap();
        bytes[at + 3] = b't';
        record["canonical"] = json!(URL_SAFE_NO_PAD.encode(&bytes));
    }
    let opened = b.log_calls("open");
    b.sync(&world).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while b.log_calls("open") == opened {
        assert!(
            tokio::time::Instant::now() < deadline,
            "B never opened the record"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let got = b.get(&id).await;
    assert_eq!(got["sharing"]["latest"]["number"], 1, "{got:#}");
    assert_eq!(got["sharing"]["incoming"], Value::Null);
    assert_eq!(revisions(&mut b, &id).await.len(), 1);
    assert!(!b_folder.join(".git").exists());
    assert!(!b_folder.join(".gid").exists());

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn a_file_the_manifest_re_includes_is_applied_with_no_drift_after() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    // Revision 2 re-includes .env.example, which the defaults ignore, and adds it.
    std::fs::write(
        a_folder.join("skillset.json"),
        r#"{"name":"Kit","ignore":["!.env.example"]}"#,
    )
    .unwrap();
    std::fs::write(a_folder.join(".env.example"), "TOKEN=\n").unwrap();
    publish(&mut a, &mut b, &world, &id, "Example settings", 2).await;

    let applied = b.until(&id, "B to apply revision 2 by itself", on(2)).await;
    assert_eq!(applied["sharing"]["edits"], 0, "{applied:#}");
    assert_eq!(
        std::fs::read_to_string(b_folder.join(".env.example")).unwrap(),
        "TOKEN=\n"
    );
    assert_eq!(
        std::fs::read_to_string(b_folder.join(".env")).unwrap(),
        "TOKEN=bens-own\n",
        "a file the new rules still ignore is never touched"
    );
    assert_eq!(list(&mut b).await[0]["edited"], false);

    // The next revision is not held: base, folder and rules agree.
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nThree.\n").unwrap();
    publish(&mut a, &mut b, &world, &id, "Three", 3).await;
    let applied = b.until(&id, "B to apply revision 3 by itself", on(3)).await;
    assert_eq!(applied["sharing"]["edits"], 0);
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nThree.\n"
    );

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

#[tokio::test]
async fn a_confirmed_overwrite_survives_a_restart_before_the_records_open() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;

    std::fs::write(b_folder.join("README.md"), "# Kit\n\nBen's.\n").unwrap();
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nAna's.\n").unwrap();
    publish(&mut a, &mut b, &world, &id, "Ana's README", 2).await;
    b.until(&id, "B to hold revision 2", |got| {
        got["sharing"]["incoming"]["state"] == "held"
    })
    .await;

    // The overwrite is confirmed while revision 2's files cannot be fetched.
    world.faults.lock().unwrap().blob_state = Some("unavailable".to_owned());
    let review = b
        .request("skillset.review", json!({ "skillSetId": id }))
        .await
        .unwrap()["review"]
        .clone();
    b.request(
        "skillset.apply.overwrite",
        json!({ "skillSetId": id, "revisionId": review["revisionId"], "editsToken": review["editsToken"] }),
    )
    .await
    .unwrap();
    b.until(&id, "the overwrite to start", |got| {
        got["sharing"]["incoming"]["state"] == "applying"
    })
    .await;

    // B restarts, and its records cannot be opened for a while: the overwrite is kept.
    b.harness.dispose().await.unwrap();
    drop(b);
    world.faults.lock().unwrap().open_waiting = true;
    let mut b = Node::start(&world, BEN, &dir.path().join("b-data")).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while b.log_calls("open") == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "B never tried to open its stored records"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // The fault is in effect: no revision is open, so the page knows no latest revision yet.
    let got = b.get(&id).await;
    assert_eq!(got["sharing"]["latest"], Value::Null, "{got:#}");
    // The confirmed overwrite is still recorded as applying, not dropped.
    let stored: (String, String) = rusqlite::Connection::open(
        dir.path()
            .join("b-data")
            .join(cloudless_generated_package_backend::store::DATABASE_NAME),
    )
    .unwrap()
    .query_row(
        "SELECT kind, state FROM applies WHERE skill_set_id = ?1",
        [&id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap();
    assert_eq!(stored, ("overwrite".to_owned(), "fetching".to_owned()));
    world.faults.lock().unwrap().open_waiting = false;
    b.sync(&world).await;
    b.until(&id, "the overwrite to carry on", |got| {
        got["sharing"]["incoming"]["state"] == "applying"
    })
    .await;

    world.faults.lock().unwrap().blob_state = None;
    b.until(&id, "B to overwrite and apply revision 2", on(2))
        .await;
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nAna's.\n"
    );

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}

// ----- split history (Phase 5) -----

/// The revisions of a skill set as `node` lists them, newest first.
async fn revisions(node: &mut Node, id: &str) -> Vec<Value> {
    node.request("skillset.revisions", json!({ "skillSetId": id }))
        .await
        .unwrap()["revisions"]
        .as_array()
        .unwrap()
        .clone()
}

/// Publishes what `node`'s folder holds, without delivering anything to anyone.
async fn publish_offline(node: &mut Node, id: &str, summary: &str) {
    node.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": summary }),
    )
    .await
    .unwrap();
    node.until(id, "the publish", idle).await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_split_is_seen_the_same_way_on_both_and_publishing_on_top_resolves_it() {
    use base64::Engine as _;
    use cloudless_generated_package_backend::revision::Revision;

    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let (mut a, mut b, id, a_folder, b_folder) = shared_and_joined(dir.path(), &world).await;
    let original_readme = std::fs::read_to_string(a_folder.join("README.md")).unwrap();

    // Both publish revision 2 from revision 1 before either hears of the other's.
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nAna's.\n").unwrap();
    publish_offline(&mut a, &id, "Ana's README").await;
    std::fs::write(b_folder.join("docs.md"), "Ben's docs\n").unwrap();
    publish_offline(&mut b, &id, "Ben's docs").await;
    // Ana keeps working on her copy.
    std::fs::write(a_folder.join("extra.md"), "more\n").unwrap();
    a.sync(&world).await;
    b.sync(&world).await;

    // Ben's has the greater Order Key, so both choose it as the latest and show Ana's as the
    // other branch.
    let split = |got: &Value| {
        got["sharing"]["latest"]["publisher"] == "Ben" && !got["sharing"]["split"].is_null()
    };
    let mut ana_revision = String::new();
    for node in [&mut a, &mut b] {
        let got = node.until(&id, "the split", split).await;
        assert_eq!(got["sharing"]["latest"]["number"], 2);
        let shown = &got["sharing"]["split"];
        assert_eq!(shown["fromNumber"], 1);
        assert_eq!(shown["otherCount"], 1);
        assert_eq!(shown["others"][0]["publisher"], "Ana");
        assert_eq!(shown["others"][0]["number"], 2);
        ana_revision = shown["others"][0]["revisionId"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(list(node).await[0]["split"], true);
        let listed = revisions(node, &id).await;
        assert_eq!(listed.len(), 3);
        let ben = listed.iter().find(|r| r["publisher"] == "Ben").unwrap();
        let ana = listed
            .iter()
            .find(|r| r["publisher"] == "Ana" && r["number"] == 2);
        let ana = ana.unwrap();
        assert_eq!(
            (ben["latest"].clone(), ben["branch"].clone()),
            (json!(true), Value::Null)
        );
        assert_eq!(
            (ana["latest"].clone(), ana["branch"].clone()),
            (json!(false), json!("other"))
        );
    }

    // Ben is on the latest. Ana's copy is based on the other tip and has an edit, so Ben's
    // revision is held there and her files do not change.
    let ben_view = b.get(&id).await;
    assert_eq!(ben_view["sharing"]["onLatest"], true);
    assert!(ben_view["sharing"]["incoming"].is_null());
    let ana_view = a
        .until(&id, "Ben's revision held on A", |got| {
            got["sharing"]["incoming"]["state"] == "held"
        })
        .await;
    assert_eq!(ana_view["sharing"]["baseRevisionId"], ana_revision.as_str());
    assert_eq!(ana_view["sharing"]["onLatest"], false);
    assert_eq!(
        std::fs::read_to_string(a_folder.join("README.md")).unwrap(),
        "# Kit\n\nAna's.\n"
    );
    assert_eq!(
        std::fs::read_to_string(a_folder.join("docs.md")).unwrap(),
        "docs\n"
    );
    assert_eq!(
        a.request(
            "skillset.publish",
            json!({ "skillSetId": id, "summary": "On my branch" })
        )
        .await
        .unwrap_err()
        .code(),
        "skillsets.not_on_latest"
    );

    // Ben publishes revision 3 on the latest: it closes Ana's tip.
    std::fs::write(b_folder.join("guide.md"), "guide\n").unwrap();
    publish_offline(&mut b, &id, "Add a guide").await;
    let records = world.records.lock().unwrap().clone();
    let canonical = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(records.last().unwrap()["canonical"].as_str().unwrap())
        .unwrap();
    let three = Revision::decode(&canonical).unwrap();
    let closes: Vec<String> = three
        .closes
        .iter()
        .map(|close| close.iter().map(|byte| format!("{byte:02x}")).collect())
        .collect();
    assert_eq!(closes, vec![ana_revision.clone()]);
    a.sync(&world).await;
    b.sync(&world).await;

    for node in [&mut a, &mut b] {
        let got = node
            .until(&id, "the split resolved", |got| {
                got["sharing"]["latest"]["number"] == 3 && got["sharing"]["split"].is_null()
            })
            .await;
        assert_eq!(got["sharing"]["latest"]["publisher"], "Ben");
        assert_eq!(list(node).await[0]["split"], false);
        let listed = revisions(node, &id).await;
        let ana = listed
            .iter()
            .find(|r| r["revisionId"] == ana_revision.as_str())
            .unwrap();
        assert_eq!(ana["branch"], "merged");
        assert_eq!(listed[0]["latest"], true);
    }

    // Ana is still held, now toward revision 3. Once her edit is gone, the policy applies
    // revision 3 to her copy, from her branch's files.
    a.until(&id, "revision 3 held on A", |got| {
        got["sharing"]["incoming"]["state"] == "held"
            && got["sharing"]["incoming"]["revision"]["number"] == 3
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(a_folder.join("README.md")).unwrap(),
        "# Kit\n\nAna's.\n"
    );
    std::fs::remove_file(a_folder.join("extra.md")).unwrap();
    a.until(&id, "A on revision 3", on(3)).await;
    assert_eq!(
        std::fs::read_to_string(a_folder.join("README.md")).unwrap(),
        original_readme
    );
    assert_eq!(
        std::fs::read_to_string(a_folder.join("docs.md")).unwrap(),
        "Ben's docs\n"
    );
    assert_eq!(
        std::fs::read_to_string(a_folder.join("guide.md")).unwrap(),
        "guide\n"
    );
    b.until(&id, "B on revision 3", on(3)).await;

    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}
