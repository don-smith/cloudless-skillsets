//! The history graph: the same tips and latest revision in every arrival order, closing resolves
//! a split, more than 16 tips, and `closes` entries that cannot count.

use cloudless_package_sdk::capabilities::principals::{AuthorResolution, PrincipalKind};

use super::codec::{PURPOSE, Revision, RevisionFile};
use super::graph::Branch;
use super::projection::{Opened, Projection};
use crate::folder::codec::hex;

const PERSON: [u8; 32] = [0x11; 32];
const SET: [u8; 16] = [0x0a; 16];
const OTHER_SET: [u8; 16] = [0x0b; 16];

fn id(n: u8) -> String {
    hex(&[n; 32])
}

/// Revision `n`, at Order Key `n`, on `parent`, closing `closes`.
fn opened(set: [u8; 16], n: u8, parent: Option<u8>, closes: &[u8]) -> Opened {
    let revision = Revision {
        author: PERSON,
        nonce: [n; 16],
        skill_set_id: set,
        sent_at: 1,
        parent: parent.map(|p| [p; 32]),
        closes: closes.iter().map(|c| [*c; 32]).collect(),
        name: "Kit".to_owned(),
        summary: String::new(),
        files: vec![RevisionFile {
            path: "README.md".to_owned(),
            blob_id: [n; 32],
            sha256: [n; 32],
            size: 1,
            executable: false,
        }],
    };
    Opened {
        id: id(n),
        order: format!("{n:082x}"),
        author: hex(&PERSON),
        purpose: PURPOSE.to_owned(),
        revision: Ok(revision),
        attribution: AuthorResolution::Resolved {
            principal_id: "aa".repeat(32),
            kind: PrincipalKind::Person,
        },
    }
}

/// Delivers the inputs one at a time, rebuilding after each, as records arrive.
fn arrive(inputs: &[Opened]) -> Projection {
    let mut projection = Projection::default();
    for input in inputs {
        projection.inputs.insert(input.id.clone(), input.clone());
        projection.rebuild();
    }
    projection
}

fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first.clone());
            all.push(tail);
        }
    }
    all
}

/// The tips, newest first, and whether there is a split.
fn shape(projection: &Projection) -> (Vec<String>, bool) {
    let history = projection.history(&hex(&SET));
    (
        history.tips().iter().map(|tip| tip.id.clone()).collect(),
        history.split(),
    )
}

/// 1 ← 2 ← 4 and 1 ← 3: Ana published 2 and then 4, Ben published 3 from 1 offline.
fn split_history() -> Vec<Opened> {
    vec![
        opened(SET, 1, None, &[]),
        opened(SET, 2, Some(1), &[]),
        opened(SET, 3, Some(1), &[]),
        opened(SET, 4, Some(2), &[]),
    ]
}

#[test]
fn every_arrival_order_gives_the_same_latest_and_split() {
    for arrival in permutations(&split_history()) {
        let projection = arrive(&arrival);
        assert_eq!(shape(&projection), (vec![id(4), id(3)], true));
        assert_eq!(projection.latest(&hex(&SET)).unwrap().id, id(4));
        assert_eq!(
            projection.latest_by_skill_set()[hex(&SET).as_str()].id,
            id(4)
        );
        let history = projection.history(&hex(&SET));
        assert_eq!(history.branch(&id(3)), Some(Branch::Other));
        assert_eq!(history.branch(&id(4)), None);
        assert_eq!(history.branch(&id(1)), None);
        assert_eq!(
            history
                .fork_point(&projection.revisions[&id(3)])
                .unwrap()
                .id,
            id(1)
        );
        assert_eq!(history.closes(), vec![id(3)]);
    }
}

#[test]
fn siblings_split_and_the_greater_order_key_is_the_latest() {
    for arrival in permutations(&split_history()[..3]) {
        let projection = arrive(&arrival);
        assert_eq!(shape(&projection), (vec![id(3), id(2)], true));
        let history = projection.history(&hex(&SET));
        let other = &projection.revisions[&id(2)];
        assert_eq!(history.fork_point(other).unwrap().id, id(1));
        assert_eq!(other.number, history.latest().unwrap().number);
    }
}

#[test]
fn publishing_on_the_latest_closes_the_other_tip_and_resolves_the_split() {
    let mut inputs = split_history();
    inputs.push(opened(SET, 5, Some(4), &[3]));
    for arrival in permutations(&inputs) {
        let projection = arrive(&arrival);
        assert_eq!(shape(&projection), (vec![id(5)], false));
        let history = projection.history(&hex(&SET));
        assert_eq!(history.branch(&id(3)), Some(Branch::Merged));
        assert_eq!(history.branch(&id(2)), None);
        assert!(history.closes().is_empty());
    }
}

