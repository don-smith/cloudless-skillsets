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
