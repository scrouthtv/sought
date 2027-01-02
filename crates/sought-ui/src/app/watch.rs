use super::message::{LoadMode, Message, Side};
use super::{ListingStatus, Sought};
use iced::futures::channel::mpsc;
use iced::futures::StreamExt;
use iced::{Subscription, Task};
use sought_fs::{DirWatchEvent, DirWatcher, FileSystem};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Minimum time a user must remain in a folder before an OS filesystem watcher is created.
/// Prevents storming the OS with watch registrations while rapidly browsing directories.
pub const WATCH_CREATE_DEBOUNCE: Duration = Duration::from_secs(1);

/// Quiet period used to coalesce bursts of filesystem events into a single reload.
pub const WATCH_EVENT_DEBOUNCE: Duration = Duration::from_millis(150);

/// Maximum delay during sustained write bursts before flushing a reload anyway.
pub const WATCH_EVENT_MAX_WAIT: Duration = Duration::from_millis(500);

/// Active debounce timer interval when waiting to flush dirty directory events.
pub const WATCH_EVENT_TICK: Duration = Duration::from_millis(50);

/// Slower timer interval when only waiting for the 1-second listener-creation debounce.
pub const WATCH_CREATE_TICK: Duration = Duration::from_millis(250);

static NEXT_WATCH_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

fn next_watch_id() -> u64 {
    NEXT_WATCH_ID.fetch_add(1, Ordering::Relaxed)
}

fn next_stream_id() -> u64 {
    NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed)
}

/// Unique key identifying a watched `(FileSystem instance, directory path)` pair.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct WatchKey {
    fs_addr: usize,
    pub path: PathBuf,
}

impl WatchKey {
    pub fn new(fs: &Arc<dyn FileSystem>, path: PathBuf) -> Self {
        Self {
            fs_addr: Arc::as_ptr(fs) as *const () as usize,
            path,
        }
    }

    fn matches(&self, fs: &Arc<dyn FileSystem>, path: &std::path::Path) -> bool {
        self.fs_addr == Arc::as_ptr(fs) as *const () as usize && self.path == path
    }
}

impl fmt::Debug for WatchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WatchKey")
            .field("fs_addr", &format_args!("{:#x}", self.fs_addr))
            .field("path", &self.path)
            .finish()
    }
}

/// Cloneable, `Debug`-printable wrapper around a one-shot [`DirWatcher`] handle for `Message`.
#[derive(Clone)]
pub struct WatchHandle(pub Arc<Mutex<Option<Box<dyn DirWatcher>>>>);

impl WatchHandle {
    pub fn new(watcher: Box<dyn DirWatcher>) -> Self {
        Self(Arc::new(Mutex::new(Some(watcher))))
    }

    pub fn take(&self) -> Option<Box<dyn DirWatcher>> {
        self.0.lock().ok().and_then(|mut g| g.take())
    }
}

impl fmt::Debug for WatchHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WatchHandle(..)")
    }
}

#[derive(Debug, Clone)]
pub struct FsWatchNotification {
    pub watch_id: u64,
    pub event: DirWatchEvent,
}

struct ActiveWatch {
    watch_id: u64,
    // Keep the Arc alive so `fs_addr` in `WatchKey` cannot be reused (ABA safety).
    fs: Arc<dyn FileSystem>,
    _watcher: Box<dyn DirWatcher>,
}

struct PendingCreate {
    fs: Arc<dyn FileSystem>,
    due_at: Instant,
}

struct InFlightCreate {
    watch_id: u64,
    fs: Arc<dyn FileSystem>,
}

struct PendingEvent {
    // Keep the filesystem address in WatchKey valid through the debounce.
    _fs: Arc<dyn FileSystem>,
    first_event: Instant,
    last_event: Instant,
    restart_load: bool,
}

struct WatchStreamData {
    id: u64,
    rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<FsWatchNotification>>>>,
}

