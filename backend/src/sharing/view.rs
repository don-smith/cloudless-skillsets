//! What the page shows of sharing: the list with shared and available skill sets, the sharing
//! state of one skill set, and its revisions.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cloudless_package_sdk::BackendError;
use cloudless_package_sdk::capabilities::principals::PrincipalKind;
use serde::Serialize;

use super::Inner;
use super::publish::{PublicationView, view as publication_view};
use crate::service::{SkillSetView, lock, storage_error};
use crate::store::{JoinRow, SkillSetSummary};

/// The most revisions one `skillset.revisions` response lists, newest first.
pub const MAX_LISTED_REVISIONS: usize = 500;

/// Display labels of current Principals by signing key, or `None` when the lookup failed.
pub struct Names(Option<HashMap<String, String>>);

impl Names {
    /// A Person's name, `Person · <fingerprint>` for one without a name, or the key's first 12
    /// characters for a key no current Principal has (or when the lookup failed).
    #[must_use]
    pub fn label(&self, key: &str) -> String {
        self.0
            .as_ref()
            .and_then(|labels| labels.get(key).cloned())
            .unwrap_or_else(|| key.chars().take(12).collect())
    }
}

/// The labels of current Principals. Names are cosmetic, so a slow or failed lookup never holds
/// a response up for more than two seconds.
pub async fn names(inner: &Inner) -> Names {
    let Ok(Ok(snapshot)) =
        tokio::time::timeout(Duration::from_secs(2), inner.principals.current()).await
    else {
        return Names(None);
    };
    Names(Some(
        snapshot
            .principals
            .into_iter()
            .flat_map(|principal| {
                let label = principal.name.unwrap_or_else(|| {
                    let kind = match principal.kind {
                        PrincipalKind::Person => "Person",
                        PrincipalKind::Agent => "Agent",
                    };
                    format!("{kind} · {}", principal.fingerprint)
                });
                principal
                    .keys
                    .into_iter()
                    .map(move |key| (key, label.clone()))
            })
            .collect(),
    ))
}

/// Adds sharing to the list: a shared skill set gets its latest revision number, and a shared
/// skill set this Installation does not know yet is listed as `available`.
#[must_use]
pub fn list(
    inner: Option<&Inner>,
    mut local: Vec<SkillSetSummary>,
    joins: &[JoinRow],
) -> Vec<SkillSetSummary> {
    let Some(inner) = inner else {
        return local;
    };
    let projection = inner
        .projection
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let latest = projection.latest_by_skill_set();
    let joining = |id: &str| joins.iter().any(|join| join.skill_set_id == id);
    for summary in &mut local {
        if let Some(revision) = latest.get(summary.id.as_str()) {
            summary.sharing = if summary.folder.is_some() {
                "shared"
            } else {
                "available"
            };
            summary.revision = Some(revision.number);
            summary.joining = joining(&summary.id);
            summary.split = projection.history(&summary.id).split();
        }
    }
    for (id, revision) in latest {
        if local.iter().any(|summary| summary.id == id) {
            continue;
        }
        local.push(SkillSetSummary {
            id: id.to_owned(),
            name: revision.revision.name.clone(),
            folder: None,
            agent_enabled: false,
            problem: None,
            sharing: "available",
            revision: Some(revision.number),
            joining: joining(id),
            incoming: None,
            edited: false,
            split: projection.history(id).split(),
            outside_skills: 0,
            misnamed_skills: 0,
        });
    }
    local.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    local
}

/// One revision, in short.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionRef {
    pub revision_id: String,
    pub number: u64,
    pub sent_at: u64,
    pub publisher: String,
}

/// A join in progress.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinView {
    pub folder: String,
    pub revision_id: String,
    pub progress: String,
    pub present: u64,
    pub total: u64,
    pub error_code: Option<String>,
}

/// The sharing state of one skill set.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharingView {
    /// `private`, `shared` (mapped here), or `available` (shared, not mapped here).
    pub state: &'static str,
    /// Whether this activation can share at all.
    pub enabled: bool,
    pub latest: Option<RevisionRef>,
    /// The revision the mapped folder is based on, and its number when it is known.
    pub base_revision_id: Option<String>,
    pub base_number: Option<u64>,
    /// The mapped folder is based on the latest revision.
    pub on_latest: bool,
    pub publication: Option<PublicationView>,
    pub join: Option<JoinView>,
    /// What waits for the latest revision, when the copy is not based on it.
    pub incoming: Option<IncomingView>,
    /// How many paths differ between the folder and its base revision.
    pub edits: u64,
    /// The history split: it has tips other than the latest.
    pub split: Option<SplitView>,
}