#[test]
fn a_revision_on_a_branch_that_is_not_a_tip_is_a_side_revision() {
    // 1 ← 2 ← 6 (latest) and 1 ← 3 ← 4: revision 3 is on the branch, below its tip.
    let projection = arrive(&[
        opened(SET, 1, None, &[]),
        opened(SET, 2, Some(1), &[]),
        opened(SET, 3, Some(1), &[]),
        opened(SET, 4, Some(3), &[]),
        opened(SET, 6, Some(2), &[]),
    ]);
    let history = projection.history(&hex(&SET));
    assert_eq!(shape(&projection), (vec![id(6), id(4)], true));
    assert_eq!(history.branch(&id(3)), Some(Branch::Side));
    assert_eq!(history.branch(&id(4)), Some(Branch::Other));
    assert_eq!(
        history
            .fork_point(&projection.revisions[&id(4)])
            .unwrap()
            .id,
        id(1)
    );
}

#[test]
fn more_than_sixteen_tips_close_the_sixteen_newest_and_the_rest_stay() {
    // Twenty revisions 2..=21, all published from revision 1.
    let mut inputs = vec![opened(SET, 1, None, &[])];
    inputs.extend((2..=21).map(|n| opened(SET, n, Some(1), &[])));
    let projection = arrive(&inputs);
    let history = projection.history(&hex(&SET));
    assert_eq!(history.tips().len(), 20);
    assert_eq!(history.latest().unwrap().id, id(21));
    let closes = history.closes();
    assert_eq!(closes, (5..=20).map(id).collect::<Vec<_>>());
    assert!(closes.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(!closes.contains(&id(21)), "never the parent");

    // Publishing on 21 closes 5..=20; 2, 3 and 4 stay tips.
    let mut closes_bytes: Vec<u8> = (5..=20).collect();
    inputs.push(opened(SET, 22, Some(21), &closes_bytes));
    let projection = arrive(&inputs);
    assert_eq!(
        shape(&projection),
        (vec![id(22), id(4), id(3), id(2)], true)
    );
    assert_eq!(
        projection.history(&hex(&SET)).closes(),
        vec![id(2), id(3), id(4)]
    );

    // Publishing again resolves it.
    closes_bytes = vec![2, 3, 4];
    inputs.push(opened(SET, 23, Some(22), &closes_bytes));
    assert_eq!(shape(&arrive(&inputs)), (vec![id(23)], false));
}

#[test]
fn a_closes_entry_counts_only_once_its_revision_arrives() {
    let root = opened(SET, 1, None, &[]);
    let closer = opened(SET, 3, Some(1), &[2]);
    let late = opened(SET, 2, Some(1), &[]);
    // Revision 2 has not arrived: its entry is ignored, and nothing panics.
    let projection = arrive(&[root.clone(), closer.clone()]);
    assert_eq!(shape(&projection), (vec![id(3)], false));
    // It arrives: it is closed already, so there is no split.
    let projection = arrive(&[root, closer, late]);
    assert_eq!(shape(&projection), (vec![id(3)], false));
    assert_eq!(
        projection.history(&hex(&SET)).branch(&id(2)),
        Some(Branch::Merged)
    );
}

#[test]
fn a_closes_entry_cannot_name_a_later_revision_or_another_skill_set() {
    let projection = arrive(&[
        opened(SET, 1, None, &[]),
        // Names 3, which comes later in the order: ignored, so 3 cannot be closed by 2 while 2 is
        // closed by 3, and there is always a tip.
        opened(SET, 2, Some(1), &[3, 9]),
        opened(SET, 3, Some(1), &[2]),
        opened(OTHER_SET, 9, None, &[]),
        // Names revision 9 of another skill set: ignored.
        opened(SET, 4, Some(1), &[9]),
    ]);
    assert_eq!(shape(&projection), (vec![id(4), id(3)], true));
    assert_eq!(
        projection.history(&hex(&OTHER_SET)).tips().len(),
        1,
        "the other skill set keeps its tip"
    );
}

#[test]
fn an_unknown_skill_set_has_no_history() {
    let projection = Projection::default();
    let history = projection.history(&hex(&SET));
    assert!(history.latest().is_none());
    assert!(!history.split());
    assert!(history.others().is_empty());
    assert!(history.closes().is_empty());
}
