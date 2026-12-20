//! The shape of one skill set's history (ADR 0059, "The latest revision is chosen the same way
//! everywhere").
//!
//! - A **tip** is a revision that no other revision names as its parent or closes.
//! - The **latest** revision is the tip with the greatest `(order_key, record_id)`.
//! - There is a **split** when there is more than one tip.
//!
//! A pure function of the projected revisions, so every Installation that opened the same records
//! sees the same tips, whatever order they arrived in. A `closes` entry counts only when it names
//! a revision of the same skill set that comes earlier in the order: an entry naming a revision
//! that has not arrived is ignored until it does, and no set of records can close every tip. The
//! revision with the greatest `(order_key, record_id)` is therefore always a tip (a parent always
//! comes earlier, too), and always the latest.

use std::collections::BTreeSet;

use super::codec::MAX_CLOSES;
use super::projection::{Projected, Projection};
use crate::folder::codec::hex;

/// Where a revision that is not the latest or one of its ancestors stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    /// A tip other than the latest: the split is not resolved.
    Other,
    /// A later revision closed it: the split it made is resolved.
    Merged,
    /// An earlier revision on a branch.
    Side,
}

impl Branch {
    /// The name the page uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Other => "other",
            Self::Merged => "merged",
            Self::Side => "side",
        }
    }
}

/// One skill set's history: its tips, what is closed, and the latest revision's line.
#[derive(Debug, Clone)]
pub struct History<'a> {
    /// Newest first by `(order_key, record_id)`. The first is the latest.
    tips: Vec<&'a Projected>,
    /// Revisions a later revision closes.
    closed: BTreeSet<&'a str>,
    /// The latest revision and its ancestors.
    main_line: BTreeSet<&'a str>,
    projection: &'a Projection,
}

fn key(revision: &Projected) -> (&str, &str) {
    (revision.order.as_str(), revision.id.as_str())
}

impl<'a> History<'a> {
    /// The history of one skill set.
    #[must_use]
    pub fn of(projection: &'a Projection, skill_set_id: &str) -> Self {
        let revisions = projection.of(skill_set_id);
        let mut named: BTreeSet<&str> = BTreeSet::new();
        let mut closed: BTreeSet<&str> = BTreeSet::new();
        for revision in &revisions {
            if let Some(parent) = &revision.parent {
                named.insert(parent.as_str());
            }
            for close in &revision.revision.closes {
                let Some(target) = projection.revisions.get(&hex(close)) else {
                    continue;
                };
                if target.skill_set_id == revision.skill_set_id && key(target) < key(revision) {
                    named.insert(target.id.as_str());
                    closed.insert(target.id.as_str());
                }
            }
        }
        let tips: Vec<&Projected> = revisions
            .into_iter()
            .filter(|revision| !named.contains(revision.id.as_str()))
            .collect();
        let mut main_line = BTreeSet::new();
        let mut next = tips.first().copied();
        while let Some(revision) = next {
            if !main_line.insert(revision.id.as_str()) {
                break;
            }
            next = revision
                .parent
                .as_ref()
                .and_then(|parent| projection.revisions.get(parent));
        }
        Self {
            tips,
            closed,
            main_line,
            projection,
        }
    }

    /// The latest revision: the tip with the greatest `(order_key, record_id)`.
    #[must_use]
    pub fn latest(&self) -> Option<&'a Projected> {
        self.tips.first().copied()
    }

    /// The tips other than the latest, newest first.
    #[must_use]
    pub fn others(&self) -> &[&'a Projected] {
        self.tips.get(1..).unwrap_or_default()
    }

    /// Every tip, newest first.
    #[must_use]
    pub fn tips(&self) -> &[&'a Projected] {
        &self.tips
    }

    /// Whether the history split: more than one tip.
    #[must_use]
    pub fn split(&self) -> bool {
        self.tips.len() > 1
    }

    /// Where a revision stands when it is not the latest or one of its ancestors.
    #[must_use]
    pub fn branch(&self, revision_id: &str) -> Option<Branch> {
        if self.main_line.contains(revision_id) {
            None
        } else if self.tips.iter().any(|tip| tip.id == revision_id) {
            Some(Branch::Other)
        } else if self.closed.contains(revision_id) {
            Some(Branch::Merged)
        } else {
            Some(Branch::Side)
        }
    }

    /// The latest revision's nearest ancestor (or itself) that `other` descends from: where the
    /// history split. `None` when they share no ancestor.
    #[must_use]
    pub fn fork_point(&self, other: &Projected) -> Option<&'a Projected> {
        let mut seen = BTreeSet::new();
        let mut next = Some(other.id.as_str());
        while let Some(id) = next {
            if !seen.insert(id) {
                return None;
            }
            let revision = self.projection.revisions.get(id)?;
            if self.main_line.contains(id) {
                return Some(revision);
            }
            next = revision.parent.as_deref();
        }
        None
    }

    /// What a revision published on the latest closes: every other tip, up to the
    /// [`MAX_CLOSES`] newest, as record IDs in ascending order (the codec's order). Any older
    /// tips stay tips, and the split stays until someone publishes again.
    #[must_use]
    pub fn closes(&self) -> Vec<String> {
        let mut closes: Vec<String> = self
            .others()
            .iter()
            .take(MAX_CLOSES)
            .map(|tip| tip.id.clone())
            .collect();
        closes.sort();
        closes
    }
}