/// The most other tips a split view lists.
pub const MAX_LISTED_TIPS: usize = 20;

/// A split history: the latest revision, the other tips, and where the newest of them split
/// from the latest revision's line.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitView {
    /// The number of the revision both lines start from, when they share one.
    pub from_number: Option<u64>,
    /// The other tips, newest first, at most [`MAX_LISTED_TIPS`].
    pub others: Vec<RevisionRef>,
    /// How many other tips there are. Publishing closes at most 16 of them.
    pub other_count: u64,
}

/// The latest revision while the copy is not based on it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingView {
    /// `held` (local edits), `needs_ack` (scripts change), `applying`, or `failed` (an apply
    /// stopped at a path that changed or could not be written).
    pub state: &'static str,
    pub revision: RevisionRef,
    pub summary: String,
    /// The change from the base changes a script.
    pub changes_scripts: bool,
    /// How many paths the change from the base touches.
    pub changed: u64,
    /// Paths edited here that the revision changes too, at most 20.
    pub overlapping: Vec<String>,
    /// While applying: `fetching` or `writing`.
    pub progress: Option<String>,
    pub present: u64,
    pub total: u64,
    pub error_code: Option<String>,
    pub error_path: Option<String>,
}

impl SharingView {
    /// Sharing for an activation without the sharing capabilities.
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            state: "private",
            enabled: false,
            latest: None,
            base_revision_id: None,
            base_number: None,
            on_latest: false,
            publication: None,
            join: None,
            incoming: None,
            edits: 0,
            split: None,
        }
    }
}

/// The sharing state of one skill set.
///
/// # Errors
///
/// Returns a storage error.
pub async fn sharing(inner: &Arc<Inner>, skill_set_id: &str) -> Result<SharingView, BackendError> {
    let worker = inner.clone();
    let id = skill_set_id.to_owned();
    let (mapped, base, intent, join) = super::blocking(move || {
        let store = lock(&worker.shared.store);
        let mapped = store
            .skill_set(&id)
            .map_err(|error| storage_error(&error))?
            .is_some_and(|row| row.mapping.is_some());
        let base = store
            .base_revision(&id)
            .map_err(|error| storage_error(&error))?;
        let intent = store
            .pending_intent(&id)
            .map_err(|error| storage_error(&error))?;
        let join = store
            .joins()
            .map_err(|error| storage_error(&error))?
            .into_iter()
            .find(|join| join.skill_set_id == id);
        Ok((mapped, base, intent, join))
    })
    .await?;
    let (latest, base_number, split) = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let history = projection.history(skill_set_id);
        let split = history.split().then(|| {
            let others = history.others();
            (
                history.fork_point(others[0]).map(|from| from.number),
                others
                    .iter()
                    .take(MAX_LISTED_TIPS)
                    .map(|&other| other.clone())
                    .collect::<Vec<_>>(),
                others.len() as u64,
            )
        });
        (
            history.latest().cloned(),
            base.as_ref()
                .and_then(|base| projection.revisions.get(base))
                .map(|revision| revision.number),
            split,
        )
    };
    let worker = inner.clone();
    let id = skill_set_id.to_owned();
    let assessment = super::blocking(move || crate::apply::assess(&worker, &id)).await?;
    let names = if latest.is_some() {
        Some(names(inner).await)
    } else {
        None
    };
    let label = |key: &[u8]| {
        names
            .as_ref()
            .map(|names| names.label(&crate::folder::codec::hex(key)))
            .unwrap_or_default()
    };
    let incoming = assessment.as_ref().and_then(|assessment| {
        let state = assessment.state()?;
        let latest = &assessment.latest;
        let apply = assessment.apply.as_ref();
        Some(IncomingView {
            state,
            revision: RevisionRef {
                revision_id: latest.id.clone(),
                number: latest.number,
                sent_at: latest.revision.sent_at,
                publisher: label(&latest.revision.author),
            },
            summary: latest.revision.summary.clone(),
            changes_scripts: assessment.incoming.iter().any(|change| change.script),
            changed: assessment.incoming.len() as u64,
            overlapping: assessment.overlapping().into_iter().take(20).collect(),
            progress: apply
                .filter(|apply| apply.state != "failed")
                .map(|apply| apply.state.clone()),
            present: apply.map_or(0, |apply| apply.present),
            total: apply.map_or(0, |apply| apply.total),
            error_code: apply.and_then(|apply| apply.error_code.clone()),
            error_path: apply
                .and_then(|apply| apply.error_path.clone())
                .filter(|path| !path.is_empty()),
        })
    });
    let edits = assessment
        .as_ref()
        .map_or(0, |assessment| assessment.edits.len() as u64);
    let split = split.map(|(from_number, others, other_count)| SplitView {
        from_number,
        others: others
            .into_iter()
            .map(|other| RevisionRef {
                publisher: label(&other.revision.author),
                revision_id: other.id,
                number: other.number,
                sent_at: other.revision.sent_at,
            })
            .collect(),
        other_count,
    });
    let state = match (&latest, mapped) {
        (None, _) => "private",
        (Some(_), true) => "shared",
        (Some(_), false) => "available",
    };
    Ok(SharingView {
        state,
        enabled: true,
        on_latest: latest
            .as_ref()
            .is_some_and(|latest| base.as_deref() == Some(latest.id.as_str())),
        latest: latest.map(|latest| RevisionRef {
            publisher: label(&latest.revision.author),
            revision_id: latest.id,
            number: latest.number,
            sent_at: latest.revision.sent_at,
        }),
        base_revision_id: base,
        base_number,
        publication: intent.map(|intent| publication_view(inner, &intent)),
        join: join.map(|join| JoinView {
            folder: join.folder,
            revision_id: join.revision_id,
            progress: join.progress,
            present: join.present,
            total: join.total,
            error_code: join.error_code,
        }),
        incoming,
        edits,
        split,
    })
}

