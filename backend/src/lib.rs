#![forbid(unsafe_code)]

//! The Skill Sets Backend.
//!
//! The router owns the protocol. This crate owns the product: what each operation means, what is
//! stored, and which error code an author-visible failure carries.
//!
//! The Package identity and its Port Contract identity come from the Host at run time (see
//! [`runtime`]). Never write the identity in this source: `npm run check:identity` fails if you do.

pub mod runtime;
pub mod store;

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use cloudless_package_sdk::{
    BackendError, Context, Empty, EventSubscription, Router, event_channel,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub use runtime::RuntimeIdentity;
use store::{SkillSetSummary, Store, StoreError};

/// Lists the skill sets this Installation knows.
pub const LIST: &str = "skillsets.list";
/// Tells the UI that something it shows changed, so it lists again.
pub const CHANGED: &str = "skillsets.changed";
/// Reads the UI's remembered state.
pub const UI_STATE_GET: &str = "skillsets.ui_state.get";
/// Replaces the UI's remembered state.
pub const UI_STATE_PUT: &str = "skillsets.ui_state.put";

/// A read or write of local state failed. Retryable.
pub const STORAGE_FAILED: &str = "skillsets.storage_failed";
/// The local database was written by a newer version of this Package. Not retryable.
pub const STORAGE_UNSUPPORTED: &str = "skillsets.storage_unsupported";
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
    store: Mutex<Store>,
    ui_state: Mutex<Option<UiState>>,
    changes: broadcast::Sender<()>,
}

impl State {
    /// The identities the Host admitted this Package under.
    #[must_use]
    pub const fn identity(&self) -> &RuntimeIdentity {
        &self.identity
    }

    /// Tells every `skillsets.changed` subscriber that the list may have changed.
    pub fn notify_changed(&self) {
        // Having no subscriber is not an error.
        let _ = self.changes.send(());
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

fn storage_error(error: &StoreError) -> BackendError {
    match error {
        StoreError::Storage(_) => BackendError::new(STORAGE_FAILED, true, serde_json::json!({})),
        StoreError::UnsupportedSchema(version) => BackendError::new(
            STORAGE_UNSUPPORTED,
            false,
            serde_json::json!({ "schemaVersion": version }),
        ),
    }
}

/// One `skillsets.changed` stream: an empty event per change notice.
fn changes(state: &State) -> EventSubscription {
    let mut receiver = state.changes.subscribe();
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

/// The Package Backend.
#[must_use]
pub fn router() -> Router<State> {
    Router::new(|activation| {
        let identity = RuntimeIdentity::from_package(activation.initialization().package());
        let directory = activation.data_directory().to_path_buf();
        let cancellation = activation.cancellation().clone();
        async move {
            // Opening and migrating the database blocks, so it runs off the async runtime.
            let store = cloudless_package_sdk::blocking(&cancellation, move |_| {
                Store::open(&directory).map_err(|error| storage_error(&error))
            })
            .await?;
            Ok(State {
                identity,
                store: Mutex::new(store),
                ui_state: Mutex::new(None),
                changes: broadcast::channel(CHANGE_BACKLOG).0,
            })
        }
    })
    .request(LIST, |context: Context<State>, _: Empty| async move {
        let state = context.state().clone();
        context
            .blocking(move |_| {
                let store = state.store.lock().unwrap_or_else(PoisonError::into_inner);
                let skill_sets = store.list().map_err(|error| storage_error(&error))?;
                Ok(ListResponse { skill_sets })
            })
            .await
    })
    .subscription(CHANGED, |context: Context<State>, _: Empty| async move {
        Ok(changes(context.state()))
    })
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
