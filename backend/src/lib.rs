#![forbid(unsafe_code)]

//! The Skill Sets Backend.
//!
//! The router owns the protocol. This crate owns the product: what each operation means, what is
//! stored, and which error code an author-visible failure carries.
//!
//! The Package identity and its Port Contract identity come from the Host at run time (see
//! [`runtime`]). Never write the identity in this source: `npm run check:identity` fails if you do.

pub mod folder;
pub mod manifest;
pub mod picker;
pub mod picker_helper;
pub mod runtime;
pub mod scripts;
pub mod secrets;
pub mod service;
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
    ALREADY_MAPPED, MANIFEST_INVALID, MAPPING_REFUSED, NOT_FOUND, NOT_MAPPED, STORAGE_FAILED,
    STORAGE_UNSUPPORTED,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateRequest {
    path: String,
    #[serde(default)]
    confirm_git: bool,
    #[serde(default)]
    skill_set_id: Option<String>,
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

/// One `skillsets.changed` stream: an empty event per change notice.
fn changes(state: &State) -> EventSubscription {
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

/// The Package Backend.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn router() -> Router<State> {
    Router::new(|activation| {
        let identity = RuntimeIdentity::from_package(activation.initialization().package());
        let directory = activation.data_directory().to_path_buf();
        let cancellation = activation.cancellation().clone();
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
            Ok(State {
                identity,
                data_directory: directory,
                shared,
                worker,
                picker: picker::Picker::default(),
                ui_state: Mutex::new(None),
            })
        }
    })
    .on_suspend(|state: Arc<State>| async move {
        state.worker.stop().await;
        Ok(())
    })
    .on_resume(|state: Arc<State>| async move {
        state.worker.start(state.shared.clone());
        Ok(())
    })
    .on_dispose(|state: Arc<State>| async move {
        state.worker.stop().await;
        Ok(())
    })
    .request(LIST, |context: Context<State>, _: Empty| async move {
        let shared = context.state().shared.clone();
        context
            .blocking(move |_| {
                let store = shared.store.lock().unwrap_or_else(PoisonError::into_inner);
                let skill_sets = store
                    .list()
                    .map_err(|error| service::storage_error(&error))?;
                Ok(ListResponse { skill_sets })
            })
            .await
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
            let shared = context.state().shared.clone();
            let data = context.state().data_directory.clone();
            let skill_set_id = context
                .blocking(move |cancel| {
                    service::create(
                        &shared.store,
                        &data,
                        &request.path,
                        request.confirm_git,
                        request.skill_set_id.as_deref(),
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
            let (changed, skill_set) = context
                .blocking(move |cancel| {
                    // Opening or focusing the page rescans (D4).
                    let changed = service::rescan(&shared.store, &request.skill_set_id, cancel)?;
                    Ok((
                        changed,
                        service::describe(&shared.store, &request.skill_set_id)?,
                    ))
                })
                .await?;
            if changed {
                context.state().notify_changed();
            }
            Ok(GetResponse { skill_set })
        },
    )
    .request(
        FILES,
        |context: Context<State>, request: IdRequest| async move {
            let shared = context.state().shared.clone();
            context
                .blocking(move |_| service::files(&shared.store, &request.skill_set_id))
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
    )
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