impl Hash for WatchStreamData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// Cohesive state managing cross-platform directory watches and event debouncing.
pub struct WatchState {
    stream_id: u64,
    event_tx: mpsc::UnboundedSender<FsWatchNotification>,
    event_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<FsWatchNotification>>>>,
    active: HashMap<WatchKey, ActiveWatch>,
    pending_create: HashMap<WatchKey, PendingCreate>,
    in_flight_creates: HashMap<WatchKey, InFlightCreate>,
    /// Keys whose backend returned `Ok(None)` (watching unsupported) so we do not retry them.
    unsupported: HashSet<WatchKey>,
    pending_events: HashMap<WatchKey, PendingEvent>,
}

impl Default for WatchState {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchState {
    pub fn new() -> Self {
        let (event_tx, event_rx) = mpsc::unbounded();
        Self {
            stream_id: next_stream_id(),
            event_tx,
            event_rx: Arc::new(Mutex::new(Some(event_rx))),
            active: HashMap::new(),
            pending_create: HashMap::new(),
            in_flight_creates: HashMap::new(),
            unsupported: HashSet::new(),
            pending_events: HashMap::new(),
        }
    }

    fn reset_channel(&mut self) {
        let (event_tx, event_rx) = mpsc::unbounded();
        self.stream_id = next_stream_id();
        self.event_tx = event_tx;
        self.event_rx = Arc::new(Mutex::new(Some(event_rx)));
    }

    pub fn active_watch_count(&self) -> usize {
        self.active.len()
    }

    pub fn pending_create_count(&self) -> usize {
        self.pending_create.len()
    }

    pub fn pending_event_count(&self) -> usize {
        self.pending_events.len()
    }

    pub fn has_pending_events(&self) -> bool {
        !self.pending_events.is_empty()
    }

    pub fn has_pending_creates(&self) -> bool {
        !self.pending_create.is_empty()
    }

    pub(super) fn subscription(&self) -> Subscription<Message> {
        let data = WatchStreamData {
            id: self.stream_id,
            rx: Arc::clone(&self.event_rx),
        };
        Subscription::run_with(data, |data| {
            let rx = data.rx.lock().ok().and_then(|mut g| g.take());
            match rx {
                Some(rx) => rx
                    .map(|n| Message::FsWatchEvent {
                        watch_id: n.watch_id,
                        event: n.event,
                    })
                    .boxed(),
                None => iced::futures::stream::empty().boxed(),
            }
        })
    }

    fn drop_all(&mut self) {
        let had_any = !self.active.is_empty()
            || !self.pending_create.is_empty()
            || !self.in_flight_creates.is_empty()
            || self.pending_events.values().any(|event| !event.restart_load);
        self.active.clear();
        self.pending_create.clear();
        self.in_flight_creates.clear();
        self.unsupported.clear();
        self.pending_events.retain(|_, event| event.restart_load);
        if had_any {
            self.reset_channel();
        }
    }
}

impl Sought {
    /// Reconcile active and pending directory watches with the currently visible tabs.
    ///
    /// - Immediately drops watches for directories no longer shown in either active tab.
    /// - Schedules newly visible directories for creation after [`WATCH_CREATE_DEBOUNCE`].
    pub(super) fn sync_watches(&mut self) {
        self.sync_watches_at(Instant::now());
    }

    pub fn sync_watches_at(&mut self, now: Instant) {
        if !self.config.file_browsing.auto_refresh {
            self.watch.drop_all();
            return;
        }

        let mut desired: HashMap<WatchKey, Arc<dyn FileSystem>> = HashMap::new();
        for side in [Side::Left, Side::Right] {
            let tab = self.panel_tabs(side).active_tab();
            let key = WatchKey::new(&tab.fs, tab.cwd.clone());
            desired
                .entry(key)
                .or_insert_with(|| Arc::clone(&tab.fs));
        }

        // Immediately drop watches no longer needed (prevents stale handles/Windows locks).
        self.watch.active.retain(|k, _| desired.contains_key(k));
        self.watch
            .pending_create
            .retain(|k, _| desired.contains_key(k));
        self.watch
            .in_flight_creates
            .retain(|k, _| desired.contains_key(k));
        self.watch
            .pending_events
            .retain(|k, event| event.restart_load || desired.contains_key(k));
        self.watch
            .unsupported
            .retain(|k| desired.contains_key(k));

        for (key, fs) in desired {
            if self.watch.active.contains_key(&key)
                || self.watch.in_flight_creates.contains_key(&key)
                || self.watch.pending_create.contains_key(&key)
                || self.watch.unsupported.contains(&key)
            {
                continue;
            }
            self.watch.pending_create.insert(
                key,
                PendingCreate {
                    fs,
                    due_at: now + WATCH_CREATE_DEBOUNCE,
                },
            );
        }
    }

