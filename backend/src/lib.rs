#![forbid(unsafe_code)]

//! The Skill Sets Backend.
//!
//! The router owns the protocol. This crate owns the product: what each operation means, what is
//! stored, and which error code an author-visible failure carries.
//!
//! The Package identity and its Port Contract identity come from the Host at run time (see
//! [`runtime`]). Never write the identity in this source: `npm run check:identity` fails if you do.

pub mod apply;
pub mod folder;
pub mod manifest;
pub mod picker;
pub mod picker_helper;
pub mod ports;
pub mod revision;
pub mod runtime;
pub mod scripts;
pub mod secrets;
pub mod service;
pub mod sharing;
pub mod store;
pub mod worker;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use cloudless_package_sdk::{
    BackendError, Context, Empty, EventSubscription, Router, event_channel,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub use runtime::RuntimeIdentity;
pub use service::{
    ALREADY_MAPPED, FILE_EXISTS, MANIFEST_INVALID, MAPPING_REFUSED, NOT_FOUND, NOT_MAPPED,
    STORAGE_FAILED, STORAGE_UNSUPPORTED,
};
use store::{SkillSetSummary, Store};
use worker::{Shared, Worker};

/// Lists the skill sets this Installation knows.
pub const LIST: &str = "skillsets.list";
/// Tells the UI that something it shows changed, so it lists again.
pub const CHANGED: &str = "skillsets.changed";
/// Reads the UI's remembered state.
pub const UI_STATE_GET: &str = "skillsets.ui_state.get";
/// Replaces the UI's remembered state.
pub const UI_STATE_PUT: &str = "skillsets.ui_state.put";
/// Checks a folder and describes the skill set it would become, storing nothing.
pub const PREVIEW: &str = "skillset.preview";
/// Maps a folder: to a new private skill set, or to an unmapped one.
pub const CREATE: &str = "skillset.create";
/// Rescans a skill set and describes it: README, skills, problems.
pub const GET: &str = "skillset.get";
/// A skill set's files, from its latest scan.
pub const FILES: &str = "skillset.files";
/// Turns the in-app Agent switch of a skill set on or off.
pub const AGENT_SET: &str = "skillset.agent.set";
/// Unmaps a skill set. Its files stay in the folder.
pub const UNMAP: &str = "skillset.unmap";
/// Opens the native folder chooser; one event follows.
pub const PICKER_CHOOSE: &str = "picker.choose";
/// Shares a private skill set: appends its first revision. Final.
pub const SHARE: &str = "skillset.share";
/// Publishes a revision of a shared skill set on its latest revision.
pub const PUBLISH: &str = "skillset.publish";
/// Cancels a share or publish that has not reached the record log.
pub const PUBLICATION_CANCEL: &str = "skillset.publication.cancel";
/// A skill set's revisions, newest first.
pub const REVISIONS: &str = "skillset.revisions";
/// Checks a folder and lists what joining a shared skill set would download into it.
pub const JOIN_PREVIEW: &str = "skillset.join.preview";
/// Joins a shared skill set into an empty or new folder, after its review.
pub const JOIN: &str = "skillset.join";
/// Gives up a join in progress. Files it wrote stay.
pub const JOIN_CANCEL: &str = "skillset.join.cancel";
/// Reviews the latest revision against the copy: the changed files, scripts, possible
/// secrets, and the local edits an overwrite would replace.
pub const REVIEW: &str = "skillset.review";
/// Acknowledges the latest revision's script changes, so it is applied.
pub const ACKNOWLEDGE: &str = "skillset.acknowledge";
/// Applies a held revision, replacing the local edits the person confirmed.
pub const APPLY_OVERWRITE: &str = "skillset.apply.overwrite";
/// Dismisses an apply that stopped, so the latest revision is decided on again.
pub const APPLY_DISMISS: &str = "skillset.apply.dismiss";
/// A shared skill set is mapped by joining it into an empty folder, not by mapping a folder.
pub const JOIN_REQUIRED: &str = "skillsets.join_required";

/// Remembered UI state beyond its bounds. Not retryable.
pub const UI_STATE_TOO_LARGE: &str = "skillsets.ui_state_too_large";
/// The most panels one remembered layout holds (`panelLayout.maxProperties`).
pub const MAX_LAYOUT_PANELS: usize = 16;

/// How many change notices one subscriber may fall behind before older ones are dropped. A
/// notice carries no data, so a dropped one loses nothing: the UI lists again either way.
const CHANGE_BACKLOG: usize = 16;

/// One panel's remembered width, in CSS pixels, and whether it is collapsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelEntry {
    pub width: u32,
    pub collapsed: bool,
}

