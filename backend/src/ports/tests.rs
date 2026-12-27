use super::*;

fn summary(folder: bool) -> SkillSetSummary {
    SkillSetSummary {
        id: "0".repeat(32),
        name: "Kit".into(),
        folder: folder.then(|| "/kit".into()),
        agent_enabled: false,
        problem: None,
        sharing: "shared",
        revision: Some(1),
        joining: false,
        incoming: None,
        edited: false,
        split: false,
        outside_skills: 0,
        misnamed_skills: 0,
    }
}

#[test]
fn the_port_value_bound_is_the_hosts() {
    assert_eq!(
        PORT_VALUE_BYTES,
        cloudless_package_contract::ui_contract::MAX_UI_PAYLOAD_BYTES
    );
    const { assert!(PAGE_BYTES + 4096 < PORT_VALUE_BYTES / 2) };
    const { assert!(SKILL_TEXT_BYTES + LIST_BUDGET / 2 < PORT_VALUE_BYTES) };
}

#[test]
fn the_guide_fills_every_number_and_stays_small() {
    let guide = guide();
    assert!(!guide.contains('{'), "an unfilled placeholder: {guide}");
    assert!(serde_json::to_string(&guide).unwrap().len() < 32 * 1024);
    for needle in [
        "skill.list",
        "ask the person which skill set to use",
        "file.read",
        "nextOffset",
        "Cloudless does not run scripts",
        "revision.publish",
        "skillsets.actor_unauthorized",
        "held",
        "acknowledge",
        "96 KiB",
        "16 MiB",
        "280 characters",
        "skillset.share",
        "Sharing is final",
        "revision.publication.cancel",
        "skillsets.publication_in_progress",
        "revision.review",
        "skillsets.nothing_incoming",
        "never the value",
    ] {
        assert!(guide.contains(needle), "the guide lacks {needle:?}");
    }
}

#[test]
fn the_guide_sends_each_kind_of_agent_to_its_section() {
    let guide = guide();
    for heading in [
        "## Which part to read",
        "## For an in-app Agent: scripts and commands",
        "## For an external coding agent: install a skill set in your harness",
        "## Prepare a skill collection used outside Cloudless",
    ] {
        assert!(guide.contains(heading), "the guide lacks {heading:?}");
    }
    for needle in [
        "Link, never copy",
        "`../<skill>/`",
        "never refer to one",
        "under its own folder name",
        "references to it break",
        "isn't a skill",
        "An empty `skill.list`",
        "skills_outside_layout",
        "skill_md_case",
        "Rename it to `SKILL.md`",
        "skillset.list",
        "`folder`",
        "ask the person which one to link",
        "check the links again",
        "edited",
        "Hand that step to the person",
        "the exact command",
        "Never invent a path",
        "frontmatter",
        "_shared/",
        "approval",
        "Change nothing until the person approves",
        "read `skills/<skill>/x`",
        "Resolve each relative path from the file that contains it",
        "Do not write it yet",
        "makes the skill set edited",
        "Publishing is the person's decision",
    ] {
        assert!(guide.contains(needle), "the guide lacks {needle:?}");
    }
}