    pub(super) fn handle_fs_watch_tick(&mut self) -> Task<Message> {
        self.flush_watches_at(Instant::now())
    }

    /// Flush any listener creations or directory change events due at `now`.
    pub fn flush_watches_at(&mut self, now: Instant) -> Task<Message> {
        if !self.config.file_browsing.auto_refresh {
            self.watch.drop_all();
            return self.flush_due_watch_events(now);
        }
        let mut tasks = Vec::new();
        let create_task = self.flush_due_watch_creates(now);
        let event_task = self.flush_due_watch_events(now);
        tasks.push(create_task);
        tasks.push(event_task);
        Task::batch(tasks)
    }

    fn flush_due_watch_creates(&mut self, now: Instant) -> Task<Message> {
        let due_keys: Vec<WatchKey> = self
            .watch
            .pending_create
            .iter()
            .filter(|(_, p)| now >= p.due_at)
            .map(|(k, _)| k.clone())
            .collect();

        if due_keys.is_empty() {
            return Task::none();
        }

        let mut tasks = Vec::with_capacity(due_keys.len());
        for key in due_keys {
            let Some(pending) = self.watch.pending_create.remove(&key) else {
                continue;
            };
            let watch_id = next_watch_id();
            let fs = Arc::clone(&pending.fs);
            let path = key.path.clone();
            let tx = self.watch.event_tx.clone();
            let key_for_task = key.clone();
            let failed_key = key.clone();

            self.watch.in_flight_creates.insert(
                key,
                InFlightCreate {
                    watch_id,
                    fs: Arc::clone(&pending.fs),
                },
            );

            tasks.push(super::tasks::spawn_blocking_with_failure(move || {
                let result = fs
                    .watch_directory(
                        &path,
                        Box::new(move |event| {
                            let _ = tx.unbounded_send(FsWatchNotification { watch_id, event });
                        }),
                    )
                    .map(|opt| opt.map(WatchHandle::new));
                Message::FsWatchStarted {
                    watch_id,
                    key: key_for_task,
                    result,
                }
            }, move |error| Message::FsWatchStarted {
                watch_id,
                key: failed_key,
                result: Err(error.to_string()),
            }));
        }

        Task::batch(tasks)
    }

    pub(super) fn handle_fs_watch_started(
        &mut self,
        watch_id: u64,
        key: WatchKey,
        result: Result<Option<WatchHandle>, String>,
    ) -> Task<Message> {
        let matches = self
            .watch
            .in_flight_creates
            .get(&key)
            .is_some_and(|inf| inf.watch_id == watch_id);
        if !matches || !self.config.file_browsing.auto_refresh {
            // Stale watch creation (user already navigated away or disabled auto-refresh);
            // dropping `result` immediately unwatches it.
            if let Ok(Some(handle)) = result {
                drop(handle.take());
            }
            return Task::none();
        }

        let Some(in_flight) = self.watch.in_flight_creates.remove(&key) else {
            return Task::none();
        };

        match result {
            Ok(Some(handle)) => {
                if let Some(watcher) = handle.take() {
                    self.watch.active.insert(
                        key,
                        ActiveWatch {
                            watch_id,
                            fs: in_flight.fs,
                            _watcher: watcher,
                        },
                    );
                }
            }
            Ok(None) => {
                self.watch.unsupported.insert(key);
            }
            Err(_) => {
                // Non-fatal (e.g. deleted directory, unsupported mount, or watch limit reached).
                // Leave unwatched until the user navigates away or reloads.
                self.watch.unsupported.insert(key);
            }
        }

        Task::none()
    }

    pub(super) fn handle_fs_watch_event(&mut self, watch_id: u64, event: DirWatchEvent) -> Task<Message> {
        self.record_fs_watch_event_at(watch_id, event, Instant::now())
    }