/// What the UI remembers across a Package switch: its panel layout.
///
/// It lives in this activation's memory only, so a restart starts from the UI's defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<BTreeMap<String, PanelEntry>>,
}

/// What one activation holds, shared by every handler of that activation.
pub struct State {
    identity: RuntimeIdentity,
    data_directory: PathBuf,
    shared: Arc<Shared>,
    worker: Worker,
    sharing: Option<sharing::Sharing>,
    picker: picker::Picker,
    ui_state: Mutex<Option<UiState>>,
}

impl State {
    /// The identities the Host admitted this Package under.
    #[must_use]
    pub const fn identity(&self) -> &RuntimeIdentity {
        &self.identity
    }

    /// Tells every `skillsets.changed` subscriber that the list may have changed.
    pub fn notify_changed(&self) {
        self.shared.notify_changed();
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UiStatePutRequest {
    state: UiState,
}

#[derive(Debug, Serialize)]
struct UiStateResponse {
    state: Option<UiState>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListResponse {
    skill_sets: Vec<SkillSetSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathRequest {
    path: String,
}

#[derive(Debug, Serialize)]
struct PreviewResponse {
    preview: service::Preview,
}

/// `skillset.create`: map a folder to the unmapped skill set `skillSetId`, or to a new one. Only a
/// new one may carry a `name` (and `description`) for the `skillset.json` Cloudless creates; a
/// request with both a `skillSetId` and a `name` or `description` matches neither variant and is
/// refused as an invalid payload.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum CreateRequest {
    Existing(MapRequest),
    New(NewRequest),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MapRequest {
    path: String,
    #[serde(default)]
    confirm_git: bool,
    skill_set_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewRequest {
    path: String,
    #[serde(default)]
    confirm_git: bool,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateResponse {
    skill_set_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdRequest {
    skill_set_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GetResponse {
    skill_set: service::SkillSetView,
    sharing: sharing::view::SharingView,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PublishRequest {
    skill_set_id: String,
    summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationResponse {
    operation_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JoinPreviewRequest {
    skill_set_id: String,
    path: String,
}

#[derive(Debug, Serialize)]
struct JoinPreviewResponse {
    review: sharing::join::Review,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JoinRequest {
    skill_set_id: String,
    path: String,
    revision_id: String,
    #[serde(default)]
    confirm_git: bool,
}

#[derive(Debug, Serialize)]
struct JoinResponse {
    folder: String,
}

#[derive(Debug, Serialize)]
struct ReviewResponse {
    review: apply::IncomingReview,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AcknowledgeRequest {
    skill_set_id: String,
    revision_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OverwriteRequest {
    skill_set_id: String,
    revision_id: String,
    edits_token: String,
    #[serde(default)]
    acknowledge_scripts: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AgentSetRequest {
    skill_set_id: String,
    enabled: bool,
}

#[derive(Debug, Serialize)]
struct UnmapResponse {
    folder: String,
}

/// Every skill set this Installation knows, as the list shows it: local ones, shared ones not
/// mapped here, and the incoming state and local edits of shared ones mapped here.
pub(crate) async fn summaries(
    context: &Context<State>,
) -> Result<Vec<SkillSetSummary>, BackendError> {
    let shared = context.state().shared.clone();
    let (local, joins) = context
        .blocking(move |_| {
            let store = shared.store.lock().unwrap_or_else(PoisonError::into_inner);
            let local = store
                .list()
                .map_err(|error| service::storage_error(&error))?;
            let joins = store
                .joins()
                .map_err(|error| service::storage_error(&error))?;
            Ok((local, joins))
        })
        .await?;
    let inner = context
        .state()
        .sharing
        .as_ref()
        .map(|sharing| sharing.inner.clone());
    let mut skill_sets = sharing::view::list(inner.as_deref(), local, &joins);
    if let Some(inner) = inner {
        skill_sets = context
            .blocking(move |_| {
                apply::badges(&inner, &mut skill_sets);
                Ok(skill_sets)
            })
            .await?;
    }
    Ok(skill_sets)
}

/// One `skillsets.changed` stream: an empty event per change notice.
pub(crate) fn changes(state: &State) -> EventSubscription {
    let mut receiver = state.shared.changes.subscribe();
    let (sender, subscription) = event_channel(CHANGE_BACKLOG);
    tokio::spawn(async move {
        loop {
            match receiver.recv().await {
                Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    if sender.send(serde_json::json!({})).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    subscription
}

/// The sharing of this activation, or `skillsets.sharing_unavailable`.
fn sharing_of(state: &State) -> Result<Arc<sharing::Inner>, BackendError> {
    state
        .sharing
        .as_ref()
        .map(|sharing| sharing.inner.clone())
        .ok_or_else(|| {
            BackendError::new(sharing::SHARING_UNAVAILABLE, false, serde_json::json!({}))
        })
}

/// Captures a share or publish, then wakes the work loop to carry it out.
pub(crate) async fn publish(
    context: &Context<State>,
    skill_set_id: String,
    kind: sharing::publish::Kind,
    summary: String,
) -> Result<OperationResponse, BackendError> {
    let inner = sharing_of(context.state())?;
    let worker = inner.clone();
    let operation_id = context
        .blocking(move |cancel| {
            sharing::publish::capture(&worker, &skill_set_id, kind, &summary, cancel)
        })
        .await?;
    inner.wake.notify_one();
    context.state().notify_changed();
    Ok(OperationResponse { operation_id })
}

/// Watches the mapped folders again and notifies, after a mapping changed.
async fn mappings_changed(context: &Context<State>) {
    let shared = context.state().shared.clone();
    let _ = context
        .blocking(move |_| {
            shared.sync_watches();
            Ok(())
        })
        .await;
    context.state().notify_changed();
}

/// The Package Backend: the [`router`], serving its Ports under the Port Contract identity the
/// Host admitted this Package under (see [`ports::Provider`]).
#[must_use]
pub fn backend() -> Arc<dyn cloudless_package_sdk::Backend> {
    ports::Provider::wrap(router().into_backend())
}

/// The Package's requests, subscriptions and Ports. Its Ports are registered under
/// [`ports::OWN_CONTRACT`]; serve it through [`backend`] so they answer to the runtime contract.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn router() -> Router<State> {
    let router = Router::new(|activation| {
        let identity = RuntimeIdentity::from_package(activation.initialization().package());
        let directory = activation.data_directory().to_path_buf();
        let cancellation = activation.cancellation().clone();
        let initialization = activation.initialization().clone();
        let client = activation.capabilities().clone();
        async move {
            // Opening and migrating the database blocks, so it runs off the async runtime.
            let opened = directory.clone();
            let store = cloudless_package_sdk::blocking(&cancellation, move |_| {
                Store::open(&opened).map_err(|error| service::storage_error(&error))
            })
            .await?;
            let shared = Arc::new(Shared::new(store, broadcast::channel(CHANGE_BACKLOG).0));
            let worker = Worker::default();
            worker.start(shared.clone());
            let sharing = sharing::Sharing::start(
                shared.clone(),
                &initialization,
                &client,
                directory.clone(),
                service::new_id()?,
            );
            Ok(State {
                identity,
                data_directory: directory,
                shared,
                worker,
                sharing,
                picker: picker::Picker::default(),
                ui_state: Mutex::new(None),
            })
        }
    })
    .on_suspend(|state: Arc<State>| async move {
        state.worker.stop().await;
        if let Some(sharing) = &state.sharing {
            sharing.stop();
        }
        Ok(())
    })
    .on_resume(|state: Arc<State>| async move {
        state.worker.start(state.shared.clone());
        if let Some(sharing) = &state.sharing {
            sharing.resume();
        }
        Ok(())
    })
    .on_dispose(|state: Arc<State>| async move {
        state.worker.stop().await;
        if let Some(sharing) = &state.sharing {
            sharing.stop();
        }
        Ok(())
    })
    .request(LIST, |context: Context<State>, _: Empty| async move {
        let skill_sets = summaries(&context).await?;
        Ok(ListResponse { skill_sets })
    })
    .subscription(CHANGED, |context: Context<State>, _: Empty| async move {
        Ok(changes(context.state()))
    })
    .request(
        PREVIEW,
        |context: Context<State>, request: PathRequest| async move {
            let shared = context.state().shared.clone();
            let data = context.state().data_directory.clone();
            let preview = context
                .blocking(move |cancel| {
                    service::preview(&shared.store, &data, &request.path, cancel)
                })
                .await?;
            Ok(PreviewResponse { preview })
        },
    )
    .request(
        CREATE,
        |context: Context<State>, request: CreateRequest| async move {
            let (path, confirm_git, skill_set_id, name, description) = match request {
                CreateRequest::Existing(request) => (
                    request.path,
                    request.confirm_git,
                    Some(request.skill_set_id),
                    None,
                    None,
                ),
                CreateRequest::New(request) => (
                    request.path,
                    request.confirm_git,
                    None,
                    request.name,
                    request.description,
                ),
            };
            if let (Some(id), Some(sharing)) = (&skill_set_id, &context.state().sharing)
                && sharing.inner.latest(id).is_some()
            {
                return Err(BackendError::new(
                    JOIN_REQUIRED,
                    false,
                    serde_json::json!({}),
                ));
            }
            let shared = context.state().shared.clone();
            let data = context.state().data_directory.clone();
            let skill_set_id = context
                .blocking(move |cancel| {
                    let naming = name.as_deref().map(|name| service::Naming {
                        name,
                        description: description.as_deref(),
                    });
                    if naming.is_none() && description.is_some() {
                        return Err(BackendError::new(
                            MANIFEST_INVALID,
                            false,
                            serde_json::json!({ "problems": ["name_missing"] }),
                        ));
                    }
                    service::create(
                        &shared.store,
                        &data,
                        &path,
                        confirm_git,
                        skill_set_id.as_deref(),
                        naming,
                        cancel,
                    )
                })
                .await?;
            mappings_changed(&context).await;
            Ok(CreateResponse { skill_set_id })
        },
    )
    .request(
        GET,
        |context: Context<State>, request: IdRequest| async move {
            let shared = context.state().shared.clone();
            let id = request.skill_set_id.clone();
            let found = context
                .blocking(move |cancel| {
                    // Opening or focusing the page rescans (D4).
                    let changed = service::rescan(&shared.store, &id, cancel)?;
                    match service::describe(&shared.store, &id) {
                        Ok(view) => Ok(Some((changed, view))),
                        Err(error) if error.code() == NOT_FOUND => Ok(None),
                        Err(error) => Err(error),
                    }
                })
                .await?;
            let inner = context
                .state()
                .sharing
                .as_ref()
                .map(|sharing| sharing.inner.clone());
            let skill_set = match found {
                Some((changed, view)) => {
                    if changed {
                        context.state().notify_changed();
                    }
                    view
                }
                None => inner
                    .as_ref()
                    .and_then(|inner| sharing::view::available_detail(inner, &request.skill_set_id))
                    .ok_or_else(service::not_found)?,
            };
            let sharing = match &inner {
                Some(inner) => sharing::view::sharing(inner, &request.skill_set_id).await?,
                None => sharing::view::SharingView::disabled(),
            };
            Ok(GetResponse { skill_set, sharing })
        },
    )
    .request(
        FILES,
        |context: Context<State>, request: IdRequest| async move {
            let shared = context.state().shared.clone();
            let inner = context
                .state()
                .sharing
                .as_ref()
                .map(|sharing| sharing.inner.clone());
            context
                .blocking(move |_| {
                    let mut files = service::files(&shared.store, &request.skill_set_id)?;
                    if let Some(assessment) = inner
                        .map(|inner| apply::assess(&inner, &request.skill_set_id))
                        .transpose()?
                        .flatten()
                    {
                        if assessment.base.id != assessment.latest.id {
                            files.incoming_number = Some(assessment.latest.number);
                            files.incoming = assessment.incoming;
                        }
                        files.local_edits = assessment.edits;
                    }
                    Ok(files)
                })
                .await
        },
    )
    .request(
        AGENT_SET,
        |context: Context<State>, request: AgentSetRequest| async move {
            let shared = context.state().shared.clone();
            context
                .blocking(move |_| {
                    service::set_agent(&shared.store, &request.skill_set_id, request.enabled)
                })
                .await?;
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        UNMAP,
        |context: Context<State>, request: IdRequest| async move {
            let shared = context.state().shared.clone();
            let folder = context
                .blocking(move |_| service::unmap(&shared.store, &request.skill_set_id))
                .await?;
            mappings_changed(&context).await;
            Ok(UnmapResponse { folder })
        },
    )
    .subscription(
        PICKER_CHOOSE,
        |context: Context<State>, _: Empty| async move {
            let executable = std::env::current_exe().map_err(|_| {
                BackendError::new(picker::PICKER_FAILED, true, serde_json::json!({}))
            })?;
            context.state().picker.choose(executable)
        },
    )
    .request(
        SHARE,
        |context: Context<State>, request: IdRequest| async move {
            publish(
                &context,
                request.skill_set_id,
                sharing::publish::Kind::Share,
                String::new(),
            )
            .await
        },
    )
    .request(
        PUBLISH,
        |context: Context<State>, request: PublishRequest| async move {
            publish(
                &context,
                request.skill_set_id,
                sharing::publish::Kind::Publish,
                request.summary,
            )
            .await
        },
    )
    .request(
        PUBLICATION_CANCEL,
        |context: Context<State>, request: IdRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            context
                .blocking(move |_| sharing::publish::cancel(&worker, &request.skill_set_id))
                .await?;
            inner.wake.notify_one();
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        REVISIONS,
        |context: Context<State>, request: IdRequest| async move {
            match context.state().sharing.as_ref() {
                Some(sharing) => {
                    sharing::view::revisions(&sharing.inner, &request.skill_set_id).await
                }
                None => Ok(sharing::view::RevisionsView {
                    revisions: Vec::new(),
                    truncated: false,
                }),
            }
        },
    )
    .request(
        JOIN_PREVIEW,
        |context: Context<State>, request: JoinPreviewRequest| async move {
            let inner = sharing_of(context.state())?;
            let review =
                sharing::join::preview(&inner, &request.skill_set_id, &request.path).await?;
            Ok(JoinPreviewResponse { review })
        },
    )
    .request(
        JOIN,
        |context: Context<State>, request: JoinRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            let folder = context
                .blocking(move |_| {
                    sharing::join::start(
                        &worker,
                        &request.skill_set_id,
                        &request.path,
                        &request.revision_id,
                        request.confirm_git,
                    )
                })
                .await?;
            inner.wake.notify_one();
            context.state().notify_changed();
            Ok(JoinResponse { folder })
        },
    )
    .request(
        JOIN_CANCEL,
        |context: Context<State>, request: IdRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            context
                .blocking(move |_| sharing::join::cancel(&worker, &request.skill_set_id))
                .await?;
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        REVIEW,
        |context: Context<State>, request: IdRequest| async move {
            let inner = sharing_of(context.state())?;
            let review = apply::review(&inner, &request.skill_set_id).await?;
            Ok(ReviewResponse { review })
        },
    )
    .request(
        ACKNOWLEDGE,
        |context: Context<State>, request: AcknowledgeRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            context
                .blocking(move |_| {
                    apply::acknowledge(&worker, &request.skill_set_id, &request.revision_id)
                })
                .await?;
            inner.wake.notify_one();
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        APPLY_OVERWRITE,
        |context: Context<State>, request: OverwriteRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            context
                .blocking(move |cancel| {
                    apply::overwrite(
                        &worker,
                        &request.skill_set_id,
                        &request.revision_id,
                        &request.edits_token,
                        request.acknowledge_scripts,
                        cancel,
                    )
                })
                .await?;
            inner.wake.notify_one();
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        APPLY_DISMISS,
        |context: Context<State>, request: IdRequest| async move {
            let inner = sharing_of(context.state())?;
            let worker = inner.clone();
            context
                .blocking(move |_| apply::dismiss(&worker, &request.skill_set_id))
                .await?;
            inner.wake.notify_one();
            context.state().notify_changed();
            Ok(Empty {})
        },
    )
    .request(
        UI_STATE_GET,
        |context: Context<State>, _: Empty| async move {
            let state = context
                .state()
                .ui_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            Ok(UiStateResponse { state })
        },
    )
    .request(
        UI_STATE_PUT,
        |context: Context<State>, request: UiStatePutRequest| async move {
            // The Host validates the contract's bounds first; this keeps memory bounded regardless.
            if request
                .state
                .layout
                .as_ref()
                .is_some_and(|layout| layout.len() > MAX_LAYOUT_PANELS)
            {
                return Err(BackendError::new(
                    UI_STATE_TOO_LARGE,
                    false,
                    serde_json::json!({ "limit": MAX_LAYOUT_PANELS }),
                ));
            }
            *context
                .state()
                .ui_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(request.state);
            Ok(Empty {})
        },
    );
    ports::register(router)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_identity_follows_the_admitted_package() {
        for identity in ["team.example.one", "org.example.another-copy"] {
            let package: cloudless_package_sdk::PackageInfo =
                serde_json::from_value(serde_json::json!({
                    "identity": identity,
                    "version": "1.0.0",
                    "manifestDigest": "0".repeat(64),
                    "backendDigest": "0".repeat(64),
                }))
                .unwrap();
            let runtime = RuntimeIdentity::from_package(&package);
            assert_eq!(runtime.package(), identity);
            assert_eq!(runtime.contract(), identity);
        }
    }
}
