//! Private skill sets through the SDK harness: a real data directory and real folders.

use std::fs;
use std::path::Path;
use std::time::Duration;

use cloudless_generated_package_backend::{
    AGENT_SET, CHANGED, CREATE, FILES, GET, LIST, MANIFEST_INVALID, MAPPING_REFUSED, NOT_FOUND,
    NOT_MAPPED, PREVIEW, UNMAP, router,
};
use cloudless_package_sdk::testing::{Harness, HarnessBuilder};
use serde_json::{Value, json};

const IDENTITY: &str = "team.example.reidentified";

async fn start(directory: &Path) -> Harness {
    let mut harness = HarnessBuilder::new(router().into_backend())
        .package_identity(IDENTITY)
        .process_minor(1)
        .data_directory(directory)
        .start()
        .await;
    harness.activate().await.unwrap();
    harness
}

/// A folder shaped like a copy of MyFlow.
fn skill_set_folder(root: &Path) {
    fs::create_dir_all(root.join("skills/plan/scripts")).unwrap();
    fs::create_dir_all(root.join("node_modules/dep")).unwrap();
    fs::write(
        root.join("skillset.json"),
        r#"{"name":"MyFlow","description":"A five-stage lifecycle","ignore":["*.tmp"]}"#,
    )
    .unwrap();
    fs::write(root.join("README.md"), "# MyFlow\n\nFive stages.\n").unwrap();
    fs::write(
        root.join("skills/plan/SKILL.md"),
        "---\nname: plan\ndescription: Produce the plan.\n---\n# Plan\n",
    )
    .unwrap();
    fs::write(
        root.join("skills/plan/scripts/cli.mjs"),
        "console.log(1);\n",
    )
    .unwrap();
    fs::write(
        root.join("notes.md"),
        "GITHUB_TOKEN=0123456789abcdef0123456789\n",
    )
    .unwrap();
    fs::write(root.join("scratch.tmp"), "ignored").unwrap();
    fs::write(root.join("node_modules/dep/index.js"), "ignored").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(root.join("install"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(root.join("install"), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn at(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

async fn create(harness: &mut Harness, folder: &Path) -> String {
    let created = harness
        .request(CREATE, json!({ "path": at(folder) }))
        .await
        .unwrap();
    created["skillSetId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_then_create_a_private_skill_set_from_a_folder_with_content() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    let folder = folders.path().join("myflow");
    skill_set_folder(&folder);
    let mut harness = start(data.path()).await;

    let preview = harness
        .request(PREVIEW, json!({ "path": at(&folder) }))
        .await
        .unwrap();
    let preview = &preview["preview"];
    assert_eq!(preview["name"], "MyFlow");
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["problems"], json!([]));
    assert_eq!(preview["skills"], 1);
    assert_eq!(preview["possibleSecrets"], 1);
    let expected_files = if cfg!(unix) { 6 } else { 5 };
    assert_eq!(preview["files"], expected_files);
    // Nothing was stored.
    assert_eq!(
        harness.request(LIST, json!({})).await.unwrap()["skillSets"],
        json!([])
    );

    let id = create(&mut harness, &folder).await;
    assert_eq!(id.len(), 32);
    assert!(
        id.bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );

    let listed = harness.request(LIST, json!({})).await.unwrap();
    assert_eq!(
        listed["skillSets"],
        json!([{
            "id": id,
            "name": "MyFlow",
            "folder": at(&folder.canonicalize().unwrap()),
            "agentEnabled": true,
            "problem": null,
            "sharing": "private",
            "revision": null,
            "joining": false,
            "incoming": null,
            "edited": false,
            "split": false,
        }])
    );

    let got = harness
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    let skill_set = &got["skillSet"];
    assert_eq!(skill_set["description"], "A five-stage lifecycle");
    assert_eq!(
        skill_set["readme"]["markdown"],
        "# MyFlow\n\nFive stages.\n"
    );
    assert_eq!(
        skill_set["skills"],
        json!([{ "name": "plan", "description": "Produce the plan.", "path": "skills/plan", "problem": null }])
    );

    let files = harness
        .request(FILES, json!({ "skillSetId": id }))
        .await
        .unwrap();
    let rows: Vec<(String, bool, usize)> = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["script"].as_bool().unwrap(),
                file["secrets"].as_array().unwrap().len(),
            )
        })
        .collect();
    let mut expected = vec![
        ("README.md".to_owned(), false, 0),
        ("notes.md".to_owned(), false, 1),
        ("skills/plan/SKILL.md".to_owned(), false, 0),
        ("skills/plan/scripts/cli.mjs".to_owned(), true, 0),
        ("skillset.json".to_owned(), false, 0),
    ];
    if cfg!(unix) {
        expected.insert(1, ("install".to_owned(), true, 0));
    }
    assert_eq!(rows, expected);
    assert_eq!(files["manifestIgnores"], json!(["*.tmp"]));
    assert_eq!(files["ignored"], 2);
    assert!(
        files["defaultIgnores"]
            .as_array()
            .unwrap()
            .contains(&json!(".git/"))
    );
    let notes = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "notes.md")
        .unwrap();
    let secret = &notes["secrets"][0];
    assert_eq!(secret["line"], 1);
    assert!(
        !secret.to_string().contains("0123456789abcdef"),
        "the value is never echoed"
    );

    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_without_a_valid_manifest_and_readme_is_refused_with_what_is_missing() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    let mut harness = start(data.path()).await;

    let empty = folders.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let preview = harness
        .request(PREVIEW, json!({ "path": at(&empty) }))
        .await
        .unwrap();
    assert_eq!(preview["preview"]["ready"], false);
    assert_eq!(
        preview["preview"]["problems"],
        json!(["manifest_missing", "readme_missing"])
    );

    let refused = harness
        .request(CREATE, json!({ "path": at(&empty) }))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), MANIFEST_INVALID);
    assert!(!refused.retryable());

    fs::write(empty.join("skillset.json"), r#"{"name":""}"#).unwrap();
    fs::write(empty.join("README.md"), "# x").unwrap();
    let refused = harness
        .request(CREATE, json!({ "path": at(&empty) }))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), MANIFEST_INVALID);

    let relative = harness
        .request(PREVIEW, json!({ "path": "relative/path" }))
        .await
        .unwrap_err();
    assert_eq!(relative.code(), MAPPING_REFUSED);
    let inside = harness
        .request(CREATE, json!({ "path": at(data.path()) }))
        .await
        .unwrap_err();
    assert_eq!(inside.code(), MAPPING_REFUSED);

    assert_eq!(
        harness.request(LIST, json!({})).await.unwrap()["skillSets"],
        json!([])
    );
    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_working_tree_needs_confirmation_and_a_folder_maps_once() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    let repository = folders.path().join("repository");
    fs::create_dir_all(repository.join(".git")).unwrap();
    let folder = repository.join("kit");
    skill_set_folder(&folder);
    let mut harness = start(data.path()).await;

    let preview = harness
        .request(PREVIEW, json!({ "path": at(&folder) }))
        .await
        .unwrap();
    assert_eq!(
        preview["preview"]["gitRoot"],
        at(&repository.canonicalize().unwrap())
    );
    let refused = harness
        .request(CREATE, json!({ "path": at(&folder) }))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), MAPPING_REFUSED);

    harness
        .request(CREATE, json!({ "path": at(&folder), "confirmGit": true }))
        .await
        .unwrap();
    let again = harness
        .request(CREATE, json!({ "path": at(&folder), "confirmGit": true }))
        .await
        .unwrap_err();
    assert_eq!(again.code(), MAPPING_REFUSED);
    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agent_switch_persists_across_a_new_process_generation() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    skill_set_folder(folders.path());
    let mut first = start(data.path()).await;
    let id = create(&mut first, folders.path()).await;
    first
        .request(AGENT_SET, json!({ "skillSetId": id, "enabled": false }))
        .await
        .unwrap();
    let unknown = first
        .request(
            AGENT_SET,
            json!({ "skillSetId": "0".repeat(32), "enabled": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(unknown.code(), NOT_FOUND);
    first.shutdown().await.unwrap();

    let mut second = HarnessBuilder::new(router().into_backend())
        .package_identity(IDENTITY)
        .data_directory(data.path())
        .start()
        .await;
    second.recover().await.unwrap();
    let got = second
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(got["skillSet"]["agentEnabled"], false);
    second.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unmapping_leaves_every_file_and_the_folder_can_be_mapped_again() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    let folder = folders.path().join("kit");
    skill_set_folder(&folder);
    let before: Vec<_> = walk(&folder);
    let mut harness = start(data.path()).await;
    let id = create(&mut harness, &folder).await;

    let unmapped = harness
        .request(UNMAP, json!({ "skillSetId": id }))
        .await
        .unwrap();
    let canonical = at(&folder.canonicalize().unwrap());
    assert_eq!(unmapped["folder"], canonical);
    assert_eq!(walk(&folder), before, "every file stays on disk");

    let got = harness
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(got["skillSet"]["folder"], Value::Null);
    assert_eq!(got["skillSet"]["lastFolder"], canonical);
    let files = harness
        .request(FILES, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(files["files"], json!([]));
    let again = harness
        .request(UNMAP, json!({ "skillSetId": id }))
        .await
        .unwrap_err();
    assert_eq!(again.code(), NOT_MAPPED);

    let remapped = harness
        .request(CREATE, json!({ "path": canonical, "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(remapped["skillSetId"], id.as_str());
    let listed = harness.request(LIST, json!({})).await.unwrap();
    assert_eq!(listed["skillSets"].as_array().unwrap().len(), 1);
    assert_eq!(listed["skillSets"][0]["folder"], canonical);
    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editing_a_file_updates_the_page_and_notifies() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    skill_set_folder(folders.path());
    let mut harness = start(data.path()).await;
    let id = create(&mut harness, folders.path()).await;
    let mut changes = harness
        .subscribe_confirmed(CHANGED, json!({}))
        .await
        .unwrap();

    fs::write(folders.path().join("skills/plan/new.py"), "print(1)\n").unwrap();
    fs::write(
        folders.path().join("skillset.json"),
        r#"{"name":"MyFlow 2"}"#,
    )
    .unwrap();
    // Opening or focusing the page rescans, whatever the watcher did.
    let got = harness
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(got["skillSet"]["name"], "MyFlow 2");
    let event = tokio::time::timeout(Duration::from_secs(5), changes.next_event())
        .await
        .expect("a change notice")
        .unwrap()
        .unwrap();
    assert_eq!(event, json!({}));
    let files = harness
        .request(FILES, json!({ "skillSetId": id }))
        .await
        .unwrap();
    let new = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "skills/plan/new.py")
        .expect("the new file is listed");
    assert_eq!(new["script"], true);

    // A broken manifest is reported, and the name stays.
    fs::write(folders.path().join("skillset.json"), "{").unwrap();
    let got = harness
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(got["skillSet"]["name"], "MyFlow 2");
    assert_eq!(got["skillSet"]["problem"], "manifest_invalid");
    assert_eq!(
        got["skillSet"]["manifestProblems"],
        json!(["manifest_not_json"])
    );

    changes.close().await;
    harness.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_folder_is_reported_and_not_forgotten() {
    let data = tempfile::tempdir().unwrap();
    let folders = tempfile::tempdir().unwrap();
    let folder = folders.path().join("kit");
    skill_set_folder(&folder);
    let mut harness = start(data.path()).await;
    let id = create(&mut harness, &folder).await;
    fs::rename(&folder, folders.path().join("moved")).unwrap();

    let got = harness
        .request(GET, json!({ "skillSetId": id }))
        .await
        .unwrap();
    assert_eq!(got["skillSet"]["problem"], "folder_missing");
    assert_eq!(got["skillSet"]["readme"], Value::Null);
    let listed = harness.request(LIST, json!({})).await.unwrap();
    assert_eq!(listed["skillSets"][0]["problem"], "folder_missing");
    harness.shutdown().await.unwrap();
}

#[cfg(not(any(target_os = "macos", feature = "linux-desktop-picker")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_without_a_chooser_refuses_the_picker() {
    let data = tempfile::tempdir().unwrap();
    let mut harness = start(data.path()).await;
    let Err(refused) = harness
        .subscribe_confirmed(
            cloudless_generated_package_backend::PICKER_CHOOSE,
            json!({}),
        )
        .await
    else {
        panic!("the picker must be refused");
    };
    assert_eq!(refused.code(), "skillsets.picker_unavailable");
    harness.shutdown().await.unwrap();
}

fn walk(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else {
                out.push((at(&entry.path()), fs::read(entry.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}
