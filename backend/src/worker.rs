//! The background rescans (plan decision D4): every [`PERIOD`] while the Package is active, and
//! after a watcher hint once [`DEBOUNCE`] has passed. The page also rescans when it opens or
//! regains focus, through `skillset.get`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cloudless_package_sdk::CancellationToken;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::folder::watch::{Marks, Watches};
use crate::service;
use crate::store::Store;

/// How often every mapped skill set is rescanned while the Package is active.
pub const PERIOD: Duration = Duration::from_secs(30);
/// How long watcher hints gather before their skill sets are rescanned.
pub const DEBOUNCE: Duration = Duration::from_millis(300);

/// What the worker and the handlers share.
pub struct Shared {
    pub store: Mutex<Store>,
    pub changes: broadcast::Sender<()>,
    pub marks: Arc<Marks>,
    pub watches: Watches,
    /// Wakes the sharing work loop when something changed, such as a folder after a rescan.
    pub work: tokio::sync::Notify,
}

impl Shared {
    #[must_use]
    pub fn new(store: Store, changes: broadcast::Sender<()>) -> Self {
        let marks = Arc::new(Marks::default());
        Self {
            store: Mutex::new(store),
            changes,
            watches: Watches::new(marks.clone()),
            marks,
            work: tokio::sync::Notify::new(),
        }
    }

    /// Tells every `skillsets.changed` subscriber that something may have changed.
    pub fn notify_changed(&self) {
        // Having no subscriber is not an error.
        let _ = self.changes.send(());
        self.work.notify_one();
    }

    /// Watches exactly the mapped folders. Blocks; call it on the blocking pool.
    pub fn sync_watches(&self) {
        let mapped = self
            .store
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mapped_folders()
            .unwrap_or_default();
        self.watches.sync(&mapped);
    }

    /// Rescans `ids`, or every mapped skill set when `ids` is `None`, and notifies once if any
    /// changed. Blocks; call it on the blocking pool.
    pub fn rescan(&self, ids: Option<Vec<String>>, cancel: &CancellationToken) {
        let ids = ids.unwrap_or_else(|| {
            self.store
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .mapped_folders()
                .unwrap_or_default()
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        });
        let mut changed = false;
        for id in ids {
            if cancel.is_cancelled() {
                break;
            }
            changed |= service::rescan(&self.store, &id, cancel).unwrap_or(false);
        }
        if changed {
            self.notify_changed();
        }
    }
}

/// The running worker, if any.
#[derive(Default)]
pub struct Worker {
    running: Mutex<Option<(CancellationToken, JoinHandle<()>)>>,
}

impl Worker {
    /// Starts the worker unless it runs already.
    pub fn start(&self, shared: Arc<Shared>) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.is_some() {
            return;
        }
        let token = CancellationToken::new();
        let task = tokio::spawn(run(shared, token.clone()));
        *running = Some((token, task));
    }

    /// Stops the worker and waits for it.
    pub async fn stop(&self) {
        let running = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((token, task)) = running {
            token.cancel();
            let _ = task.await;
        }
    }
}

async fn run(shared: Arc<Shared>, token: CancellationToken) {
    let mut tick = tokio::time::interval(PERIOD);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let ids = tokio::select! {
            biased;
            () = token.cancelled() => break,
            _ = tick.tick() => None,
            () = shared.marks.woken() => {
                tokio::select! {
                    biased;
                    () = token.cancelled() => break,
                    () = tokio::time::sleep(DEBOUNCE) => {}
                }
                Some(shared.marks.take().into_iter().collect())
            }
        };
        let work = shared.clone();
        let cancel = token.clone();
        let _ = cloudless_package_sdk::blocking(&token, move |_| {
            if ids.is_none() {
                work.sync_watches();
            }
            work.rescan(ids, &cancel);
            Ok(())
        })
        .await;
    }
    shared.watches.clear();
}
