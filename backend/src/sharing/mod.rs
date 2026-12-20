//! Sharing: the record log session, the projection of revisions, publication intents, retained
//! files and joins.
//!
//! One activation runs four tasks: the record log session (commit before credit, from a
//! qualified start), the work loop (open new records, rebuild the projection, keep the right
//! revisions retained, advance publications and joins), and two listeners that wake the loop
//! when authors or blob availability change. Every step that touches SQLite runs on the
//! blocking pool. Revision plaintext lives only in this activation's projection.
//!
//! The pattern follows the Exhibits publication pipeline (ADR 0052): a durable intent, a `put`
//! of every file under an operation owner, the append once a qualified replay shows the record
//! is not there already, then retention under the revision and release of the operation owner.

pub mod join;
pub mod publish;
pub mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cloudless_package_sdk::capabilities::blobs::{BlobDescriptor, Blobs};
use cloudless_package_sdk::capabilities::principals::{AuthorResolution, Principals};
use cloudless_package_sdk::capabilities::record_log::{
    self, Availability, Cursor, OpenResult, RecordEvent, RecordLog, RecordLogSink, ReplayEnd,
    SyncState,
};
use cloudless_package_sdk::{BackendError, CapabilityClient, Initialization};
use serde_json::json;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::folder::codec::hex;
use crate::revision::{Opened, Projected, Projection, Revision};
use crate::service::{lock, storage_error};
use crate::store::Delivered;
use crate::worker::Shared;

/// Sharing needs capabilities this activation was not granted. Not retryable.
pub const SHARING_UNAVAILABLE: &str = "skillsets.sharing_unavailable";

/// How long the work loop waits between passes while a join or publication is in progress.
pub const POLL: Duration = Duration::from_secs(2);

/// The owner a publication's puts are held under until its revision is retained.
#[must_use]
pub fn operation_owner(operation_id: &str) -> String {
    format!("publication:{operation_id}")
}

/// The owner a revision's files are retained under.
#[must_use]
pub fn revision_owner(record_id: &str) -> String {
    format!("revision:{record_id}")
}

/// The blob descriptors of a revision's files, one per blob.
#[must_use]
pub fn descriptors(revision: &Revision) -> Vec<BlobDescriptor> {
    let mut blobs = BTreeMap::new();
    for file in &revision.files {
        blobs.entry(file.blob_id).or_insert_with(|| BlobDescriptor {
            blob_id: hex(&file.blob_id),
            sha256: hex(&file.sha256),
            size: file.size,
        });
    }
    blobs.into_values().collect()
}

/// What the handlers and the tasks of one activation share.
pub struct Inner {
    pub shared: Arc<Shared>,
    pub data_directory: PathBuf,
    /// This Installation's signing key: the author of everything it publishes.
    pub installation: String,
    pub log: RecordLog,
    pub blobs: Blobs,
    pub principals: Principals,
    pub projection: Mutex<Projection>,
    pub wake: Notify,
    /// A random value per activation. An intent admitted in this generation is never appended
    /// again in it: its outcome is unknown until a qualified replay settles it.
    pub generation: String,
    /// The session finished a gap-free replay from the start.
    pub qualified: AtomicBool,
    /// Every stored record has been opened.
    pub opened: AtomicBool,
    pub availability: Mutex<Option<Availability>>,
}

