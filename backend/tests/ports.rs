//! The Skill Sets Ports through the SDK harness, per actor: what a Person and an Agent see, what
//! they may do, and the bounds of every answer. Every request and answer is checked against
//! `ports.json`, re-identified to the harness's identity the way a copy of this Package would be.

mod support;

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use cloudless_package_contract::port_contract::{CompiledPortContracts, compile_port_contracts};
use cloudless_package_sdk::BackendError;
use serde_json::{Value, json};
use support::{IDENTITY, Node, World, create, skill_set_folder};

const ANA: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const BEN: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const PAGE_BYTES: usize = 96 * 1024;
const PORT_VALUE_BYTES: usize = 256 * 1024;

fn person(key: &str) -> Value {
    json!({ "kind": "person", "identity": key })
}

fn agent() -> Value {
    json!({ "kind": "agent", "principal": "a".repeat(64), "identity": "b".repeat(64) })
}

/// `ports.json` with its contract under the harness's identity.
fn contracts() -> &'static CompiledPortContracts {
    static COMPILED: OnceLock<CompiledPortContracts> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let manifest: Value =
            serde_json::from_slice(&std::fs::read(root.join("cloudless.package.json")).unwrap())
                .unwrap();
        let mut ports: Value =
            serde_json::from_slice(&std::fs::read(root.join("ports.json")).unwrap()).unwrap();
        assert_eq!(ports["contracts"][0]["identity"], manifest["identity"]);
        ports["contracts"][0]["identity"] = json!(IDENTITY);
        compile_port_contracts(&serde_json::to_vec(&ports).unwrap()).unwrap()
    })
}

fn kind_of(port: &str) -> &'static str {
    if matches!(
        port,
        "revision.publish" | "skillset.share" | "revision.publication.cancel"
    ) {
        "command"
    } else {
        "query"
    }
}

/// Calls a Port as `actor`, checking the request and the answer against the contract.
async fn port(
    node: &mut Node,
    actor: &Value,
    name: &str,
    request: Value,
) -> Result<Value, BackendError> {
    contracts()
        .validate(IDENTITY, name, "request", &request)
        .unwrap_or_else(|_| panic!("{name} request breaks the contract: {request}"));
    let kind = kind_of(name);
    let answer = node
        .request(
            &format!("cloudless.port.{kind}.v1"),
            json!({ "contract": IDENTITY, "major": 1, "minor": 0, "port": name, "actor": actor, "request": request }),
        )
        .await?;
    assert_eq!(answer["$cloudlessPortEnvelope"], 1, "{answer}");
    let value = answer["$cloudlessPortValue"].clone();
    let size = serde_json::to_vec(&value).unwrap().len();
    assert!(size < PORT_VALUE_BYTES / 2, "{name} answered {size} bytes");
    contracts()
        .validate(IDENTITY, name, "response", &value)
        .unwrap_or_else(|_| panic!("{name} response breaks the contract: {value:#}"));
    Ok(value)
}

async fn refused(node: &mut Node, actor: &Value, name: &str, request: Value) -> BackendError {
    port(node, actor, name, request.clone())
        .await
        .expect_err(&format!("{name} {request} should be refused"))
}

fn data(root: &Path, name: &str) -> std::path::PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

async fn ana(world: &std::sync::Arc<World>, root: &Path) -> Node {
    world.person(ANA, "Ana");
    let mut node = Node::start(world, ANA, &data(root, "a-data")).await;
    node.sync(world).await;
    node
}

async fn switch(node: &mut Node, id: &str, enabled: bool) {
    node.request(
        "skillset.agent.set",
        json!({ "skillSetId": id, "enabled": enabled }),
    )
    .await
    .unwrap();
}

