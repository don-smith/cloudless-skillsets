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
        // A rescan that found a change wakes the loop too: an edit can hold or free a revision.
        if busy {
            tokio::select! {
                () = inner.wake.notified() => {}
                () = inner.shared.work.notified() => {}
                () = tokio::time::sleep(POLL) => {}
            }
        } else {
            tokio::select! {
                () = inner.wake.notified() => {}
                () = inner.shared.work.notified() => {}
            }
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

/// One pass of the work loop. Returns whether a join, publication or apply is still in
/// progress.
async fn pass(inner: &Arc<Inner>) -> Result<bool, BackendError> {
    let refreshed = refresh(inner).await;
    let retained = reconcile_owners(inner).await;
    let published = publish::recover_intents(inner).await;
    let joined = join::progress_joins(inner).await;
    let applied = crate::apply::progress(inner).await;
    refreshed?;
    retained?;
    let publishing = published?;
    let joining = joined?;
    let applying = applied?;
    Ok(publishing || joining || applying)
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

/// Keeps the files this Installation needs retained, and releases the rest (ADR 0051
/// retention, ADR 0059 consequences).
///
/// Kept: every mapping's base, every skill set's latest revision (which is also any held
/// revision), the target of every apply, and the revisions of joins and of publications not
/// complete yet. A base, an apply target, and a latest revision some mapping is behind are
/// fetched; any other latest revision is background retention, fetched when it holds at most
/// 8 MiB. Phase 5 adds the other tips of a split history. Everything else this Installation
/// retained is released, but only once every stored record has been opened, so a projection
/// still being built never releases what it has not seen yet.
///
/// # Errors
///
/// Returns the first blob or storage error; the rest are still attempted.
pub async fn reconcile_owners(inner: &Arc<Inner>) -> Result<(), BackendError> {
    let shared = inner.shared.clone();
    let (bases, in_use, retained) = blocking(move || {
        let store = lock(&shared.store);
        let bases = store
            .base_revisions()
            .map_err(|error| storage_error(&error))?;
        let in_use = store
            .revisions_in_use()
            .map_err(|error| storage_error(&error))?;
        let retained = store
            .retained_owners()
            .map_err(|error| storage_error(&error))?;
        Ok((bases, in_use, retained))
    })
    .await?;
    let (wanted, keep) = wanted_revisions(&inner.projection(), &bases, &in_use);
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
    if inner.opened.load(Ordering::Acquire) {
        for id in retained.into_iter().filter(|id| !keep.contains(id)) {
            if let Err(error) = release(inner, &id).await
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// The revisions to retain, with whether to fetch them, and the IDs of every revision to keep
/// (which includes revisions in use that are not opened yet). A pure function of the
/// projection, the mappings' bases and the revisions in use.
///
/// Kept: the latest revision of every skill set, every other tip (so a split can be compared),
/// every base and every revision in use. A tip is fetched when it is 8 MiB or less; the latest
/// also when a copy here is behind it, since it is about to be applied.
#[must_use]
pub fn wanted_revisions(
    projection: &Projection,
    bases: &BTreeMap<String, String>,
    in_use: &[String],
) -> (BTreeMap<String, (Revision, bool)>, BTreeSet<String>) {
    const SMALL: u64 = 8 * 1024 * 1024;
    let small = |revision: &Projected| {
        revision
            .revision
            .files
            .iter()
            .map(|file| file.size)
            .sum::<u64>()
            <= SMALL
    };
    let mut wanted = BTreeMap::new();
    for (skill_set_id, latest) in projection.latest_by_skill_set() {
        let behind = bases
            .get(skill_set_id)
            .is_some_and(|base| *base != latest.id);
        wanted.insert(
            latest.id.clone(),
            (latest.revision.clone(), behind || small(latest)),
        );
        for other in projection.history(skill_set_id).others() {
            wanted.insert(other.id.clone(), (other.revision.clone(), small(other)));
        }
    }
    for id in bases.values().chain(in_use) {
        if let Some(revision) = projection.revisions.get(id) {
            wanted.insert(id.clone(), (revision.revision.clone(), true));
        }
    }
    let keep = wanted
        .keys()
        .cloned()
        .chain(bases.values().cloned())
        .chain(in_use.iter().cloned())
        .collect();
    (wanted, keep)
}

/// Releases a revision's files and forgets that it was retained.
///
/// # Errors
///
/// Returns the blob or storage error.
pub async fn release(inner: &Arc<Inner>, record_id: &str) -> Result<(), BackendError> {
    inner.blobs.release(&revision_owner(record_id)).await?;
    let shared = inner.shared.clone();
    let id = record_id.to_owned();
    blocking(move || {
        lock(&shared.store)
            .owner_released(&id)
            .map_err(|error| storage_error(&error))
    })
    .await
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

#[cfg(test)]
mod retention_tests {
    use super::*;
    use crate::revision::RevisionFile;

    const SET: &str = "abababababababababababababababab";
    const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

    fn id(n: u8) -> String {
        format!("{n:064x}")
    }

    fn projected(skill_set: &str, n: u8, size: u64) -> Projected {
        Projected {
            id: id(n),
            order: format!("{n:082x}"),
            skill_set_id: skill_set.to_owned(),
            parent: (n > 1).then(|| id(n - 1)),
            number: u64::from(n),
            changes_scripts: false,
            revision: Revision {
                author: [1; 32],
                nonce: [n; 16],
                skill_set_id: [0; 16],
                sent_at: 1,
                parent: None,
                closes: Vec::new(),
                name: "Kit".to_owned(),
                summary: String::new(),
                files: vec![RevisionFile {
                    path: "README.md".to_owned(),
                    blob_id: [n; 32],
                    sha256: [n; 32],
                    size,
                    executable: false,
                }],
            },
        }
    }

    fn projection(revisions: &[Projected]) -> Projection {
        let mut projection = Projection::default();
        for revision in revisions {
            projection
                .revisions
                .insert(revision.id.clone(), revision.clone());
        }
        projection
    }

    #[test]
    fn base_latest_and_revisions_in_use_are_kept_and_the_rest_released() {
        // Revisions 1 to 4 of one skill set: 1 is old, 2 the base, 3 a join's target, 4 latest.
        let all = projection(&[
            projected(SET, 1, 10),
            projected(SET, 2, 10),
            projected(SET, 3, 10),
            projected(SET, 4, 10),
        ]);
        let bases = BTreeMap::from([(SET.to_owned(), id(2))]);
        let in_use = vec![id(3)];
        let (wanted, keep) = wanted_revisions(&all, &bases, &in_use);
        assert_eq!(
            wanted.keys().cloned().collect::<Vec<_>>(),
            vec![id(2), id(3), id(4)]
        );
        assert!(wanted.values().all(|(_, fetch)| *fetch));
        let retained = [id(1), id(2), id(3), id(4)];
        let released: Vec<&String> = retained.iter().filter(|id| !keep.contains(*id)).collect();
        assert_eq!(released, vec![&id(1)]);
    }

    #[test]
    fn applying_moves_what_is_kept() {
        // Once the base is the latest, the old base is released.
        let all = projection(&[projected(SET, 1, 10), projected(SET, 2, 10)]);
        let before = wanted_revisions(&all, &BTreeMap::from([(SET.to_owned(), id(1))]), &[]).1;
        assert!(before.contains(&id(1)) && before.contains(&id(2)));
        let after = wanted_revisions(&all, &BTreeMap::from([(SET.to_owned(), id(2))]), &[]).1;
        assert_eq!(after.into_iter().collect::<Vec<_>>(), vec![id(2)]);
    }

    #[test]
    fn a_large_latest_is_fetched_only_when_a_copy_is_behind_it() {
        let big = 9 * 1024 * 1024;
        let all = projection(&[
            projected(SET, 1, 10),
            projected(SET, 2, big),
            projected(OTHER, 3, big),
        ]);
        let (wanted, _) = wanted_revisions(&all, &BTreeMap::from([(SET.to_owned(), id(1))]), &[]);
        assert!(
            wanted[&id(2)].1,
            "a copy is behind it: fetched to be applied"
        );
        assert!(!wanted[&id(3)].1, "not mapped here: background retention");
    }

    #[test]
    fn every_other_tip_is_kept_until_it_is_closed() {
        // 1 ← 2 ← 4 (latest, the base) and 1 ← 3: a split. 3 is kept; 1 and 2 are released.
        let mut other = projected(SET, 3, 10);
        other.parent = Some(id(1));
        let mut latest = projected(SET, 4, 10);
        latest.parent = Some(id(2));
        let all = projection(&[projected(SET, 1, 10), projected(SET, 2, 10), other, latest]);
        let bases = BTreeMap::from([(SET.to_owned(), id(4))]);
        let (wanted, keep) = wanted_revisions(&all, &bases, &[]);
        assert_eq!(
            wanted.keys().cloned().collect::<Vec<_>>(),
            vec![id(3), id(4)]
        );
        assert!(wanted[&id(3)].1, "a small other tip is fetched");
        assert_eq!(keep.into_iter().collect::<Vec<_>>(), vec![id(3), id(4)]);

        // Revision 5 on 4 closes 3: only 5 and the base are kept.
        let mut closing = projected(SET, 5, 10);
        let mut three = [0; 32];
        three[31] = 3;
        closing.revision.closes = vec![three];
        let mut all = all;
        all.revisions.insert(closing.id.clone(), closing);
        let keep = wanted_revisions(&all, &bases, &[]).1;
        assert_eq!(keep.into_iter().collect::<Vec<_>>(), vec![id(4), id(5)]);
    }

    #[test]
    fn a_large_other_tip_is_kept_without_fetching() {
        let mut other = projected(SET, 2, 9 * 1024 * 1024);
        other.parent = Some(id(1));
        let mut latest = projected(SET, 3, 10);
        latest.parent = Some(id(1));
        let all = projection(&[projected(SET, 1, 10), other, latest]);
        let (wanted, _) = wanted_revisions(&all, &BTreeMap::from([(SET.to_owned(), id(3))]), &[]);
        assert!(!wanted[&id(2)].1);
    }

    #[test]
    fn a_base_not_opened_yet_is_still_kept() {
        let all = projection(&[projected(SET, 2, 10)]);
        let (wanted, keep) =
            wanted_revisions(&all, &BTreeMap::from([(SET.to_owned(), id(9))]), &[id(8)]);
        assert!(!wanted.contains_key(&id(9)));
        assert!(keep.contains(&id(9)) && keep.contains(&id(8)));
    }
}
