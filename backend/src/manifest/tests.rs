use std::fs;

use super::*;

fn problems(json: &str) -> Vec<&'static str> {
    parse(json.as_bytes())
        .unwrap_err()
        .into_iter()
        .map(Problem::code)
        .collect()
}

#[test]
fn a_manifest_needs_a_name_of_1_to_80_characters() {
    let manifest = parse(br#"{"name":"  MyFlow  "}"#).unwrap();
    assert_eq!(manifest.name, "MyFlow");
    assert_eq!(manifest.description, None);
    assert!(manifest.ignore.is_empty());

    let longest = "é".repeat(MAX_NAME_CHARS);
    assert_eq!(
        parse(format!(r#"{{"name":"{longest}"}}"#).as_bytes())
            .unwrap()
            .name,
        longest
    );

    assert_eq!(
        problems(&format!(r#"{{"name":"{longest}x"}}"#)),
        ["name_invalid"]
    );
    assert_eq!(problems(r#"{"name":""}"#), ["name_missing"]);
    assert_eq!(problems(r#"{"name":"   "}"#), ["name_missing"]);
    assert_eq!(problems(r#"{"name":null}"#), ["name_missing"]);
    assert_eq!(problems(r"{}"), ["name_missing"]);
    assert_eq!(problems(r#"{"name":7}"#), ["name_invalid"]);
    assert_eq!(problems(r#"{"name":"a\nb"}"#), ["name_invalid"]);
}

#[test]
fn description_and_ignore_are_optional_and_checked() {
    let manifest = parse(
        br#"{"name":"Kit","description":" Design tools ","ignore":["dist/","!keep.log"],"future":true}"#,
    )
    .unwrap();
    assert_eq!(manifest.description.as_deref(), Some("Design tools"));
    assert_eq!(manifest.ignore, ["dist/", "!keep.log"]);

    assert_eq!(
        problems(r#"{"name":"Kit","description":5}"#),
        ["description_invalid"]
    );
    let long = "d".repeat(MAX_DESCRIPTION_CHARS + 1);
    assert_eq!(
        problems(&format!(r#"{{"name":"Kit","description":"{long}"}}"#)),
        ["description_invalid"]
    );
    assert_eq!(
        problems(r#"{"name":"Kit","ignore":"dist/"}"#),
        ["ignore_invalid"]
    );
    assert_eq!(
        problems(r#"{"name":"Kit","ignore":[1]}"#),
        ["ignore_invalid"]
    );
    assert_eq!(
        problems(r#"{"name":"Kit","ignore":[""]}"#),
        ["ignore_invalid"]
    );
    let many = vec!["\"x\""; MAX_PATTERNS + 1].join(",");
    assert_eq!(
        problems(&format!(r#"{{"name":"Kit","ignore":[{many}]}}"#)),
        ["ignore_invalid"]
    );
    // Several problems are reported together.
    assert_eq!(
        problems(r#"{"description":5,"ignore":2}"#),
        ["name_missing", "description_invalid", "ignore_invalid"]
    );
}

#[test]
fn a_manifest_must_be_a_json_object() {
    assert_eq!(problems("not json"), ["manifest_not_json"]);
    assert_eq!(problems("[1]"), ["manifest_not_object"]);
    assert_eq!(problems("\"MyFlow\""), ["manifest_not_object"]);
}

#[test]
fn reading_a_folder_requires_the_manifest_and_the_readme() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let codes = |result: Result<Manifest, Vec<Problem>>| -> Vec<&'static str> {
        result.unwrap_err().into_iter().map(Problem::code).collect()
    };
    assert_eq!(codes(read(path)), ["manifest_missing", "readme_missing"]);

    fs::write(path.join(MANIFEST), r#"{"name":"MyFlow"}"#).unwrap();
    assert_eq!(codes(read(path)), ["readme_missing"]);

    fs::create_dir(path.join(README)).unwrap();
    assert_eq!(
        codes(read(path)),
        ["readme_missing"],
        "a folder is not a README"
    );
    fs::remove_dir(path.join(README)).unwrap();
    fs::write(path.join(README), "# MyFlow\n").unwrap();
    assert_eq!(read(path).unwrap().name, "MyFlow");

    fs::write(
        path.join(MANIFEST),
        vec![b' '; usize::try_from(MAX_MANIFEST_BYTES).unwrap() + 1],
    )
    .unwrap();
    assert_eq!(codes(read(path)), ["manifest_too_large"]);
}

#[cfg(unix)]
#[test]
fn a_linked_manifest_or_readme_does_not_count() {
    use std::os::unix::fs::symlink;
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("m.json"), r#"{"name":"Elsewhere"}"#).unwrap();
    fs::write(outside.path().join("r.md"), "# R").unwrap();
    let root = tempfile::tempdir().unwrap();
    symlink(outside.path().join("m.json"), root.path().join(MANIFEST)).unwrap();
    symlink(outside.path().join("r.md"), root.path().join(README)).unwrap();
    let codes: Vec<_> = read(root.path())
        .unwrap_err()
        .into_iter()
        .map(Problem::code)
        .collect();
    assert_eq!(codes, ["manifest_missing", "readme_missing"]);
}

#[test]
fn the_readme_is_returned_bounded() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(readme(root.path()), None);
    fs::write(root.path().join(README), "# Title\n").unwrap();
    assert_eq!(readme(root.path()), Some(("# Title\n".to_owned(), false)));
    fs::write(root.path().join(README), "a".repeat(MAX_README_BYTES + 10)).unwrap();
    let (text, truncated) = readme(root.path()).unwrap();
    assert!(truncated);
    assert_eq!(text.len(), MAX_README_BYTES);
}

#[test]
fn front_matter_reads_name_and_description_in_common_forms() {
    let plain = front_matter(
        "---\nname: plan\ndescription: Produce the plan. Use it after design.\n---\n# Body\n",
    )
    .unwrap();
    assert_eq!(plain.name.as_deref(), Some("plan"));
    assert_eq!(
        plain.description.as_deref(),
        Some("Produce the plan. Use it after design.")
    );

    let quoted = front_matter(
        "---\r\nname: \"quoted \\\"name\\\"\"\r\ndescription: 'It''s single: quoted'\r\nargument-hint: \"[x]\"\r\n---\r\n",
    )
    .unwrap();
    assert_eq!(quoted.name.as_deref(), Some("quoted \"name\""));
    assert_eq!(quoted.description.as_deref(), Some("It's single: quoted"));

    let folded = front_matter(
        "---\nname: review # a comment\nmetadata:\n  name: nested is skipped\ndescription: >-\n  First line\n  continues here.\n\n  New paragraph.\nlicense: MIT\n---\n",
    )
    .unwrap();
    assert_eq!(folded.name.as_deref(), Some("review"));
    assert_eq!(
        folded.description.as_deref(),
        Some("First line continues here.\nNew paragraph.")
    );

    let literal = front_matter("---\ndescription: |\n  one\n  two\nname: x\n---\n").unwrap();
    assert_eq!(literal.description.as_deref(), Some("one\ntwo"));

    let multiline_plain =
        front_matter("---\nname: x\ndescription: Use this skill\n  when the plan is ready.\n---\n")
            .unwrap();
    assert_eq!(
        multiline_plain.description.as_deref(),
        Some("Use this skill when the plan is ready.")
    );

    let bom = front_matter("\u{FEFF}---\nname: bom\n...\n").unwrap();
    assert_eq!(bom.name.as_deref(), Some("bom"));
}

#[test]
fn front_matter_must_open_and_close() {
    assert_eq!(front_matter("# No front matter\n"), None);
    assert_eq!(front_matter("---\nname: never closed\n"), None);
    assert_eq!(front_matter("\n---\nname: late\n---\n"), None);
    assert_eq!(front_matter("---\n---\n"), Some(FrontMatter::default()));
}

#[test]
fn the_skill_index_reads_each_skills_folder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    for (folder, text) in [
        (
            "plan",
            "---\nname: plan\ndescription: Produce the plan.\n---\n",
        ),
        ("verify", "---\nname: verify\n---\n"),
        ("bare", "# No front matter\n"),
        ("unnamed", "---\ndescription: No name.\n---\n"),
    ] {
        fs::create_dir_all(path.join("skills").join(folder)).unwrap();
        fs::write(path.join("skills").join(folder).join("SKILL.md"), text).unwrap();
    }
    let files = [
        "README.md",
        "skills/bare/SKILL.md",
        "skills/plan/SKILL.md",
        "skills/plan/scripts/run.sh",
        "skills/unnamed/SKILL.md",
        "skills/verify/SKILL.md",
        "skills/deep/nested/SKILL.md",
        "other/x/SKILL.md",
        "skills/SKILL.md",
        "skills/gone/SKILL.md",
    ];
    let index = skills(path, files);
    let summary: Vec<(&str, &str, Option<&str>, Option<&str>)> = index
        .iter()
        .map(|skill| {
            (
                skill.path.as_str(),
                skill.name.as_str(),
                skill.description.as_deref(),
                skill.problem,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("skills/bare", "bare", None, Some("front_matter_missing")),
            ("skills/gone", "gone", None, Some("unreadable")),
            ("skills/plan", "plan", Some("Produce the plan."), None),
            (
                "skills/unnamed",
                "unnamed",
                Some("No name."),
                Some("name_missing")
            ),
            ("skills/verify", "verify", None, Some("description_missing")),
        ]
    );
}

#[test]
fn a_draft_is_pretty_json_that_reads_back_and_a_short_readme() {
    let draft = draft("  My skills  ", Some("  Things we use.  ")).unwrap();
    assert_eq!(
        String::from_utf8(draft.manifest_bytes.clone()).unwrap(),
        "{\n  \"name\": \"My skills\",\n  \"description\": \"Things we use.\"\n}\n"
    );
    assert_eq!(parse(&draft.manifest_bytes).unwrap(), draft.manifest);
    assert_eq!(draft.readme, "# My skills\n\nThings we use.\n");

    let bare = draft_of("Kit", Some("   "));
    assert_eq!(
        String::from_utf8(bare.manifest_bytes).unwrap(),
        "{\n  \"name\": \"Kit\"\n}\n"
    );
    assert_eq!(bare.readme, "# Kit\n");
    assert_eq!(draft_of("Kit", None).manifest.description, None);
    // Quotes and backslashes are escaped, not written raw.
    let quoted = draft_of(r#"A "b" \ c"#, None);
    assert_eq!(parse(&quoted.manifest_bytes).unwrap().name, r#"A "b" \ c"#);
}

fn draft_of(name: &str, description: Option<&str>) -> Draft {
    draft(name, description).unwrap()
}

#[test]
fn a_draft_name_follows_the_manifest_rules() {
    let codes = |name: &str, description: Option<&str>| -> Vec<&'static str> {
        draft(name, description)
            .unwrap_err()
            .into_iter()
            .map(Problem::code)
            .collect()
    };
    assert_eq!(codes("", None), ["name_missing"]);
    assert_eq!(codes("   ", None), ["name_missing"]);
    assert_eq!(
        codes(&"x".repeat(MAX_NAME_CHARS + 1), None),
        ["name_invalid"]
    );
    assert_eq!(codes("two\nlines", None), ["name_invalid"]);
    assert_eq!(
        codes("Kit", Some(&"d".repeat(MAX_DESCRIPTION_CHARS + 1))),
        ["description_invalid"]
    );
    assert!(
        draft(
            &"é".repeat(MAX_NAME_CHARS),
            Some(&"d".repeat(MAX_DESCRIPTION_CHARS))
        )
        .is_ok()
    );
}

#[test]
fn the_suggested_name_is_the_first_readme_heading_or_the_folder_name() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("team kit");
    fs::create_dir(&root).unwrap();
    assert_eq!(suggested_name(&root), "team kit");

    fs::write(root.join(README), "Intro\n\n## Not this\n").unwrap();
    assert_eq!(suggested_name(&root), "team kit");

    fs::write(
        root.join(README),
        "```\n# inside a fence\n```\n## Second\n#NoSpace\n# MyFlow skills #\n# Later\n",
    )
    .unwrap();
    assert_eq!(suggested_name(&root), "MyFlow skills");

    let long = "n".repeat(MAX_NAME_CHARS + 20);
    fs::write(root.join(README), format!("# {long}\n")).unwrap();
    assert_eq!(suggested_name(&root).chars().count(), MAX_NAME_CHARS);
}

#[test]
fn skill_files_outside_the_layout_are_counted() {
    let files = [
        "README.md",
        "skillset.json",
        // Read as skills.
        "skills/plan/SKILL.md",
        "skills/verify/SKILL.md",
        // A skill's own file that happens to be named SKILL.md, such as a template.
        "skills/plan/templates/SKILL.md",
        // Outside the layout: none of these is read.
        "SKILL.md",
        "review/SKILL.md",
        "myflow/scope/SKILL.md",
        "skills/SKILL.md",
        "skills/group/inner/SKILL.md",
        // Not named SKILL.md.
        "notes/skill.md",
        "review/SKILL.md.bak",
    ];
    assert_eq!(outside_skills(files), 5);
    assert_eq!(outside_skills(["skills/plan/SKILL.md"]), 0);
    assert_eq!(outside_skills(Vec::<&str>::new()), 0);
}

#[test]
fn skill_files_named_in_the_wrong_case_are_counted() {
    let files = [
        "README.md",
        "skillset.json",
        "skills/plan/SKILL.md",
        // A skill's own file in its own subfolder, such as a template: not counted.
        "skills/plan/templates/skill.md",
        // Named in the wrong case, in the layout or outside it.
        "skills/review/skill.md",
        "skills/scope/Skill.md",
        "notes/skill.md",
        "skill.md",
        "skills/plan/skill.MD",
        // Right name, or another name.
        "skills/verify/SKILL.md",
        "review/SKILL.md",
        "notes/skills.md",
        "notes/myskill.md",
        "notes/skill.md.bak",
    ];
    assert_eq!(misnamed_skills(files), 5);
    assert_eq!(misnamed_skills(["skills/plan/SKILL.md"]), 0);
    assert_eq!(misnamed_skills(Vec::<&str>::new()), 0);
    // A wrong-case file is not also counted as outside the layout, and is never read as a skill.
    assert_eq!(outside_skills(["notes/skill.md", "skills/a/skill.md"]), 0);
}