    pub fn record_fs_watch_event_at(
        &mut self,
        watch_id: u64,
        event: DirWatchEvent,
        now: Instant,
    ) -> Task<Message> {
        if !self.config.file_browsing.auto_refresh {
            return Task::none();
        }
        let Some((key, watch)) = self
            .watch
            .active
            .iter()
            .find(|(_, w)| w.watch_id == watch_id)
        else {
            return Task::none();
        };
        let key = key.clone();
        let fs = Arc::clone(&watch.fs);

        // Watch events have no listing revision to order against. Invalidate the
        // matching generation immediately, then wait for the usual debounce
        // before starting a replacement. A request to another directory can continue.
        let mut restart_load = false;
        for side in [Side::Left, Side::Right] {
            for tab in &mut self.panel_tabs_mut(side).tabs {
                if key.matches(&tab.fs, &tab.cwd) {
                    if tab.listing_status != ListingStatus::Unavailable {
                        tab.listing_status = ListingStatus::Stale;
                    }
                    tab.stale = true;
                }
                if tab.directory_load.as_ref().is_some_and(|load| key.matches(load.fs(), load.path())) {
                    tab.invalidate_directory_load();
                    restart_load = true;
                }
            }
        }

        if matches!(event, DirWatchEvent::Error(_)) {
            // Drop the broken watch and let the next listing surface the provider error.
            self.watch.active.remove(&key);
        }
        self.watch.pending_events.entry(key)
            .and_modify(|pending| {
                pending.last_event = now;
                pending.restart_load |= restart_load;
            })
            .or_insert(PendingEvent {
                _fs: fs,
                first_event: now,
                last_event: now,
                restart_load,
            });
        Task::none()
    }

    fn flush_due_watch_events(&mut self, now: Instant) -> Task<Message> {
        let due_keys: Vec<WatchKey> = self
            .watch
            .pending_events
            .iter()
            .filter(|(_, p)| {
                now.duration_since(p.last_event) >= WATCH_EVENT_DEBOUNCE
                    || now.duration_since(p.first_event) >= WATCH_EVENT_MAX_WAIT
            })
            .map(|(k, _)| k.clone())
            .collect();

        if due_keys.is_empty() {
            return Task::none();
        }

        let mut tasks = Vec::new();
        for key in due_keys {
            let _event = self.watch.pending_events.remove(&key);
            let auto_refresh = self.config.file_browsing.auto_refresh;
            for side in [Side::Left, Side::Right] {
                let active_idx = self.panel_tabs(side).active;
                let mut requests = Vec::new();
                for (idx, tab) in self.panel_tabs(side).tabs.iter().enumerate() {
                    if let Some(load) = &tab.directory_load {
                        if key.matches(load.fs(), load.path())
                            && let Some((target, mode, provider)) = load.restart()
                        {
                            requests.push((tab.id, target, mode, Some(provider), load.pending_navigation()));
                        }
                        continue;
                    }
                    if auto_refresh && idx == active_idx && key.matches(&tab.fs, &tab.cwd) {
                        requests.push((
                            tab.id,
                            tab.cwd.clone(),
                            LoadMode::Reload {
                                select_name: None,
                                scroll_into_view: false,
                                preserve_error: true,
                            },
                            None,
                            None,
                        ));
                    }
                }
                for (tab_id, target, mode, provider, navigation) in requests {
                    tasks.push(if let Some(navigation) = navigation {
                        self.start_resolved_directory(side, tab_id, navigation, mode)
                    } else {
                        self.start_load_tab_on(side, tab_id, target, mode, provider)
                    });
                }
            }
        }

        Task::batch(tasks)
    }

    /// Drain any queued `FsWatchNotification`s from the watch channel synchronously
    /// (used by deterministic hermetic E2E tests).
    pub fn drain_watch_notifications_for_test(&mut self, now: Instant) {
        let mut drained = Vec::new();
        if let Ok(mut guard) = self.watch.event_rx.lock()
            && let Some(rx) = guard.as_mut()
        {
            while let Ok(n) = rx.try_recv() {
                drained.push(n);
            }
        }
        for n in drained {
            let _ = self.record_fs_watch_event_at(n.watch_id, n.event, now);
        }
    }
}
