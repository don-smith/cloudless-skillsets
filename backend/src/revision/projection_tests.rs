//! The projection: the same revisions and numbers in every arrival order, authors and parents
//! that arrive late, Agent authors quarantined, and invalid parents.

use cloudless_package_sdk::capabilities::principals::{AuthorResolution, PrincipalKind};

use super::codec::{PURPOSE, Revision, RevisionFile};
use super::projection::{Opened, Projection, changes_scripts};
use crate::folder::codec::hex;

const PERSON: [u8; 32] = [0x11; 32];
const AGENT: [u8; 32] = [0x12; 32];
const SET: [u8; 16] = [0x0a; 16];
const OTHER_SET: [u8; 16] = [0x0b; 16];

fn id(n: u8) -> [u8; 32] {
    [n; 32]
}

fn order(n: u8) -> String {
    format!("{n:082x}")
}

fn file(path: &str, sha: u8, executable: bool) -> RevisionFile {
    RevisionFile {
        path: path.to_owned(),
        blob_id: [sha; 32],
        sha256: [sha; 32],
        size: 1,
        executable,
    }
}

fn revision(set: [u8; 16], parent: Option<u8>, files: Vec<RevisionFile>) -> Revision {
    Revision {
        author: PERSON,
        nonce: [parent.unwrap_or(0); 16],
        skill_set_id: set,
        sent_at: 1,
        parent: parent.map(id),
        closes: Vec::new(),
        name: "Kit".to_owned(),
        summary: String::new(),
        files,
    }
}

fn person() -> AuthorResolution {
    AuthorResolution::Resolved {
        principal_id: "aa".repeat(32),
        kind: PrincipalKind::Person,
    }
}

fn opened(n: u8, revision: Revision, attribution: AuthorResolution) -> Opened {
    Opened {
        id: hex(&id(n)),
        order: order(n),
        author: hex(&revision.author),
        purpose: PURPOSE.to_owned(),
        revision: Ok(revision),
        attribution,
    }
}

fn chain() -> Vec<Opened> {
    vec![
        opened(
            1,
            revision(SET, None, vec![file("README.md", 1, false)]),
            person(),
        ),
        opened(
            2,
            revision(SET, Some(1), vec![file("README.md", 2, false)]),
            person(),
        ),
        opened(
            3,
            revision(
                SET,
                Some(2),
                vec![file("README.md", 2, false), file("run.sh", 3, false)],
            ),
            person(),
        ),
    ]
}

fn project(inputs: &[Opened]) -> Projection {
    let mut projection = Projection::default();
    for input in inputs {
        projection.inputs.insert(input.id.clone(), input.clone());
        projection.rebuild();
    }
    projection
}

#[test]
fn every_arrival_order_gives_the_same_numbers_and_latest() {
    let inputs = chain();
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut results = Vec::new();
    for arrival in orders {
        let arrived: Vec<Opened> = arrival.iter().map(|&i| inputs[i].clone()).collect();
        let projection = project(&arrived);
        let numbers: Vec<(String, u64)> = projection
            .revisions
            .values()
            .map(|r| (r.id.clone(), r.number))
            .collect();
        let latest = projection.latest(&hex(&SET)).map(|r| r.id.clone());
        results.push((numbers, latest));
    }
    assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
    let (numbers, latest) = &results[0];
    assert_eq!(
        numbers,
        &vec![(hex(&id(1)), 1), (hex(&id(2)), 2), (hex(&id(3)), 3)]
    );
    assert_eq!(latest.as_deref(), Some(hex(&id(3)).as_str()));
}

#[test]
fn a_child_waits_for_its_parent_and_is_shown_once_it_arrives() {
    let inputs = chain();
    let mut projection = project(&inputs[2..]);
    assert_eq!(projection.dispositions[&hex(&id(3))], "waiting_for_parent");
    assert!(projection.revisions.is_empty());
    projection
        .inputs
        .insert(inputs[1].id.clone(), inputs[1].clone());
    projection.rebuild();
    assert_eq!(projection.dispositions[&hex(&id(3))], "waiting_for_parent");
    projection
        .inputs
        .insert(inputs[0].id.clone(), inputs[0].clone());
    projection.rebuild();
    assert_eq!(projection.revisions.len(), 3);
    assert!(
        projection
            .dispositions
            .values()
            .all(|code| *code == "ready")
    );
}

#[test]
fn an_unknown_author_waits_and_a_late_resolution_shows_the_revision() {
    let mut first = chain()[0].clone();
    first.attribution = AuthorResolution::Unknown;
    let mut projection = project(&[first.clone(), chain()[1].clone()]);
    assert_eq!(projection.dispositions[&first.id], "waiting_for_author");
    // The child of a waiting parent waits too.
    assert_eq!(projection.dispositions[&hex(&id(2))], "waiting_for_parent");
    projection.inputs.get_mut(&first.id).unwrap().attribution = person();
    projection.rebuild();
    assert_eq!(projection.revisions.len(), 2);
}