fn ids(list: &Value, field: &str) -> Vec<String> {
    let mut ids: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry[field].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn every_declared_port_answers_and_the_guide_is_a_guide() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    assert!(contracts().has_guide(IDENTITY));
    for actor in [person(ANA), agent()] {
        let guide = port(&mut a, &actor, "runtime.guide", json!({}))
            .await
            .unwrap();
        assert!(
            guide["markdown"]
                .as_str()
                .unwrap()
                .starts_with("# Skill Sets guide")
        );
    }
    // Every port in ports.json is registered: none is an unknown port.
    let absent = "f".repeat(32);
    for (name, request) in [
        ("skillset.list", json!({})),
        ("skill.list", json!({})),
        (
            "skill.read",
            json!({ "skillSetId": absent, "path": "skills/plan" }),
        ),
        (
            "file.read",
            json!({ "skillSetId": absent, "path": "README.md" }),
        ),
        ("revision.list", json!({ "skillSetId": absent })),
        (
            "revision.publish",
            json!({ "skillSetId": absent, "summary": "x" }),
        ),
        ("skillset.share", json!({ "skillSetId": absent })),
        (
            "revision.publication.cancel",
            json!({ "skillSetId": absent }),
        ),
        ("revision.review", json!({ "skillSetId": absent })),
    ] {
        match port(&mut a, &person(ANA), name, request).await {
            Ok(_) => {}
            Err(error) => assert_eq!(error.code(), "skillsets.not_found", "{name}"),
        }
    }
    let mut changed = a
        .harness
        .subscribe_confirmed(
            "cloudless.port.event.v1",
            json!({ "contract": IDENTITY, "major": 1, "minor": 0, "port": "skillsets.changed", "actor": agent(), "request": {} }),
        )
        .await
        .unwrap();
    let folder = dir.path().join("kit");
    skill_set_folder(&folder, "Kit");
    create(&mut a, &folder).await;
    let event = tokio::time::timeout(Duration::from_secs(5), changed.next_event())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let event = event.get("$cloudlessPortValue").cloned().unwrap_or(event);
    assert_eq!(event, json!({}));
    contracts()
        .validate(IDENTITY, "skillsets.changed", "event", &event)
        .unwrap();
}

#[tokio::test]
async fn a_dispatch_for_another_contract_is_an_unknown_port() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    for contract in ["team.example.other", "self"] {
        let error = a
            .request(
                "cloudless.port.query.v1",
                json!({ "contract": contract, "major": 1, "minor": 0, "port": "runtime.guide", "actor": person(ANA), "request": {} }),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "package.unknown_port", "{contract}");
    }
}

