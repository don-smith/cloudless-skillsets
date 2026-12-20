//! Folder watching. A watch event is only a hint that a skill set should be rescanned; the
//! periodic rescans keep the page correct without it (ADR 0059, plan decision D4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use notify::event::{AccessKind, AccessMode, EventKind, MetadataKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::sync::Notify;

/// The skill sets a watcher marked since the worker last looked.
#[derive(Default)]
pub struct Marks {
    dirty: Mutex<BTreeSet<String>>,
    wake: Notify,
}

impl Marks {
    /// Marks `id` and wakes the worker.
    pub fn mark(&self, id: &str) {
        self.dirty
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned());
        self.wake.notify_one();
    }

    /// Takes every mark.
    pub fn take(&self) -> BTreeSet<String> {
        std::mem::take(&mut *self.dirty.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Resolves after the next [`Marks::mark`], or at once when one is pending.
    pub async fn woken(&self) {
        self.wake.notified().await;
    }
}

/// Whether a file system event can mean that a file changed. Opening or reading a file (which
/// the scan itself does) never does; without this filter, inotify's open events would make every
/// scan schedule the next one.
#[must_use]
pub fn relevant(kind: &EventKind) -> bool {
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_)
        | EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)) => false,
        _ => true,
    }
}

/// One watcher per mapped folder.
pub struct Watches {
    marks: Arc<Marks>,
    watchers: Mutex<BTreeMap<String, (String, RecommendedWatcher)>>,
}

impl Watches {
    #[must_use]
    pub fn new(marks: Arc<Marks>) -> Self {
        Self {
            marks,
            watchers: Mutex::new(BTreeMap::new()),
        }
    }

    /// Watches exactly the `(skill set ID, folder)` pairs in `mapped`. A folder that cannot be
    /// watched now (for example, a missing one) is tried again on the next call.
    pub fn sync(&self, mapped: &[(String, String)]) {
        let mut watchers = self.watchers.lock().unwrap_or_else(PoisonError::into_inner);
        watchers.retain(|id, (folder, _)| {
            mapped
                .iter()
                .any(|(other, path)| other == id && path == folder)
        });
        for (id, folder) in mapped {
            if watchers.contains_key(id) {
                continue;
            }
            if let Ok(watcher) = watch(folder, id, &self.marks) {
                watchers.insert(id.clone(), (folder.clone(), watcher));
            }
        }
    }

    /// Stops every watcher.
    pub fn clear(&self) {
        self.watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn watch(folder: &str, id: &str, marks: &Arc<Marks>) -> notify::Result<RecommendedWatcher> {
    let id = id.to_owned();
    let marks = Arc::downgrade(marks);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Some(marks) = marks.upgrade() else {
            return;
        };
        match event {
            Ok(event) if !event.need_rescan() && !relevant(&event.kind) => {}
            _ => marks.mark(&id),
        }
    })?;
    watcher.watch(&PathBuf::from(folder), RecursiveMode::Recursive)?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_opens_are_not_file_changes() {
        assert!(!relevant(&EventKind::Access(AccessKind::Open(
            AccessMode::Read
        ))));
        assert!(!relevant(&EventKind::Access(AccessKind::Close(
            AccessMode::Read
        ))));
        assert!(!relevant(&EventKind::Modify(ModifyKind::Metadata(
            MetadataKind::AccessTime
        ))));
        assert!(relevant(&EventKind::Access(AccessKind::Close(
            AccessMode::Write
        ))));
        assert!(relevant(&EventKind::Modify(ModifyKind::Metadata(
            MetadataKind::Permissions
        ))));
        assert!(relevant(&EventKind::Create(
            notify::event::CreateKind::File
        )));
        assert!(relevant(&EventKind::Remove(notify::event::RemoveKind::Any)));
    }

    #[test]
    fn marks_collect_until_taken() {
        let marks = Marks::default();
        marks.mark("a");
        marks.mark("b");
        marks.mark("a");
        assert_eq!(marks.take().into_iter().collect::<Vec<_>>(), ["a", "b"]);
        assert!(marks.take().is_empty());
    }
}
