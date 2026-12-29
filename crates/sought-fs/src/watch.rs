use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};

/// Filesystem notification event emitted by a [`DirWatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirWatchEvent {
    /// One or more entries in the watched directory were created, removed, renamed, or modified.
    Changed(PathBuf),
    /// The OS watcher reported an overflow or gap and a full rescan is recommended.
    Rescan,
    /// The watcher encountered an error (e.g. directory removed or unmounted).
    Error(String),
}

/// Callback invoked off the UI thread whenever a watched directory changes.
pub type WatchCallback = Box<dyn Fn(DirWatchEvent) + Send + Sync + 'static>;

/// RAII handle representing an active non-recursive directory watch.
/// Dropping this handle unregisters and stops the underlying OS watcher.
pub trait DirWatcher: Send + 'static {}

struct NotifyDirWatcher {
    watcher: RecommendedWatcher,
    path: PathBuf,
}

impl DirWatcher for NotifyDirWatcher {}

impl Drop for NotifyDirWatcher {
    fn drop(&mut self) {
        let _ = self.watcher.unwatch(&self.path);
    }
}

/// Start a native non-recursive OS watch for `path` using `notify`.
///
/// - Linux/Android: `inotify`
/// - Windows: `ReadDirectoryChangesW`
/// - macOS: `FSEvents`
/// - BSDs: `inotify` / `kqueue`
///
/// `Access` and `Other` events are filtered out so read-only opens (such as MIME content
/// sniffing or previewing) never trigger reload loops.
pub fn start_local_watch(
    path: &Path,
    on_event: WatchCallback,
) -> Result<Box<dyn DirWatcher>, String> {
    let watched_dir = path.to_path_buf();
    let watched_for_cb = watched_dir.clone();

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
        Ok(event) => {
            if event.need_rescan() {
                on_event(DirWatchEvent::Rescan);
                return;
            }
            if !is_relevant_event_kind(event.kind) {
                return;
            }
            // On macOS FSEvents is recursive internally, so ignore events outside
            // the watched directory itself or its immediate children.
            let relevant = event.paths.is_empty()
                || event
                    .paths
                    .iter()
                    .any(|p| p == &watched_for_cb || p.parent() == Some(watched_for_cb.as_path()));
            if relevant {
                on_event(DirWatchEvent::Changed(watched_for_cb.clone()));
            }
        }
        Err(err) => {
            on_event(DirWatchEvent::Error(err.to_string()));
        }
    })
    .map_err(|err| format!("Failed to create watcher for '{}': {err}", path.display()))?;

    watcher
        .watch(&watched_dir, RecursiveMode::NonRecursive)
        .map_err(|err| format!("Failed to watch '{}': {err}", path.display()))?;

    Ok(Box::new(NotifyDirWatcher {
        watcher,
        path: watched_dir,
    }))
}

fn is_relevant_event_kind(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_) | EventKind::Any
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, DataChange, ModifyKind, RemoveKind};

    #[test]
    fn filters_out_access_and_other_events() {
        assert!(!is_relevant_event_kind(EventKind::Access(AccessKind::Any)));
        assert!(!is_relevant_event_kind(EventKind::Access(AccessKind::Read)));
        assert!(!is_relevant_event_kind(EventKind::Other));

        assert!(is_relevant_event_kind(EventKind::Create(CreateKind::File)));
        assert!(is_relevant_event_kind(EventKind::Remove(RemoveKind::File)));
        assert!(is_relevant_event_kind(EventKind::Modify(ModifyKind::Data(
            DataChange::Any
        ))));
        assert!(is_relevant_event_kind(EventKind::Modify(ModifyKind::Name(
            notify::event::RenameMode::Any
        ))));
        assert!(is_relevant_event_kind(EventKind::Any));
    }
}