#[test]
fn the_guide_covers_scripts_links_and_headless_acknowledgement() {
    let guide = guide();
    let section = |heading: &str| {
        let start = guide
            .find(heading)
            .unwrap_or_else(|| panic!("the guide lacks {heading:?}"));
        let rest = &guide[start + heading.len()..];
        let end = rest.find("\n## ").unwrap_or(rest.len());
        rest[..end].to_owned()
    };
    let has = |text: &str, needles: &[&str]| {
        for needle in needles {
            assert!(text.contains(needle), "the section lacks {needle:?}");
        }
    };

    // The router sends script authors to the scripts section.
    has(
        &section("## Which part to read"),
        &["\"Scripts in a skill set\"", "headless Installation"],
    );

    let external = section("## For an external coding agent: install a skill set in your harness");
    // a. The clash check covers every skill the harness loads, plugins included.
    has(
        &external,
        &[
            "check every skill your harness already loads",
            "plugins",
            "`<plugin>:<skill>`",
            "never end up with both silently",
        ],
    );
    // b. Where a script runs, and how it finds its files.
    has(
        &external,
        &[
            "A script runs where the skill's instructions say",
            "runs in that repository",
            "It does not run in the mapped folder",
            "finds its own files from its real location",
            "makes the skill set edited",
            "Cloudless never runs scripts",
        ],
    );
    assert!(!external.contains("A script run through a link runs in the mapped folder"));
    // c. The link rules apply whoever makes the links.
    has(
        &external,
        &[
            "### Who makes the links",
            "whoever makes the links",
            "setup or onboarding script",
            "Never replace an entry you didn't make",
        ],
    );

    // d. Acknowledging on a headless Installation, through the operator CLI.
    let revisions = section("## Revisions and publishing");
    has(
        &revisions,
        &[
            "### Script changes on a headless Installation",
            "`waiting_for_acknowledgement`",
            "not Ports, so `cdls` cannot call them",
            "cloudless-headless --data-dir <dir> package request",
            "--contract-digest",
            "package schema",
            "`skillset.review` with `skillSetId`",
            "`revisionId`",
            "`secrets`",
            "`skillset.acknowledge` with `skillSetId` and that `revisionId`",
            "skillsets.revision_changed",
            "Acknowledging is the person's decision. Do it only when the person asks you to.",
        ],
    );

    // e. The ten guidelines for script authors.
    let scripts = section("## Scripts in a skill set");
    has(
        &scripts,
        &[
            "`node >= 20`",
            "Need nothing installed",
            "`import.meta.url`",
            "pwd -P",
            "explicit option",
            "Never write into the skill set",
            "per-user folder",
            "One entry point with subcommands",
            "JSON output",
            "exit codes",
            "Share code through a skill",
            "POSIX `sh` for Mac and Linux",
            "`sed -i` without a suffix",
            "`readlink -f`",
            "Decide about tests deliberately",
            "`ignore`",
            "agent-neutral",
            "Batch script changes",
            "revision summary",
            "headless ones included",
        ],
    );
    for number in 1..=10 {
        assert!(
            scripts.contains(&format!("\n{number}. **")),
            "guideline {number}"
        );
    }
    assert!(!scripts.contains("\n11. "));

    // f. The preparation pass checks the scripts, and changes nothing first.
    has(
        &section("## Prepare a skill collection used outside Cloudless"),
        &[
            "Check the scripts against \"Scripts in a skill set\"",
            "guidelines 2, 3, 4 and 7",
            "what you found in the scripts",
            "approves your proposal (step 7)",
        ],
    );
}

#[test]
fn the_state_follows_the_most_pressing_condition() {
    let mut unmapped = summary(false);
    assert_eq!(state(&unmapped), "unmapped");
    unmapped.joining = true;
    assert_eq!(state(&unmapped), "joining");
    let mut mapped = summary(true);
    assert_eq!(state(&mapped), "in_step");
    mapped.edited = true;
    assert_eq!(state(&mapped), "edited");
    mapped.split = true;
    assert_eq!(state(&mapped), "split");
    for (incoming, expected) in [
        ("held", "held"),
        ("needs_ack", "waiting_for_acknowledgement"),
        ("applying", "applying"),
        ("failed", "apply_failed"),
    ] {
        mapped.incoming = Some(incoming);
        assert_eq!(state(&mapped), expected);
    }
}

#[test]
fn an_agent_sees_only_switched_on_skill_sets_and_no_folder() {
    let mut on = summary(true);
    on.id = "1".repeat(32);
    on.agent_enabled = true;
    let off = summary(true);
    let person = skill_set_list(vec![on.clone(), off.clone()], Viewer::Person);
    assert_eq!(person.skill_sets.len(), 2);
    assert!(person.skill_sets.iter().all(|entry| entry.folder.is_some()));
    let agent = skill_set_list(vec![on, off], Viewer::Agent);
    assert_eq!(agent.skill_sets.len(), 1);
    assert_eq!(agent.skill_sets[0].skill_set_id, "1".repeat(32));
    assert!(agent.skill_sets[0].folder.is_none());
    let encoded = serde_json::to_value(&agent).unwrap();
    assert!(encoded["skillSets"][0].get("folder").is_none());
}

#[test]
fn skills_outside_the_layout_are_a_problem_an_agent_can_see() {
    let mut outside = summary(true);
    outside.agent_enabled = true;
    outside.outside_skills = 21;
    for viewer in [Viewer::Person, Viewer::Agent] {
        let listed = skill_set_list(vec![outside.clone()], viewer);
        assert_eq!(
            listed.skill_sets[0].problem.as_deref(),
            Some("skills_outside_layout")
        );
    }
    // A problem with the folder itself comes first.
    let mut broken = outside.clone();
    broken.problem = Some("manifest_invalid".into());
    let listed = skill_set_list(vec![broken], Viewer::Person);
    assert_eq!(
        listed.skill_sets[0].problem.as_deref(),
        Some("manifest_invalid")
    );
    // Not mapped here: nothing was scanned, so nothing is reported.
    let mut unmapped = outside;
    unmapped.folder = None;
    let listed = skill_set_list(vec![unmapped], Viewer::Person);
    assert_eq!(listed.skill_sets[0].problem, None);
    // The layout as recommended.
    let listed = skill_set_list(vec![summary(true)], Viewer::Person);
    assert_eq!(listed.skill_sets[0].problem, None);
}