impl Inner {
    /// A copy of the projection, taken under its lock.
    pub fn projection(&self) -> Projection {
        self.projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The latest revision of a skill set, if it is shared.
    pub fn latest(&self, skill_set_id: &str) -> Option<Projected> {
        self.projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latest(skill_set_id)
            .cloned()
    }

    /// The record log's availability, as last reported.
    pub fn availability(&self) -> Option<Availability> {
        *self
            .availability
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn notify(&self) {
        self.shared.notify_changed();
    }
}

impl RecordLogSink for Inner {
    fn committed_cursor(&self) -> Result<Option<Cursor>, BackendError> {
        let cursor = lock(&self.shared.store)
            .shared_cursor()
            .map_err(|error| storage_error(&error))?;
        // A cursor this build stored always parses; anything else replays from the start.
        Ok(cursor.and_then(|cursor| Cursor::parse(cursor).ok()))
    }

    fn ingest(&self, record: &RecordEvent) -> Result<(), BackendError> {
        lock(&self.shared.store)
            .ingest(&Delivered {
                cursor: record.cursor.as_str(),
                id: record.record_id.as_str(),
                order: record.order_key.as_str(),
                author: &record.author,
                purpose: &record.purpose,
                signature: &record.signature,
                sealed: &record.sealed_record,
            })
            .map_err(|error| storage_error(&error))?;
        self.wake.notify_one();
        Ok(())
    }

    fn reset_cursor(&self) -> Result<(), BackendError> {
        lock(&self.shared.store)
            .reset_shared_cursor()
            .map_err(|error| storage_error(&error))
    }

    fn on_state(&self, state: &SyncState) {
        let changed = {
            let mut availability = self
                .availability
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let changed = *availability != Some(state.availability);
            *availability = Some(state.availability);
            changed
        };
        if changed {
            self.notify();
        }
        self.wake.notify_one();
    }

    fn on_session_error(&self, error: &BackendError) {
        eprintln!("skillsets record session failed: code={}", error.code());
    }

    fn on_qualified_replay(&self, _boundary: &ReplayEnd) {
        self.qualified.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    fn on_replay_invalidated(&self) {
        self.qualified.store(false, Ordering::Release);
    }
}

/// Sharing for one activation.
pub struct Sharing {
    pub inner: Arc<Inner>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Sharing {
    /// Binds the capabilities and starts the tasks. `None` when the Host did not grant the
    /// record log, blobs and principals: then every skill set stays private.
    #[must_use]
    pub fn start(
        shared: Arc<Shared>,
        initialization: &Initialization,
        client: &CapabilityClient,
        data_directory: PathBuf,
        generation: String,
    ) -> Option<Self> {
        let log = RecordLog::from_initialization(initialization, client.clone()).ok()?;
        let blobs = Blobs::from_initialization(initialization, client.clone()).ok()?;
        let principals = Principals::from_initialization(initialization, client.clone()).ok()?;
        let inner = Arc::new(Inner {
            shared,
            data_directory,
            installation: initialization.installation().identity.clone(),
            log,
            blobs,
            principals,
            projection: Mutex::new(Projection::default()),
            wake: Notify::new(),
            generation,
            qualified: AtomicBool::new(false),
            opened: AtomicBool::new(false),
            availability: Mutex::new(None),
        });
        let sharing = Self {
            inner,
            tasks: Mutex::new(Vec::new()),
        };
        sharing.resume();
        Some(sharing)
    }

    /// Stops every task.
    pub fn stop(&self) {
        for task in self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            task.abort();
        }
    }

    /// Starts every task again, with a fresh replay from the start.
    pub fn resume(&self) {
        self.stop();
        let inner = self.inner.clone();
        inner.qualified.store(false, Ordering::Release);
        let session = tokio::spawn(record_log::run_session_from_start(
            inner.log.clone(),
            inner.clone(),
            cloudless_package_sdk::CancellationToken::new(),
            record_log::SessionOptions::default(),
        ));
        let work = tokio::spawn(work_loop(inner.clone()));
        let authors = tokio::spawn(listen_authors(inner.clone()));
        let content = tokio::spawn(listen_blobs(inner.clone()));
        inner.wake.notify_one();
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend([session, work, authors, content]);
    }

    /// Wakes the work loop.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }
}

async fn listen_authors(inner: Arc<Inner>) {
    let mut backoff = Duration::from_millis(100);
    loop {
        if let Ok(mut subscription) = inner.principals.subscribe(0).await {
            while let Some(result) = subscription.next().await {
                if result.is_err() {
                    break;
                }
                inner.wake.notify_one();
                backoff = Duration::from_millis(100);
            }
            subscription.close().await;
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

async fn listen_blobs(inner: Arc<Inner>) {
    let mut backoff = Duration::from_millis(100);
    loop {
        if let Ok(mut subscription) = inner.blobs.subscribe().await {
            while let Some(result) = subscription.next().await {
                if result.is_err() {
                    break;
                }
                inner.wake.notify_one();
                inner.notify();
                backoff = Duration::from_millis(100);
            }
            subscription.close().await;
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

/// Runs a blocking closure on the blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> Result<T, BackendError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| BackendError::new("package.blocking_task_failed", true, json!({})))?
}

async fn work_loop(inner: Arc<Inner>) {
    let mut backoff = Duration::from_millis(100);
    let mut busy = false;
    loop {
        if busy {
            tokio::select! {
                () = inner.wake.notified() => {}
                () = tokio::time::sleep(POLL) => {}
            }
        } else {
            inner.wake.notified().await;
        }
        let outcome = pass(&inner).await;
        match outcome {
            Ok(still_busy) => {
                busy = still_busy;
                backoff = Duration::from_millis(100);
            }
            Err(error) => {
                eprintln!("skillsets sharing work failed: code={}", error.code());
                busy = true;
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
                inner.wake.notify_one();
            }
        }
    }
}

/// One pass of the work loop. Returns whether a join or publication is still in progress.
async fn pass(inner: &Arc<Inner>) -> Result<bool, BackendError> {
    let refreshed = refresh(inner).await;
    let retained = reconcile_owners(inner).await;
    let published = publish::recover_intents(inner).await;
    let joined = join::progress_joins(inner).await;
    refreshed?;
    retained?;
    let publishing = published?;
    let joining = joined?;
    Ok(publishing || joining)
}

/// Opens every stored record not opened yet, resolves authors still unknown, and rebuilds the
/// projection. Notifies the page when what it shows changed.
///
/// # Errors
///
/// Returns a capability or storage error; the loop retries.
pub async fn refresh(inner: &Arc<Inner>) -> Result<(), BackendError> {
    inner.opened.store(false, Ordering::Release);
    let mut all_opened = true;
    let mut fresh: Vec<Opened> = Vec::new();
    let mut after = 0;
    loop {
        let shared = inner.shared.clone();
        let rows = blocking(move || {
            lock(&shared.store)
                .shared_inputs(after)
                .map_err(|error| storage_error(&error))
        })
        .await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            after = row.ordinal;
            let known = inner
                .projection
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .inputs
                .contains_key(&row.id);
            if known {
                continue;
            }
            let opened = inner.log.open(std::slice::from_ref(&row.sealed)).await?;
            match opened.into_iter().next() {
                Some(OpenResult::Ready(record))
                    if record.record_id.as_str() == row.id
                        && record.order_key.as_str() == row.order
                        && record.author == row.author
                        && record.purpose == row.purpose
                        && record.signature == row.signature =>
                {
                    fresh.push(Opened {
                        id: row.id,
                        order: row.order,
                        author: row.author,
                        purpose: row.purpose,
                        revision: Revision::decode(&record.canonical),
                        attribution: AuthorResolution::Unknown,
                    });
                }
                // Not opened yet, or not authenticated as stored: it cannot show that an earlier
                // publication of ours is absent, so appends wait.
                _ => all_opened = false,
            }
        }
    }

    // Resolve every author that is not resolved yet, the new ones included.
    let unresolved: BTreeSet<String> = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        projection
            .inputs
            .values()
            .chain(fresh.iter())
            .filter(|input| {
                input.revision.is_ok()
                    && !matches!(input.attribution, AuthorResolution::Resolved { .. })
            })
            .map(|input| input.author.clone())
            .collect()
    };
    let mut resolved: BTreeMap<String, AuthorResolution> = BTreeMap::new();
    let keys: Vec<String> = unresolved.into_iter().collect();
    for chunk in keys.chunks(256) {
        let answers = inner.principals.resolve_author(chunk).await?;
        resolved.extend(chunk.iter().cloned().zip(answers));
    }

    let dispositions = {
        let mut projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = (
            projection.revisions.clone(),
            projection.dispositions.clone(),
        );
        for input in fresh {
            projection.inputs.insert(input.id.clone(), input);
        }
        for input in projection.inputs.values_mut() {
            if let Some(attribution) = resolved.get(&input.author) {
                input.attribution = attribution.clone();
            }
        }
        projection.rebuild();
        if (&projection.revisions, &projection.dispositions) == (&before.0, &before.1) {
            None
        } else {
            Some(projection.dispositions.clone())
        }
    };
    if let Some(dispositions) = dispositions {
        let shared = inner.shared.clone();
        blocking(move || {
            lock(&shared.store)
                .set_dispositions(&dispositions)
                .map_err(|error| storage_error(&error))
        })
        .await?;
        inner.notify();
    }
    inner.opened.store(all_opened, Ordering::Release);
    Ok(())
}

/// Keeps the files of every skill set's latest revision and of every mapping's base retained.
/// Projection retention is background: a latest revision of at most 8 MiB is fetched; a base
/// is always fetched. Nothing is released here; Phase 4 owns release.
///
/// # Errors
///
/// Returns the first blob or storage error; the rest are still attempted.
pub async fn reconcile_owners(inner: &Arc<Inner>) -> Result<(), BackendError> {
    let shared = inner.shared.clone();
    let bases = blocking(move || {
        lock(&shared.store)
            .base_revisions()
            .map_err(|error| storage_error(&error))
    })
    .await?;
    let wanted: BTreeMap<String, (Revision, bool)> = {
        let projection = inner
            .projection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut wanted = BTreeMap::new();
        for latest in projection.latest_by_skill_set().values() {
            let total: u64 = latest.revision.files.iter().map(|file| file.size).sum();
            wanted.insert(
                latest.id.clone(),
                (latest.revision.clone(), total <= 8 * 1024 * 1024),
            );
        }
        for base in bases.values() {
            if let Some(revision) = projection.revisions.get(base) {
                wanted.insert(base.clone(), (revision.revision.clone(), true));
            }
        }
        wanted
    };
    let mut first_error = None;
    for (id, (revision, fetch)) in wanted {
        let shared = inner.shared.clone();
        let check = id.clone();
        let known = blocking(move || {
            lock(&shared.store)
                .owner(&check)
                .map_err(|error| storage_error(&error))
        })
        .await?;
        if known.is_some_and(|(retained, fetched)| retained && (fetched || !fetch)) {
            continue;
        }
        if let Err(error) = retain(inner, &id, &revision, fetch).await
            && first_error.is_none()
        {
            first_error = Some(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Retains a revision's files under its owner and records it.
///
/// # Errors
///
/// Returns the blob or storage error.
pub async fn retain(
    inner: &Arc<Inner>,
    record_id: &str,
    revision: &Revision,
    fetch: bool,
) -> Result<(), BackendError> {
    inner
        .blobs
        .retain(&revision_owner(record_id), &descriptors(revision), fetch)
        .await?;
    let shared = inner.shared.clone();
    let id = record_id.to_owned();
    blocking(move || {
        lock(&shared.store)
            .owner_retained(&id, fetch)
            .map_err(|error| storage_error(&error))
    })
    .await
}