#[tokio::test]
async fn a_person_of_another_installation_is_refused_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let folder = dir.path().join("kit");
    skill_set_folder(&folder, "Kit");
    let id = create(&mut a, &folder).await;
    for (name, request) in [
        ("runtime.guide", json!({})),
        ("skillset.list", json!({})),
        ("skill.list", json!({})),
        (
            "skill.read",
            json!({ "skillSetId": id, "path": "skills/plan" }),
        ),
        (
            "file.read",
            json!({ "skillSetId": id, "path": "README.md" }),
        ),
        ("revision.list", json!({ "skillSetId": id })),
        (
            "revision.publish",
            json!({ "skillSetId": id, "summary": "x" }),
        ),
        ("skillset.share", json!({ "skillSetId": id })),
        ("revision.publication.cancel", json!({ "skillSetId": id })),
        ("revision.review", json!({ "skillSetId": id })),
    ] {
        let error = refused(&mut a, &person(BEN), name, request).await;
        assert_eq!(error.code(), "skillsets.actor_unauthorized", "{name}");
    }
    let error = a
        .harness
        .subscribe_confirmed(
            "cloudless.port.event.v1",
            json!({ "contract": IDENTITY, "major": 1, "minor": 0, "port": "skillsets.changed", "actor": person(BEN), "request": {} }),
        )
        .await
        .err()
        .expect("the subscription is refused");
    assert_eq!(error.code(), "skillsets.actor_unauthorized");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn an_agent_sees_only_switched_on_skill_sets_and_no_folder_paths() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let on_folder = dir.path().join("on");
    skill_set_folder(&on_folder, "On");
    let on = create(&mut a, &on_folder).await;
    let off_folder = dir.path().join("off");
    skill_set_folder(&off_folder, "Off");
    std::fs::create_dir_all(off_folder.join("skills/secret")).unwrap();
    std::fs::write(
        off_folder.join("skills/secret/SKILL.md"),
        "---\nname: secret\ndescription: Hidden.\n---\n",
    )
    .unwrap();
    let off = create(&mut a, &off_folder).await;
    // The switch starts on for a new skill set.
    switch(&mut a, &off, false).await;

    // A Person sees both, with folder paths.
    let listed = port(&mut a, &person(ANA), "skillset.list", json!({}))
        .await
        .unwrap();
    let mut expected = vec![on.clone(), off.clone()];
    expected.sort();
    assert_eq!(ids(&listed["skillSets"], "skillSetId"), expected);
    for entry in listed["skillSets"].as_array().unwrap() {
        assert!(entry["folder"].is_string(), "{entry}");
        assert_eq!(entry["sharing"], "private");
        assert_eq!(entry["state"], "in_step");
    }
    let skills = port(&mut a, &person(ANA), "skill.list", json!({}))
        .await
        .unwrap();
    assert_eq!(skills["skills"].as_array().unwrap().len(), 3);

    // An Agent sees only the switched-on one, and no path to it.
    let listed = port(&mut a, &agent(), "skillset.list", json!({}))
        .await
        .unwrap();
    assert_eq!(ids(&listed["skillSets"], "skillSetId"), vec![on.clone()]);
    assert!(listed["skillSets"][0].get("folder").is_none());
    let text = listed.to_string();
    assert!(!text.contains(&on_folder.to_string_lossy().into_owned()));
    let skills = port(&mut a, &agent(), "skill.list", json!({}))
        .await
        .unwrap();
    assert_eq!(ids(&skills["skills"], "skillSetId"), vec![on.clone()]);
    assert_eq!(skills["skills"][0]["path"], "skills/plan");
    assert!(!skills.to_string().contains("secret"));
    let read = port(
        &mut a,
        &agent(),
        "skill.read",
        json!({ "skillSetId": on, "path": "skills/plan" }),
    )
    .await
    .unwrap();
    assert_eq!(read["name"], "plan");
    assert_eq!(read["description"], "Plan it.");
    assert!(
        read["markdown"]
            .as_str()
            .unwrap()
            .starts_with("---\nname: plan")
    );
    assert_eq!(
        read["files"],
        json!([
            { "path": "skills/plan/SKILL.md", "size": 41, "executable": false, "script": false },
            { "path": "skills/plan/scripts/cli.mjs", "size": 16, "executable": false, "script": true },
        ])
    );
    assert!(
        !read
            .to_string()
            .contains(&on_folder.to_string_lossy().into_owned())
    );

    // Everything about the other one is not found for the Agent.
    for (name, request) in [
        ("skill.list", json!({ "skillSetId": off })),
        (
            "skill.read",
            json!({ "skillSetId": off, "path": "skills/secret" }),
        ),
        (
            "file.read",
            json!({ "skillSetId": off, "path": "README.md" }),
        ),
        ("revision.list", json!({ "skillSetId": off })),
    ] {
        let error = refused(&mut a, &agent(), name, request).await;
        assert_eq!(error.code(), "skillsets.not_found", "{name}");
    }

    // Switching it off hides it at once; switching the other on shows it.
    switch(&mut a, &on, false).await;
    switch(&mut a, &off, true).await;
    let listed = port(&mut a, &agent(), "skillset.list", json!({}))
        .await
        .unwrap();
    assert_eq!(ids(&listed["skillSets"], "skillSetId"), vec![off.clone()]);
    let error = refused(
        &mut a,
        &agent(),
        "file.read",
        json!({ "skillSetId": on, "path": "README.md" }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_found");
}

#[tokio::test]
async fn skills_with_the_same_name_in_several_skill_sets_are_all_returned() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let mut created = Vec::new();
    for name in ["Team", "Mine"] {
        let folder = dir.path().join(name);
        skill_set_folder(&folder, name);
        let id = create(&mut a, &folder).await;
        switch(&mut a, &id, true).await;
        created.push(id);
    }
    created.sort();
    for actor in [person(ANA), agent()] {
        let found = port(&mut a, &actor, "skill.list", json!({ "name": "PLAN" }))
            .await
            .unwrap();
        assert_eq!(ids(&found["skills"], "skillSetId"), created);
        let mut names = ids(&found["skills"], "skillSetName");
        names.dedup();
        assert_eq!(names, vec!["Mine".to_owned(), "Team".to_owned()]);
        assert!(
            found["skills"]
                .as_array()
                .unwrap()
                .iter()
                .all(|skill| skill["name"] == "plan")
        );
        assert_eq!(found["truncated"], false);
        let none = port(&mut a, &actor, "skill.list", json!({ "name": "planning" }))
            .await
            .unwrap();
        assert_eq!(none["skills"], json!([]));
        let one = port(
            &mut a,
            &actor,
            "skill.list",
            json!({ "name": "plan", "skillSetId": created[0] }),
        )
        .await
        .unwrap();
        assert_eq!(ids(&one["skills"], "skillSetId"), vec![created[0].clone()]);
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn file_read_pages_text_within_bounds_and_refuses_what_it_must() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let folder = dir.path().join("kit");
    skill_set_folder(&folder, "Kit");
    std::fs::write(
        folder.join("skillset.json"),
        r#"{"name":"Kit","ignore":["drafts/"]}"#,
    )
    .unwrap();
    // About 400 KB: quotes, control characters and four-byte characters, which JSON makes longer.
    let mut content = String::new();
    let mut line = 0;
    while content.len() < 400_000 {
        content.push_str(&format!("{line} \"quoted\" \u{1} tab\t😀 é\n"));
        line += 1;
    }
    std::fs::write(folder.join("big.md"), &content).unwrap();
    std::fs::write(
        folder.join("image.png"),
        [0x89, b'P', b'N', b'G', 0x00, 0xff, 0xfe],
    )
    .unwrap();
    std::fs::write(folder.join("nul.txt"), "text\0more").unwrap();
    std::fs::create_dir_all(folder.join("node_modules/dep")).unwrap();
    std::fs::write(folder.join("node_modules/dep/index.js"), "x").unwrap();
    std::fs::write(folder.join(".env"), "TOKEN=1").unwrap();
    std::fs::create_dir_all(folder.join("drafts")).unwrap();
    std::fs::write(folder.join("drafts/idea.md"), "x").unwrap();
    std::fs::write(dir.path().join("outside.md"), "outside").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("outside.md"), folder.join("link.md")).unwrap();
        std::os::unix::fs::symlink(dir.path(), folder.join("linked")).unwrap();
    }
    let id = create(&mut a, &folder).await;
    switch(&mut a, &id, true).await;

    // Pages join up to the whole file, each within the page bound.
    let mut read = String::new();
    let mut offset = 0_u64;
    let mut pages = 0;
    let mut digest = None;
    loop {
        let page = port(
            &mut a,
            &agent(),
            "file.read",
            json!({ "skillSetId": id, "path": "big.md", "offset": offset }),
        )
        .await
        .unwrap();
        assert_eq!(page["offset"], offset);
        assert_eq!(page["totalBytes"], content.len());
        let text = page["text"].as_str().unwrap();
        assert!(!text.is_empty());
        let encoded = serde_json::to_string(text).unwrap().len() - 2;
        assert!(encoded <= PAGE_BYTES, "a page encodes to {encoded} bytes");
        if !page["nextOffset"].is_null() {
            assert!(encoded > PAGE_BYTES - 16, "a page is filled: {encoded}");
        }
        assert_eq!(
            *digest.get_or_insert_with(|| page["sha256"].clone()),
            page["sha256"]
        );
        read.push_str(text);
        pages += 1;
        match page["nextOffset"].as_u64() {
            Some(next) => {
                assert_eq!(next, offset + text.len() as u64);
                offset = next;
            }
            None => break,
        }
    }
    assert_eq!(read, content);
    assert!(pages >= 5, "{pages} pages");

    // A small file is one page.
    let readme = port(
        &mut a,
        &agent(),
        "file.read",
        json!({ "skillSetId": id, "path": "README.md" }),
    )
    .await
    .unwrap();
    assert_eq!(readme["text"], "# Kit\n");
    assert_eq!(readme["nextOffset"], Value::Null);
    let install = port(
        &mut a,
        &agent(),
        "file.read",
        json!({ "skillSetId": id, "path": "install" }),
    )
    .await
    .unwrap();
    assert_eq!(install["script"], true);
    assert_eq!(install["executable"], cfg!(unix));

    // Offsets inside a character or past the end.
    let emoji = content.find('😀').unwrap() + 1;
    for bad in [emoji as u64, content.len() as u64 + 1] {
        let error = refused(
            &mut a,
            &agent(),
            "file.read",
            json!({ "skillSetId": id, "path": "big.md", "offset": bad }),
        )
        .await;
        assert_eq!(error.code(), "skillsets.invalid_offset", "{bad}");
    }

    // Binary or not UTF-8.
    for path in ["image.png", "nul.txt"] {
        let error = refused(
            &mut a,
            &agent(),
            "file.read",
            json!({ "skillSetId": id, "path": path }),
        )
        .await;
        assert_eq!(error.code(), "skillsets.file_not_text", "{path}");
    }

    // Outside, ignored, through a link, or missing.
    let mut cases = vec![
        ("../outside.md", "skillsets.path_refused", Some("outside")),
        (
            "skills/../../outside.md",
            "skillsets.path_refused",
            Some("outside"),
        ),
        ("./README.md", "skillsets.path_refused", Some("outside")),
        (
            "node_modules/dep/index.js",
            "skillsets.path_refused",
            Some("ignored"),
        ),
        (".env", "skillsets.path_refused", Some("ignored")),
        ("drafts/idea.md", "skillsets.path_refused", Some("ignored")),
        ("missing.md", "skillsets.file_not_found", None),
        ("skills", "skillsets.file_not_found", None),
    ];
    if cfg!(unix) {
        cases.push(("link.md", "skillsets.path_refused", Some("symlink")));
        cases.push((
            "linked/outside.md",
            "skillsets.path_refused",
            Some("symlink"),
        ));
    }
    for (path, code, reason) in cases {
        let error = refused(
            &mut a,
            &person(ANA),
            "file.read",
            json!({ "skillSetId": id, "path": path }),
        )
        .await;
        assert_eq!(error.code(), code, "{path}");
        if let Some(reason) = reason {
            assert_eq!(error.details()["reason"], reason, "{path}");
        }
        assert!(
            !error
                .details()
                .to_string()
                .contains(&dir.path().to_string_lossy().into_owned())
        );
    }

    // skill.read refuses a skill that is not there.
    let error = refused(
        &mut a,
        &agent(),
        "skill.read",
        json!({ "skillSetId": id, "path": "skills/absent" }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.skill_not_found");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn publishing_is_for_this_installations_person_and_a_shared_but_unmapped_set_is_not_mapped() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    world.person(BEN, "Ben");
    let mut b = Node::start(&world, BEN, &data(dir.path(), "b-data")).await;
    b.sync(&world).await;
    let folder = dir.path().join("kit");
    skill_set_folder(&folder, "Kit");
    let id = create(&mut a, &folder).await;
    switch(&mut a, &id, true).await;

    // Not shared yet: the publishing rules apply to a Person.
    let error = refused(
        &mut a,
        &person(ANA),
        "revision.publish",
        json!({ "skillSetId": id, "summary": "Too early" }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_shared");
    let none = port(
        &mut a,
        &agent(),
        "revision.list",
        json!({ "skillSetId": id }),
    )
    .await
    .unwrap();
    assert_eq!(
        none,
        json!({ "revisions": [], "split": false, "nextOffset": null })
    );

    a.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    a.until(&id, "the share", |got| {
        got["sharing"]["publication"].is_null()
    })
    .await;
    a.sync(&world).await;
    std::fs::write(folder.join("README.md"), "# Kit\n\nMore.\n").unwrap();
    a.until(&id, "the edit", |got| got["skillSet"]["name"] == "Kit")
        .await;

    // An Agent is refused, even with the switch on, and nothing is appended.
    let appends = a.log_calls("append");
    let error = refused(
        &mut a,
        &agent(),
        "revision.publish",
        json!({ "skillSetId": id, "summary": "By an agent" }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.actor_unauthorized");
    assert_eq!(a.log_calls("append"), appends);

    // This Installation's Person publishes, under the same rules as the page.
    let published = port(
        &mut a,
        &person(ANA),
        "revision.publish",
        json!({ "skillSetId": id, "summary": "More README" }),
    )
    .await
    .unwrap();
    assert!(published["operationId"].is_string());
    a.until(&id, "the publish", |got| {
        got["sharing"]["publication"].is_null()
    })
    .await;
    a.sync(&world).await;
    let revisions = loop {
        let listed = port(
            &mut a,
            &agent(),
            "revision.list",
            json!({ "skillSetId": id }),
        )
        .await
        .unwrap();
        if listed["revisions"].as_array().unwrap().len() == 2 {
            break listed;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let newest = &revisions["revisions"][0];
    assert_eq!(newest["number"], 2);
    assert_eq!(newest["summary"], "More README");
    assert_eq!(newest["publisher"], "Ana");
    assert_eq!(newest["publisherKey"], ANA);
    assert_eq!(newest["latest"], true);
    assert_eq!(newest["tip"], true);
    assert_eq!(newest["base"], true);
    assert_eq!(revisions["revisions"][1]["tip"], false);
    assert_eq!(revisions["revisions"][1]["number"], 1);
    assert_eq!(revisions["split"], false);
    let summary = refused(
        &mut a,
        &person(ANA),
        "revision.publish",
        json!({ "skillSetId": id, "summary": "Nothing" }),
    )
    .await;
    assert_eq!(summary.code(), "skillsets.nothing_to_publish");

    // On Ben's Installation it is shared but not mapped: listed, but with no files to read.
    b.sync(&world).await;
    let listed = loop {
        let listed = port(&mut b, &person(BEN), "skillset.list", json!({}))
            .await
            .unwrap();
        if listed["skillSets"].as_array().unwrap().len() == 1 {
            break listed;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let entry = &listed["skillSets"][0];
    assert_eq!(entry["state"], "unmapped");
    assert_eq!(entry["sharing"], "shared");
    assert_eq!(entry["latestRevision"], 2);
    assert!(entry.get("folder").is_none());
    for (name, request) in [
        (
            "skill.read",
            json!({ "skillSetId": id, "path": "skills/plan" }),
        ),
        (
            "file.read",
            json!({ "skillSetId": id, "path": "README.md" }),
        ),
    ] {
        let error = refused(&mut b, &person(BEN), name, request).await;
        assert_eq!(error.code(), "skillsets.not_mapped", "{name}");
    }
    let error = refused(
        &mut b,
        &person(BEN),
        "revision.publish",
        json!({ "skillSetId": id, "summary": "x" }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_mapped");
    let skills = port(&mut b, &person(BEN), "skill.list", json!({}))
        .await
        .unwrap();
    assert_eq!(skills["skills"], json!([]));
    // Ben's Agent sees nothing: a skill set not mapped here has no switch on.
    let listed = port(&mut b, &agent(), "skillset.list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["skillSets"], json!([]));
    let revisions = port(
        &mut b,
        &person(BEN),
        "revision.list",
        json!({ "skillSetId": id }),
    )
    .await
    .unwrap();
    assert_eq!(revisions["revisions"].as_array().unwrap().len(), 2);
    assert_eq!(revisions["revisions"][0]["base"], false);
}

#[tokio::test]
async fn skills_outside_the_layout_are_reported_on_the_page_and_to_agents() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let folder = dir.path().join("old");
    skill_set_folder(&folder, "Old");
    std::fs::write(
        folder.join("skillset.json"),
        r#"{"name":"Old","ignore":["drafts/"]}"#,
    )
    .unwrap();
    let skill = "---\nname: x\ndescription: X.\n---\n";
    for path in [
        "review/SKILL.md",
        "scope/SKILL.md",
        // Never counted: an ignored path, and a skill's own file.
        "drafts/idea/SKILL.md",
        "skills/plan/templates/SKILL.md",
    ] {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, skill).unwrap();
    }
    let id = create(&mut a, &folder).await;
    // Nor .git (made after mapping, so the mapping needs no confirmation).
    std::fs::create_dir_all(folder.join(".git/hooks")).unwrap();
    std::fs::write(folder.join(".git/hooks/SKILL.md"), skill).unwrap();

    let page = a
        .request("skillset.get", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(page["skillSet"]["outsideSkills"], 2);
    assert_eq!(page["skillSet"]["problem"], Value::Null);
    for actor in [person(ANA), agent()] {
        let listed = port(&mut a, &actor, "skillset.list", json!({}))
            .await
            .unwrap();
        assert_eq!(listed["skillSets"][0]["problem"], "skills_outside_layout");
    }
    let skills = port(&mut a, &agent(), "skill.list", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(skills["skills"].as_array().unwrap().len(), 1);

    // Moved into skills/: nothing left to report.
    for name in ["review", "scope"] {
        std::fs::create_dir_all(folder.join("skills")).unwrap();
        std::fs::rename(folder.join(name), folder.join("skills").join(name)).unwrap();
    }
    let page = a
        .request("skillset.get", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(page["skillSet"]["outsideSkills"], 0);
    let listed = port(&mut a, &person(ANA), "skillset.list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["skillSets"][0]["problem"], Value::Null);
}

#[tokio::test]
async fn skill_files_in_the_wrong_case_are_reported_on_the_page_and_to_agents() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let folder = dir.path().join("lower");
    skill_set_folder(&folder, "Lower");
    let skill = "---\nname: x\ndescription: X.\n---\n";
    for path in ["skills/review/skill.md", "scope/Skill.md"] {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, skill).unwrap();
    }
    let id = create(&mut a, &folder).await;

    let page = a
        .request("skillset.get", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(page["skillSet"]["misnamedSkills"], 2);
    assert_eq!(page["skillSet"]["outsideSkills"], 0);
    for actor in [person(ANA), agent()] {
        let listed = port(&mut a, &actor, "skillset.list", json!({}))
            .await
            .unwrap();
        assert_eq!(listed["skillSets"][0]["problem"], "skill_md_case");
    }
    // Not read as a skill: harnesses expect SKILL.md. A case-insensitive macOS volume opens
    // skills/review/skill.md as SKILL.md, so it is read there; the page still reports it.
    let skills = port(&mut a, &agent(), "skill.list", json!({ "skillSetId": id }))
        .await
        .unwrap();
    let expected = if cfg!(target_os = "macos") { 2 } else { 1 };
    assert_eq!(skills["skills"].as_array().unwrap().len(), expected);

    // Renamed to SKILL.md: read, and nothing left to report.
    let review = folder.join("skills/review");
    std::fs::rename(review.join("skill.md"), review.join("SKILL.md.tmp")).unwrap();
    std::fs::rename(review.join("SKILL.md.tmp"), review.join("SKILL.md")).unwrap();
    std::fs::create_dir_all(folder.join("skills/scope")).unwrap();
    std::fs::rename(
        folder.join("scope/Skill.md"),
        folder.join("skills/scope/SKILL.md"),
    )
    .unwrap();
    let page = a
        .request("skillset.get", json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(page["skillSet"]["misnamedSkills"], 0);
    assert_eq!(page["skillSet"]["skills"].as_array().unwrap().len(), 3);
    let listed = port(&mut a, &person(ANA), "skillset.list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["skillSets"][0]["problem"], Value::Null);
}

fn idle(got: &Value) -> bool {
    got["sharing"]["publication"].is_null()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn sharing_and_cancelling_a_publication_are_for_this_installations_person() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    let folder = dir.path().join("kit");
    skill_set_folder(&folder, "Kit");
    let id = create(&mut a, &folder).await;
    switch(&mut a, &id, true).await;

    // An Agent is refused both, even with the switch on, and nothing is appended.
    let appends = a.log_calls("append");
    for name in ["skillset.share", "revision.publication.cancel"] {
        let error = refused(&mut a, &agent(), name, json!({ "skillSetId": id })).await;
        assert_eq!(error.code(), "skillsets.actor_unauthorized", "{name}");
    }
    assert_eq!(a.log_calls("append"), appends);
    assert_eq!(a.get(&id).await["sharing"]["state"], "private");

    // Nothing to cancel yet.
    let error = refused(
        &mut a,
        &person(ANA),
        "revision.publication.cancel",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.no_publication");

    // A share the Workspace refuses stays pending, and the Person cancels it: still private.
    world.faults.lock().unwrap().append_error = Some("capability_unavailable".to_owned());
    let shared = port(
        &mut a,
        &person(ANA),
        "skillset.share",
        json!({ "skillSetId": id }),
    )
    .await
    .unwrap();
    assert!(shared["operationId"].is_string());
    let error = refused(
        &mut a,
        &person(ANA),
        "skillset.share",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.publication_pending");
    let cancelled = port(
        &mut a,
        &person(ANA),
        "revision.publication.cancel",
        json!({ "skillSetId": id }),
    )
    .await
    .unwrap();
    assert_eq!(cancelled, json!({}));
    let got = a.until(&id, "the cancelled share", idle).await;
    assert_eq!(got["sharing"]["state"], "private");
    world.faults.lock().unwrap().append_error = None;

    // Shared through the Port, as the page shares it. Sharing again is refused.
    port(
        &mut a,
        &person(ANA),
        "skillset.share",
        json!({ "skillSetId": id }),
    )
    .await
    .unwrap();
    a.until(&id, "the share", idle).await;
    a.sync(&world).await;
    let listed = loop {
        let listed = port(&mut a, &agent(), "skillset.list", json!({}))
            .await
            .unwrap();
        if listed["skillSets"][0]["sharing"] == "shared"
            && listed["skillSets"][0]["latestRevision"] == 1
        {
            break listed;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(listed["skillSets"][0]["skillSetId"], id);
    let error = refused(
        &mut a,
        &person(ANA),
        "skillset.share",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.already_shared");

    // A skill set an Agent cannot see is not found for the review either; one on its latest
    // revision has nothing incoming.
    switch(&mut a, &id, false).await;
    let error = refused(
        &mut a,
        &agent(),
        "revision.review",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_found");
    let error = refused(
        &mut a,
        &person(ANA),
        "revision.review",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.nothing_incoming");
    a.harness.dispose().await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn an_incoming_revision_is_reviewed_without_folder_paths_or_changing_anything() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new();
    let mut a = ana(&world, dir.path()).await;
    world.person(BEN, "Ben");
    let mut b = Node::start(&world, BEN, &data(dir.path(), "b-data")).await;
    b.sync(&world).await;
    let a_folder = dir.path().join("a-kit");
    skill_set_folder(&a_folder, "Kit");
    let id = create(&mut a, &a_folder).await;
    a.request("skillset.share", json!({ "skillSetId": id }))
        .await
        .unwrap();
    a.until(&id, "the share", idle).await;
    a.sync(&world).await;
    b.sync(&world).await;
    b.until(&id, "B to see it", |got| {
        got["sharing"]["state"] == "available"
    })
    .await;
    // Not mapped on B yet: nothing to review against.
    let error = refused(
        &mut b,
        &person(BEN),
        "revision.review",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_mapped");
    let b_folder = dir.path().join("b-kit");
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
    switch(&mut b, &id, true).await;

    // B edits the README; A publishes revision 2, which edits it too and adds a secret.
    std::fs::write(b_folder.join("README.md"), "# Kit\n\nBen's.\n").unwrap();
    std::fs::write(a_folder.join("README.md"), "# Kit\n\nAna's.\n").unwrap();
    std::fs::write(
        a_folder.join("config.md"),
        "token = \"ghp_0123456789abcdefghijABCDEFGHIJ012345\"\n",
    )
    .unwrap();
    a.request(
        "skillset.publish",
        json!({ "skillSetId": id, "summary": "Ana's README" }),
    )
    .await
    .unwrap();
    a.until(&id, "the publish", idle).await;
    a.sync(&world).await;
    b.sync(&world).await;
    b.until(&id, "B to hold revision 2", |got| {
        got["sharing"]["incoming"]["state"] == "held"
    })
    .await;

    let appends = b.log_calls("append");
    for actor in [person(BEN), agent()] {
        let review = port(
            &mut b,
            &actor,
            "revision.review",
            json!({ "skillSetId": id }),
        )
        .await
        .unwrap();
        assert_eq!(review["skillSetId"], id);
        assert_eq!(review["number"], 2);
        assert_eq!(review["baseNumber"], 1);
        assert_eq!(review["state"], "held");
        assert_eq!(review["summary"], "Ana's README");
        assert_eq!(review["publisher"], "Ana");
        assert_eq!(review["truncated"], false);
        assert!(review.get("folder").is_none());
        assert!(review.get("editsToken").is_none());
        let changes = review["changes"].as_array().unwrap();
        assert_eq!(review["changeCount"], changes.len());
        let paths: Vec<&str> = changes
            .iter()
            .map(|change| change["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["README.md", "config.md"]);
        assert_eq!(changes[0]["change"], "modified");
        assert_eq!(changes[1]["change"], "added");
        assert_eq!(changes[1]["checked"], true, "{review:#}");
        assert_eq!(changes[1]["secrets"][0]["line"], 1, "{review:#}");
        assert_eq!(
            review["edits"],
            json!([{ "path": "README.md", "change": "modified", "script": false }])
        );
        assert_eq!(review["overlapping"], json!(["README.md"]));
        let text = review.to_string();
        assert!(!text.contains(&*b_folder.to_string_lossy()));
        assert!(!text.contains("ghp_"));
    }
    // Reviewing reads only: the revision is still held and the folder unchanged.
    assert_eq!(b.log_calls("append"), appends);
    assert_eq!(b.get(&id).await["sharing"]["incoming"]["state"], "held");
    assert_eq!(
        std::fs::read_to_string(b_folder.join("README.md")).unwrap(),
        "# Kit\n\nBen's.\n"
    );
    // With the switch off, B's Agent does not see it.
    switch(&mut b, &id, false).await;
    let error = refused(
        &mut b,
        &agent(),
        "revision.review",
        json!({ "skillSetId": id }),
    )
    .await;
    assert_eq!(error.code(), "skillsets.not_found");
    a.harness.dispose().await.unwrap();
    b.harness.dispose().await.unwrap();
}