/// A shared skill set this Installation does not know, as the page describes it.
#[must_use]
pub fn available_detail(inner: &Inner, skill_set_id: &str) -> Option<SkillSetView> {
    let latest = inner.latest(skill_set_id)?;
    Some(SkillSetView {
        id: skill_set_id.to_owned(),
        name: latest.revision.name,
        description: None,
        folder: None,
        last_folder: None,
        agent_enabled: false,
        problem: None,
        manifest_problems: Vec::new(),
        readme: None,
        skills: Vec::new(),
        outside_skills: 0,
        misnamed_skills: 0,
    })
}

/// One revision in the Revisions tab.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionView {
    pub revision_id: String,
    pub number: u64,
    pub parent_id: Option<String>,
    pub publisher: String,
    pub publisher_key: String,
    pub sent_at: u64,
    pub summary: String,
    pub changes_scripts: bool,
    /// The publisher signed it and the signature was checked when it was opened.
    pub signed: bool,
    pub file_count: u64,
    pub latest: bool,
    pub base: bool,
    /// For a revision off the latest revision's line: `other` (a tip other than the latest),
    /// `merged` (closed by a later revision) or `side` (earlier on a branch).
    pub branch: Option<&'static str>,
}

/// The revisions tab.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionsView {
    pub revisions: Vec<RevisionView>,
    pub truncated: bool,
}

/// The revisions of a skill set, newest first.
///
/// # Errors
///
/// Returns a storage error.
pub async fn revisions(
    inner: &Arc<Inner>,
    skill_set_id: &str,
) -> Result<RevisionsView, BackendError> {
    let worker = inner.clone();
    let id = skill_set_id.to_owned();
    let base = super::blocking(move || {
        lock(&worker.shared.store)
            .base_revision(&id)
            .map_err(|error| storage_error(&error))
    })
    .await?;
    let (listed, latest_id): (Vec<(crate::revision::Projected, Option<&'static str>)>, _) = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let history = projection.history(skill_set_id);
        (
            projection
                .of(skill_set_id)
                .into_iter()
                .map(|revision| {
                    (
                        revision.clone(),
                        history.branch(&revision.id).map(|branch| branch.as_str()),
                    )
                })
                .collect(),
            history.latest().map(|latest| latest.id.clone()),
        )
    };
    let names = names(inner).await;
    let total = listed.len();
    let revisions = listed
        .into_iter()
        .take(MAX_LISTED_REVISIONS)
        .map(|(revision, branch)| {
            let key = crate::folder::codec::hex(&revision.revision.author);
            RevisionView {
                publisher: names.label(&key),
                publisher_key: key,
                base: base.as_deref() == Some(revision.id.as_str()),
                latest: latest_id.as_deref() == Some(revision.id.as_str()),
                branch,
                number: revision.number,
                parent_id: revision.parent,
                sent_at: revision.revision.sent_at,
                summary: revision.revision.summary,
                changes_scripts: revision.changes_scripts,
                signed: true,
                file_count: revision.revision.files.len() as u64,
                revision_id: revision.id,
            }
        })
        .collect();
    Ok(RevisionsView {
        revisions,
        truncated: total > MAX_LISTED_REVISIONS,
    })
}
