//! What happens to an incoming revision (ADR 0059, "Applying incoming revisions").
//!
//! A pure function of the copy's base revision, the latest revision, whether the copy has local
//! edits (drift), and whether this Installation acknowledged the latest revision:
//!
//! 1. The base is the latest: in step. Local edits are shown, and nothing comes in.
//! 2. The copy has local edits: the latest revision is **held**.
//! 3. The change from the base to the latest changes a script, and it was not acknowledged: it
//!    **needs acknowledgement**.
//! 4. Otherwise it is **applied** automatically.
//!
//! Joining counts as the acknowledgement of the first download, so it never reaches this policy.

use crate::revision::Projected;
use crate::revision::projection::changes_scripts;

/// What to do with the latest revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The copy is based on the latest revision.
    InStep,
    /// The copy has unpublished edits: the latest revision waits until they are published or
    /// overwritten.
    Held,
    /// The change from the base changes a script: it waits for this Person to acknowledge it.
    NeedsAck,
    /// Apply the latest revision now, without asking.
    Apply,
}

impl Decision {
    /// The name the page uses, or `None` in step.
    #[must_use]
    pub const fn as_str(self) -> Option<&'static str> {
        match self {
            Self::InStep => None,
            Self::Held => Some("held"),
            Self::NeedsAck => Some("needs_ack"),
            Self::Apply => Some("applying"),
        }
    }
}

/// Decides what happens to `latest` for a copy based on `base`.
#[must_use]
pub fn decide(base: &Projected, latest: &Projected, drift: bool, acknowledged: bool) -> Decision {
    if base.id == latest.id {
        Decision::InStep
    } else if drift {
        Decision::Held
    } else if changes_scripts(Some(&base.revision), &latest.revision) && !acknowledged {
        Decision::NeedsAck
    } else {
        Decision::Apply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revision::{Revision, RevisionFile};

    fn revision(id: u8, files: &[(&str, u8, bool)]) -> Projected {
        Projected {
            id: format!("{id:064x}"),
            order: format!("{id:082x}"),
            skill_set_id: "ab".repeat(16),
            parent: None,
            number: u64::from(id),
            changes_scripts: false,
            revision: Revision {
                author: [1; 32],
                nonce: [id; 16],
                skill_set_id: [0xab; 16],
                sent_at: 1,
                parent: None,
                closes: Vec::new(),
                name: "Kit".to_owned(),
                summary: String::new(),
                files: files
                    .iter()
                    .map(|(path, byte, executable)| RevisionFile {
                        path: (*path).to_owned(),
                        blob_id: [*byte; 32],
                        sha256: [*byte; 32],
                        size: 1,
                        executable: *executable,
                    })
                    .collect(),
            },
        }
    }

    /// Every combination of: on the latest, local drift, a script change, acknowledged.
    #[test]
    fn the_policy_covers_every_combination() {
        let base = revision(1, &[("README.md", 1, false), ("run.sh", 2, false)]);
        let plain = revision(2, &[("README.md", 3, false), ("run.sh", 2, false)]);
        let script = revision(3, &[("README.md", 1, false), ("run.sh", 4, false)]);
        use Decision::{Apply, Held, InStep, NeedsAck};
        // (latest, drift, acknowledged, expected)
        let table: [(&Projected, bool, bool, Decision); 12] = [
            // In step: nothing comes in, whatever else holds.
            (&base, false, false, InStep),
            (&base, false, true, InStep),
            (&base, true, false, InStep),
            (&base, true, true, InStep),
            // A plain change applies unless there are local edits.
            (&plain, false, false, Apply),
            (&plain, false, true, Apply),
            (&plain, true, false, Held),
            (&plain, true, true, Held),
            // A script change waits for acknowledgement; local edits hold it first.
            (&script, false, false, NeedsAck),
            (&script, false, true, Apply),
            (&script, true, false, Held),
            (&script, true, true, Held),
        ];
        for (latest, drift, acknowledged, expected) in table {
            assert_eq!(
                decide(&base, latest, drift, acknowledged),
                expected,
                "latest {} drift {drift} acknowledged {acknowledged}",
                latest.number
            );
        }
    }

    #[test]
    fn every_kind_of_script_change_needs_acknowledgement() {
        let base = revision(
            1,
            &[
                ("README.md", 1, false),
                ("run.sh", 2, false),
                ("tool", 5, true),
            ],
        );
        let cases = [
            (
                "a script added",
                revision(
                    2,
                    &[
                        ("README.md", 1, false),
                        ("run.sh", 2, false),
                        ("tool", 5, true),
                        ("new.py", 6, false),
                    ],
                ),
            ),
            (
                "a script removed",
                revision(3, &[("README.md", 1, false), ("tool", 5, true)]),
            ),
            (
                "a script modified",
                revision(
                    4,
                    &[
                        ("README.md", 1, false),
                        ("run.sh", 7, false),
                        ("tool", 5, true),
                    ],
                ),
            ),
            (
                "an executable file modified",
                revision(
                    5,
                    &[
                        ("README.md", 1, false),
                        ("run.sh", 2, false),
                        ("tool", 8, true),
                    ],
                ),
            ),
            (
                "an executable flag set",
                revision(
                    6,
                    &[
                        ("README.md", 1, true),
                        ("run.sh", 2, false),
                        ("tool", 5, true),
                    ],
                ),
            ),
            (
                "an executable flag cleared",
                revision(
                    7,
                    &[
                        ("README.md", 1, false),
                        ("run.sh", 2, false),
                        ("tool", 5, false),
                    ],
                ),
            ),
        ];
        for (what, latest) in cases {
            assert_eq!(
                decide(&base, &latest, false, false),
                Decision::NeedsAck,
                "{what}"
            );
            assert_eq!(
                decide(&base, &latest, false, true),
                Decision::Apply,
                "{what}"
            );
        }
        let docs = revision(
            8,
            &[
                ("README.md", 9, false),
                ("run.sh", 2, false),
                ("tool", 5, true),
                ("notes.md", 3, false),
            ],
        );
        assert_eq!(decide(&base, &docs, false, false), Decision::Apply);
    }
}
