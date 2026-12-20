//! The revisions this Installation can show, rebuilt from every opened record.
//!
//! The rebuild is a pure function of the opened records and their attribution, evaluated in
//! Order Key order, never arrival order, so every Installation that opened the same records shows
//! the same revisions with the same numbers. A record that cannot be shown yet (unknown author,
//! missing parent) stays an input and is evaluated again on the next rebuild.

use std::collections::BTreeMap;

use cloudless_package_sdk::capabilities::principals::{AuthorResolution, PrincipalKind};

use super::codec::{CodecError, PURPOSE, Revision};
use crate::folder::codec::hex;
use crate::scripts::is_script;

/// One record the host opened, with what is known of its author.
#[derive(Debug, Clone)]
pub struct Opened {
    pub id: String,
    pub order: String,
    /// The record log's author: the signer key, lowercase hexadecimal.
    pub author: String,
    pub purpose: String,
    pub revision: Result<Revision, CodecError>,
    pub attribution: AuthorResolution,
}

/// One revision the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projected {
    pub id: String,
    pub order: String,
    /// The skill set ID, lowercase hexadecimal.
    pub skill_set_id: String,
    pub parent: Option<String>,
    /// The parent's number plus one; the first revision is 1.
    pub number: u64,
    /// Whether it adds, removes or modifies a script, or changes an executable flag, compared
    /// with its parent (with nothing, for the first revision).
    pub changes_scripts: bool,
    pub revision: Revision,
}

/// The opened records and what they show.
#[derive(Debug, Clone, Default)]
pub struct Projection {
    pub inputs: BTreeMap<String, Opened>,
    pub revisions: BTreeMap<String, Projected>,
    /// Why each input is or is not shown: `ready`, or a stable code.
    pub dispositions: BTreeMap<String, &'static str>,
}

/// Whether going from `before` to `after` changes a script (ADR 0059): a script added, removed
/// or modified, or an executable flag changed.
#[must_use]
pub fn changes_scripts(before: Option<&Revision>, after: &Revision) -> bool {
    let old: BTreeMap<&str, (&[u8; 32], bool)> = before
        .map(|revision| {
            revision
                .files
                .iter()
                .map(|file| (file.path.as_str(), (&file.sha256, file.executable)))
                .collect()
        })
        .unwrap_or_default();
    let new: BTreeMap<&str, (&[u8; 32], bool)> = after
        .files
        .iter()
        .map(|file| (file.path.as_str(), (&file.sha256, file.executable)))
        .collect();
    let changed =
        |path: &str, a: Option<&(&[u8; 32], bool)>, b: Option<&(&[u8; 32], bool)>| match (a, b) {
            (Some(a), Some(b)) => {
                a.1 != b.1 || (a.0 != b.0 && (is_script(path, a.1) || is_script(path, b.1)))
            }
            (Some(a), None) => is_script(path, a.1),
            (None, Some(b)) => is_script(path, b.1),
            (None, None) => false,
        };
    old.keys()
        .chain(new.keys())
        .any(|path| changed(path, old.get(path), new.get(path)))
}

impl Projection {
    /// Evaluates every input again.
    pub fn rebuild(&mut self) {
        self.revisions.clear();
        self.dispositions.clear();
        let inputs = std::mem::take(&mut self.inputs);
        let mut ordered: Vec<&Opened> = inputs.values().collect();
        ordered.sort_by(|a, b| (&a.order, &a.id).cmp(&(&b.order, &b.id)));
        for input in ordered {
            let code = self.evaluate(&inputs, input);
            self.dispositions.insert(input.id.clone(), code);
        }
        self.inputs = inputs;
    }

    fn evaluate(&mut self, inputs: &BTreeMap<String, Opened>, input: &Opened) -> &'static str {
        let revision = match &input.revision {
            Err(_) => return "malformed",
            Ok(revision) => revision,
        };
        if hex(&revision.author) != input.author || input.purpose != PURPOSE {
            return "signer_or_purpose_mismatch";
        }
        match &input.attribution {
            AuthorResolution::Unknown => return "waiting_for_author",
            AuthorResolution::Ambiguous => return "ambiguous_author",
            AuthorResolution::Resolved {
                kind: PrincipalKind::Agent,
                ..
            } => return "revision_requires_person",
            AuthorResolution::Resolved { .. } => {}
        }
        let skill_set_id = hex(&revision.skill_set_id);
        let (number, parent_id, changes) = match &revision.parent {
            None => (1, None, changes_scripts(None, revision)),
            Some(parent) => {
                let parent_id = hex(parent);
                if let Some(base) = self.revisions.get(&parent_id) {
                    if base.skill_set_id != skill_set_id || base.order >= input.order {
                        return "invalid_parent";
                    }
                    (
                        base.number + 1,
                        Some(parent_id),
                        changes_scripts(Some(&base.revision), revision),
                    )
                } else {
                    // A parent that is known and cannot become a revision, or that comes later in
                    // the order, makes this one invalid; an unknown or waiting one makes it wait.
                    let invalid = inputs.get(&parent_id).is_some_and(|base| {
                        (base.order.as_str(), base.id.as_str())
                            >= (input.order.as_str(), input.id.as_str())
                            || self.dispositions.get(&parent_id).is_some_and(|code| {
                                !code.starts_with("waiting") && *code != "ready"
                            })
                    });
                    return if invalid {
                        "invalid_parent"
                    } else {
                        "waiting_for_parent"
                    };
                }
            }
        };
        self.revisions.insert(
            input.id.clone(),
            Projected {
                id: input.id.clone(),
                order: input.order.clone(),
                skill_set_id,
                parent: parent_id,
                number,
                changes_scripts: changes,
                revision: revision.clone(),
            },
        );
        "ready"
    }

    /// The revisions of one skill set, newest first by `(order_key, record_id)`.
    #[must_use]
    pub fn of(&self, skill_set_id: &str) -> Vec<&Projected> {
        let mut found: Vec<&Projected> = self
            .revisions
            .values()
            .filter(|revision| revision.skill_set_id == skill_set_id)
            .collect();
        found.sort_by(|a, b| (&b.order, &b.id).cmp(&(&a.order, &a.id)));
        found
    }

    /// The latest revision of a skill set: the greatest `(order_key, record_id)`. Phase 5 makes
    /// this the greatest tip.
    #[must_use]
    pub fn latest(&self, skill_set_id: &str) -> Option<&Projected> {
        self.revisions
            .values()
            .filter(|revision| revision.skill_set_id == skill_set_id)
            .max_by(|a, b| (&a.order, &a.id).cmp(&(&b.order, &b.id)))
    }

    /// The latest revision of every shared skill set, by skill set ID.
    #[must_use]
    pub fn latest_by_skill_set(&self) -> BTreeMap<&str, &Projected> {
        let mut latest: BTreeMap<&str, &Projected> = BTreeMap::new();
        for revision in self.revisions.values() {
            let entry = latest
                .entry(revision.skill_set_id.as_str())
                .or_insert(revision);
            if (&revision.order, &revision.id) > (&entry.order, &entry.id) {
                *entry = revision;
            }
        }
        latest
    }
}