#[test]
fn skill_files_in_the_wrong_case_are_a_problem_an_agent_can_see() {
    let mut misnamed = summary(true);
    misnamed.agent_enabled = true;
    misnamed.misnamed_skills = 2;
    for viewer in [Viewer::Person, Viewer::Agent] {
        let listed = skill_set_list(vec![misnamed.clone()], viewer);
        assert_eq!(
            listed.skill_sets[0].problem.as_deref(),
            Some("skill_md_case")
        );
    }
    // Skills outside the layout come first: the preparation pass fixes both.
    let mut both = misnamed.clone();
    both.outside_skills = 3;
    let listed = skill_set_list(vec![both], Viewer::Person);
    assert_eq!(
        listed.skill_sets[0].problem.as_deref(),
        Some("skills_outside_layout")
    );
    // A problem with the folder itself comes first of all.
    let mut broken = misnamed.clone();
    broken.problem = Some("unreadable".into());
    let listed = skill_set_list(vec![broken], Viewer::Person);
    assert_eq!(listed.skill_sets[0].problem.as_deref(), Some("unreadable"));
    // Not mapped here: nothing is reported.
    let mut unmapped = misnamed;
    unmapped.folder = None;
    let listed = skill_set_list(vec![unmapped], Viewer::Person);
    assert_eq!(listed.skill_sets[0].problem, None);
}

fn incoming(changes: usize, secrets_each: usize, edits: usize) -> IncomingReview {
    use crate::apply::ReviewChange;
    IncomingReview {
        revision_id: "a".repeat(64),
        number: 3,
        sent_at: 7,
        publisher: "P".repeat(400),
        summary: "Clearer".into(),
        base_number: 2,
        folder: "/home/someone/kit".into(),
        state: "needs_ack",
        changes: (0..changes)
            .map(|index| ReviewChange {
                path: format!("skills/plan/{index}.sh"),
                change: Change::Modified,
                script: true,
                executable: true,
                size: 10,
                secrets: (0..secrets_each)
                    .map(|line| Finding {
                        line: u32::try_from(line + 1).unwrap(),
                        label: "L".repeat(80),
                    })
                    .collect(),
                checked: true,
            })
            .collect(),
        scripts: changes as u64,
        acknowledged: false,
        edits: (0..edits)
            .map(|index| PathChange {
                path: format!("notes/{index}.md"),
                change: Change::Added,
                script: false,
            })
            .collect(),
        edits_token: "b".repeat(64),
        overlapping: vec!["README.md".into()],
    }
}

#[test]
fn a_review_shows_no_folder_or_token_and_words_its_state_as_the_ports_do() {
    let value = serde_json::to_value(revision_review("0".repeat(32), incoming(2, 1, 1))).unwrap();
    assert_eq!(value["state"], "waiting_for_acknowledgement");
    assert!(value.get("folder").is_none());
    assert!(value.get("editsToken").is_none());
    assert_eq!(value["publisher"].as_str().unwrap().chars().count(), 256);
    assert_eq!(value["changeCount"], 2);
    assert_eq!(value["changes"][0]["change"], "modified");
    assert_eq!(value["changes"][0]["secrets"][0]["line"], 1);
    assert_eq!(value["edits"][0]["change"], "added");
    assert_eq!(value["overlapping"], serde_json::json!(["README.md"]));
    assert_eq!(value["truncated"], false);
    for (from, to) in [
        ("held", "held"),
        ("needs_ack", "waiting_for_acknowledgement"),
        ("applying", "applying"),
        ("failed", "apply_failed"),
    ] {
        assert_eq!(incoming_state(from), to);
    }
}

#[test]
fn a_large_review_is_bounded_and_says_so() {
    // Many changes, each with the most findings: the byte budget cuts the list.
    let review = revision_review("0".repeat(32), incoming(3_000, 20, 3_000));
    assert!(review.truncated);
    assert_eq!(review.change_count, 3_000);
    assert_eq!(review.edit_count, 3_000);
    assert!(review.changes.len() < 3_000);
    let bytes = serde_json::to_vec(&review).unwrap().len();
    assert!(bytes < PORT_VALUE_BYTES / 2, "{bytes} bytes");
    // Small entries: the count bound cuts the list.
    let review = revision_review("0".repeat(32), incoming(0, 0, 3_000));
    assert!(review.truncated);
    assert_eq!(review.edits.len(), MAX_REVIEW_ENTRIES);
    assert_eq!(review.overlapping, vec!["README.md".to_owned()]);
    assert!(serde_json::to_vec(&review).unwrap().len() < PORT_VALUE_BYTES / 2);
}