#[test]
fn an_agent_author_is_quarantined_and_its_children_are_invalid() {
    let mut first = chain()[0].clone();
    first.attribution = AuthorResolution::Resolved {
        principal_id: "bb".repeat(32),
        kind: PrincipalKind::Agent,
    };
    let projection = project(&[first.clone(), chain()[1].clone()]);
    assert_eq!(
        projection.dispositions[&first.id],
        "revision_requires_person"
    );
    assert_eq!(projection.dispositions[&hex(&id(2))], "invalid_parent");
    assert!(projection.revisions.is_empty());

    let mut ambiguous = chain()[0].clone();
    ambiguous.attribution = AuthorResolution::Ambiguous;
    assert_eq!(
        project(std::slice::from_ref(&ambiguous)).dispositions[&ambiguous.id],
        "ambiguous_author"
    );
}

#[test]
fn the_signer_must_be_the_author_and_the_purpose_must_match() {
    let mut forged = chain()[0].clone();
    forged.author = hex(&AGENT);
    assert_eq!(
        project(std::slice::from_ref(&forged)).dispositions[&forged.id],
        "signer_or_purpose_mismatch"
    );
    let mut purpose = chain()[0].clone();
    purpose.purpose = "other.purpose".to_owned();
    assert_eq!(
        project(std::slice::from_ref(&purpose)).dispositions[&purpose.id],
        "signer_or_purpose_mismatch"
    );
    let mut malformed = chain()[0].clone();
    malformed.revision = Err(super::codec::CodecError::BadMagic);
    assert_eq!(
        project(std::slice::from_ref(&malformed)).dispositions[&malformed.id],
        "malformed"
    );
}

#[test]
fn a_parent_of_another_skill_set_or_a_later_order_is_invalid() {
    let other = opened(
        1,
        revision(OTHER_SET, None, vec![file("README.md", 1, false)]),
        person(),
    );
    let child = opened(
        2,
        revision(SET, Some(1), vec![file("README.md", 2, false)]),
        person(),
    );
    let projection = project(&[other, child.clone()]);
    assert_eq!(projection.dispositions[&child.id], "invalid_parent");

    // A parent later in the order than its child.
    let late_parent = opened(
        5,
        revision(SET, None, vec![file("README.md", 1, false)]),
        person(),
    );
    let early_child = opened(
        4,
        revision(SET, Some(5), vec![file("README.md", 2, false)]),
        person(),
    );
    let projection = project(&[late_parent, early_child.clone()]);
    assert_eq!(projection.dispositions[&early_child.id], "invalid_parent");
    // A revision naming itself as its parent.
    let own = opened(
        6,
        revision(SET, Some(6), vec![file("a", 1, false)]),
        person(),
    );
    assert_eq!(
        project(std::slice::from_ref(&own)).dispositions[&own.id],
        "invalid_parent"
    );
}

#[test]
fn latest_is_the_greatest_order_key_then_record_id() {
    let a = opened(1, revision(SET, None, vec![file("a", 1, false)]), person());
    let mut b = opened(
        2,
        revision(SET, Some(1), vec![file("a", 2, false)]),
        person(),
    );
    let mut c = opened(
        3,
        revision(SET, Some(1), vec![file("a", 3, false)]),
        person(),
    );
    // Equal Order Keys: the greater record ID wins.
    b.order = order(7);
    c.order = order(7);
    let projection = project(&[c.clone(), a, b]);
    assert_eq!(projection.latest(&hex(&SET)).unwrap().id, c.id);
    assert_eq!(projection.of(&hex(&SET))[0].id, c.id);
    assert_eq!(projection.latest_by_skill_set().len(), 1);
}

#[test]
fn script_changes_are_judged_against_the_parent() {
    let base = revision(
        SET,
        None,
        vec![file("README.md", 1, false), file("run.sh", 2, false)],
    );
    let readme = revision(
        SET,
        Some(1),
        vec![file("README.md", 9, false), file("run.sh", 2, false)],
    );
    let script = revision(
        SET,
        Some(1),
        vec![file("README.md", 1, false), file("run.sh", 9, false)],
    );
    let flag = revision(
        SET,
        Some(1),
        vec![file("README.md", 1, true), file("run.sh", 2, false)],
    );
    let removed = revision(SET, Some(1), vec![file("README.md", 1, false)]);
    let added = revision(
        SET,
        Some(1),
        vec![
            file("README.md", 1, false),
            file("run.sh", 2, false),
            file("x.py", 3, false),
        ],
    );
    assert!(!changes_scripts(Some(&base), &readme));
    assert!(changes_scripts(Some(&base), &script));
    assert!(changes_scripts(Some(&base), &flag));
    assert!(changes_scripts(Some(&base), &removed));
    assert!(changes_scripts(Some(&base), &added));
    assert!(changes_scripts(None, &base));
    assert!(!changes_scripts(
        None,
        &revision(SET, None, vec![file("README.md", 1, false)])
    ));
}
