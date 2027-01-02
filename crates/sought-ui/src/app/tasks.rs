use super::dialogs::Dialog;
use super::message::{LoadMode, Message, Side};
use super::{LoadedDirectory, Sought};
use crate::icons::ResolvedIcons;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::Task;
use sought_config::SessionState;
use sought_fs::{EntryKind, detect_mime_from_bytes, sort_entries_by};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PHASE2_SNIFF_BATCH_SIZE: usize = 64;
const PHASE2_SNIFF_FLUSH_INTERVAL: Duration = Duration::from_millis(50);
const ICON_OVERSCAN_ROWS: usize = 16;
const NATIVE_ICON_BATCH_SIZE: usize = 16;

type SaveRequest<S> = Box<dyn FnOnce(&S) -> Message + Send>;

struct SaveQueue<S: ?Sized> {
    pending: Option<SaveRequest<S>>,
    scheduled: bool,
}

pub(super) struct CoalescedWriter<S: ?Sized> {
    store: Arc<S>,
    queue: Arc<Mutex<SaveQueue<S>>>,
}

impl<S: ?Sized + Send + Sync + 'static> CoalescedWriter<S> {
    pub(super) fn new(store: Arc<S>) -> Self {
        Self {
            store,
            queue: Arc::new(Mutex::new(SaveQueue {
                pending: None,
                scheduled: false,
            })),
        }
    }

    pub(super) fn store(&self) -> Arc<S> {
        Arc::clone(&self.store)
    }

    pub(super) fn enqueue(
        &self,
        save: impl FnOnce(&S) -> Message + Send + 'static,
        on_error: impl Fn(sought_fs::WorkerError) -> Message + Copy + Send + 'static,
    ) -> Task<Message> {
        let mut state = self.queue.lock().unwrap();
        state.pending = Some(Box::new(save));
        if state.scheduled {
            return Task::none();
        }

        let (tx, rx) = iced::futures::channel::oneshot::channel();
        let queue = Arc::clone(&self.queue);
        let store = Arc::clone(&self.store);
        let admitted = sought_fs::spawn_worker(sought_fs::WorkerLane::Persistence, move || {
            let mut result = None;
            loop {
                let next = {
                    let mut state = queue.lock().unwrap();
                    let next = state.pending.take();
                    if next.is_none() {
                        state.scheduled = false;
                    }
                    next
                };
                let Some(next) = next else {
                    break;
                };
                result = Some(sought_fs::run_worker_job(|| next(&store)).unwrap_or_else(on_error));
            }
            if let Some(result) = result {
                let _ = tx.send(result);
            }
        });
        match admitted {
            Ok(job) => {
                state.scheduled = true;
                // Persistence must continue if the screen that requested it goes away.
                job.detach();
                Task::future(await_worker_response(rx, on_error))
            }
            // The pending snapshot is still present. A later enqueue can submit work again.
            Err(error) => Task::done(on_error(error)),
        }
    }
}

async fn await_worker_response<T>(
    rx: iced::futures::channel::oneshot::Receiver<T>,
    on_error: impl FnOnce(sought_fs::WorkerError) -> T,
) -> T {
    rx.await.unwrap_or_else(|_| on_error(sought_fs::WorkerError::NoResponse))
}

fn worker_task<T: Send + 'static>(
    lane: sought_fs::WorkerLane,
    work: impl FnOnce() -> T + Send + 'static,
    on_error: impl FnOnce(sought_fs::WorkerError) -> T + Send + 'static,
) -> Task<T> {
    Task::future(async move {
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        let result = match sought_fs::spawn_worker(lane, move || {
            let _ = tx.send(sought_fs::run_worker_job(work));
        }) {
            Ok(_job) => await_worker_response(rx, Err).await,
            Err(error) => Err(error),
        };
        result.unwrap_or_else(on_error)
    })
}

pub(super) fn spawn_blocking(f: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    spawn_blocking_with_failure(f, Message::BackgroundTaskFailed)
}

pub(super) fn spawn_blocking_with_failure(
    f: impl FnOnce() -> Message + Send + 'static,
    failed: impl FnOnce(sought_fs::WorkerError) -> Message + Send + 'static,
) -> Task<Message> {
    worker_task(sought_fs::WorkerLane::Interactive, f, failed)
}

fn spawn_blocking_stream(
    work: impl FnOnce(iced::futures::channel::mpsc::Sender<Message>) + Send + 'static,
    finished: Message,
    failed: impl Fn(sought_fs::WorkerError) -> Message + Copy + Send + 'static,
) -> Task<Message> {
    use iced::futures::{SinkExt, StreamExt, executor::block_on, stream};

    Task::stream(stream::once(async move {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        match sought_fs::spawn_worker(sought_fs::WorkerLane::Stream, move || {
            let sender = tx.clone();
            let terminal = match sought_fs::run_worker_job(|| work(sender)) {
                Ok(()) => finished,
                Err(error) => failed(error),
            };
            let _ = block_on(tx.send(terminal));
        }) {
            Ok(job) => rx.map(move |message| {
                let _keep_alive = &job;
                message
            }).left_stream(),
            Err(error) => stream::iter([failed(error)]).right_stream(),
        }
    }).flatten())
}

impl Sought {
    pub(super) fn load_all_initial_tabs(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let tab_targets: Vec<(u64, PathBuf)> = self
                .panel_tabs(side)
                .tabs
                .iter()
                .map(|t| (t.id, t.cwd.clone()))
                .collect();
            for (tab_id, target) in tab_targets {
                tasks.push(self.start_load_tab(side, tab_id, target, LoadMode::Navigate));
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn reload_all_tabs(
        &mut self,
        preserve_error: bool,
        select_on_side: Option<(Side, String)>,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let active_idx = self.panel_tabs(side).active;
            let mut active_target = None;
            for (idx, tab) in self.panel_tabs_mut(side).tabs.iter_mut().enumerate() {
                if idx == active_idx {
                    active_target = Some((tab.id, tab.cwd.clone()));
                } else {
                    tab.stale = true;
                }
            }
            if let Some((tab_id, target)) = active_target {
                let select_name = select_on_side
                    .as_ref()
                    .and_then(|(s, name)| (*s == side).then(|| name.clone()));
                let scroll_into_view = select_name.is_some();
                tasks.push(self.start_load_tab(
                    side,
                    tab_id,
                    target,
                    LoadMode::Reload {
                        select_name,
                        scroll_into_view,
                        preserve_error,
                    },
                ));
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn on_tab_activated(&mut self, side: Side) -> Task<Message> {
        let (tab_id, target, is_stale) = {
            let tab = self.panel_tabs(side).active_tab();
            (tab.id, tab.cwd.clone(), tab.stale)
        };
        let task = if is_stale {
            self.start_load_tab(
                side,
                tab_id,
                target,
                LoadMode::Reload {
                    select_name: None,
                    scroll_into_view: false,
                    preserve_error: false,
                },
            )
        } else {
            let work = &mut self.panel_tabs_mut(side).active_tab_mut().icon_work;
            if !work.in_flight {
                work.checked_viewport = None;
            }
            Task::none()
        };
        self.sync_watches();
        task
    }

    pub(super) fn start_load_tab(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
    ) -> Task<Message> {
        self.start_load_tab_on(side, tab_id, target, mode, None)
    }

    fn start_load_tab_on(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
        provider: Option<Arc<dyn sought_fs::FileSystem>>,
    ) -> Task<Message> {
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        let generation = tab.begin_load();
        let fs = provider.unwrap_or_else(|| Arc::clone(&tab.fs));
        let sort = tab.sort;

        let lane = if fs.local_path(&target).is_some() {
            sought_fs::WorkerLane::Interactive
        } else {
            sought_fs::WorkerLane::SlowIo
        };
        let request_target = target.clone();
        let request_mode = mode.clone();
        let (task, handle) = worker_task(
            lane,
            move || {
                let result = fs.read_directory_unsorted(&request_target).map(|mut entries| {
                    sort_entries_by(&mut entries, sort);
                    LoadedDirectory::from(entries)
                });
                Message::DirectoryLoaded {
                    side,
                    tab_id,
                    generation,
                    target: request_target,
                    mode: request_mode,
                    result,
                }
            },
            move |error| Message::DirectoryLoaded {
                side,
                tab_id,
                generation,
                target,
                mode,
                result: Err(error.to_string()),
            },
        ).abortable();
        tab.load_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn start_load_active(
        &mut self,
        side: Side,
        target: PathBuf,
        mode: LoadMode,
    ) -> Task<Message> {
        self.start_load_active_on(side, target, mode, None)
    }

    /// Drive targets and resolvable local history entries can leave a placeholder tab.
    pub(super) fn start_load_local_active(
        &mut self,
        side: Side,
        target: PathBuf,
        mode: LoadMode,
    ) -> Task<Message> {
        let group = self.panel_tabs(side);
        let provider = group.active_tab().has_unavailable_location().then(|| group.local_fs());
        self.start_load_active_on(side, target, mode, provider)
    }

    fn start_load_active_on(
        &mut self,
        side: Side,
        target: PathBuf,
        mode: LoadMode,
        provider: Option<Arc<dyn sought_fs::FileSystem>>,
    ) -> Task<Message> {
        let is_dir_change = matches!(
            mode,
            LoadMode::Navigate | LoadMode::GoUp { .. } | LoadMode::History { .. }
        );
        if is_dir_change
            && self.config.file_browsing.prevent_locked_tab_navigation
            && self.panel_tabs(side).active_tab().locked
            && self.panel_tabs(side).active_tab().cwd != target
        {
            return self.open_dialog(Dialog::LockedTabNotice);
        }
        if matches!(mode, LoadMode::Navigate | LoadMode::GoUp { .. }) {
            self.console.clear_context();
        }
        let tab_id = self.panel_tabs(side).active_tab().id;
        self.start_load_tab_on(side, tab_id, target, mode, provider)
    }

    /// Schedule one viewport at a time. When it finishes, update checks the latest viewport again.
    pub(super) fn update_viewport_icons(&mut self, side: Side) -> Task<Message> {
        let tab = self.panel_tabs(side).active_tab();
        if tab.loading || tab.is_empty() {
            return Task::none();
        }

        let visible = tab.viewport_rows(self.fallback_viewport_height());
        let overscanned = |margin| {
            visible.start.saturating_sub(margin)
                ..visible.end.saturating_add(margin).min(tab.entry_count())
        };
        let refill = overscanned(ICON_OVERSCAN_ROWS / 2);
        let viewport = overscanned(ICON_OVERSCAN_ROWS);
        let work = &mut self.panel_tabs_mut(side).active_tab_mut().icon_work;
        if work.in_flight {
            if work.checked_viewport.as_ref().is_none_or(|previous| {
                visible.start >= previous.end || visible.end <= previous.start
            }) {
                work.cancel.store(true, Ordering::Relaxed);
                work.checked_viewport = None;
            }
            return Task::none();
        }
        // Refill when half the overscan has been used, so small scrolls reuse the previous job.
        if work
            .checked_viewport
            .as_ref()
            .is_some_and(|checked| checked.start <= refill.start && checked.end >= refill.end)
        {
            return Task::none();
        }
        work.checked_viewport = Some(viewport.clone());

        let tab = self.panel_tabs(side).active_tab();
        let tab_id = tab.id;
        let generation = tab.generation;
        let fs = Arc::clone(&tab.fs);
        let icons = &self.appearance.icons;
        let icon_size = icons.icon_size();
        let native = cfg!(any(windows, target_os = "macos"))
            && !icons.is_offline()
            && fs.local_path(&tab.cwd).is_some();
        let mut existing_mimes = HashSet::new();
        let mut pending_files = Vec::new();
        let mut platform_entries = Vec::new();

        // Start with the actual viewport before preparing either overscan margin.
        for index in visible
            .clone()
            .chain(viewport.start..visible.start)
            .chain(visible.end..viewport.end)
        {
            let Some(entry) = tab.entry(index) else {
                continue;
            };
            if native && icons.needs_platform_icon(entry) {
                platform_entries.push(entry.clone());
            }
            if entry.kind.is_dir_like() {
                continue;
            }

            if let Some(mime) = entry.mime_type.as_deref()
                && !icons.has_mime(mime)
            {
                existing_mimes.insert(mime);
            }
            // An executable's provisional icon can arrive before an interrupted content sniff.
            if matches!(
                entry.mime_type.as_deref(),
                None | Some("application/x-executable")
            ) && !tab.icon_work.sniffed_paths.contains(&entry.path)
            {
                let executable = entry.flags.executable;
                pending_files.push((entry.path.clone(), entry.display_file_name(), executable));
            }
        }
        if existing_mimes.is_empty() && pending_files.is_empty() && platform_entries.is_empty() {
            return Task::none();
        }

        let existing_mimes: Vec<_> = existing_mimes.into_iter().map(str::to_owned).collect();
        let mut resolver = icons.viewport_resolver();
        let cancel = Arc::new(AtomicBool::new(false));
        let work = &mut self.panel_tabs_mut(side).active_tab_mut().icon_work;
        work.cancel = Arc::clone(&cancel);
        work.in_flight = true;

        spawn_blocking_stream(move |tx| {
            use iced::futures::{SinkExt, executor::block_on};
            let emit =
                |mimes: Vec<(PathBuf, String)>, sniffed: Vec<PathBuf>, icons: ResolvedIcons| {
                    if !cancel.load(Ordering::Relaxed)
                        && !tx.is_closed()
                        && (!icons.is_empty() || !mimes.is_empty() || !sniffed.is_empty())
                    {
                        let _ = block_on(tx.clone().send(Message::MimeAndIconsReady {
                            side,
                            tab_id,
                            generation,
                            mimes,
                            sniffed,
                            icon_size,
                            icons,
                        }));
                    }
                };

            let mut phase1_mimes = Vec::new();
            let mut phase1_mime_names = existing_mimes;
            let mut sniff_candidates = Vec::new();
            let mut resolved_sniffed = Vec::new();
            for (path, name, executable) in pending_files {
                if cancel.load(Ordering::Relaxed) || tx.is_closed() {
                    return;
                }
                if let Some(mime) = detect_mime_from_bytes(&name, None, false, false) {
                    phase1_mime_names.push(mime.clone());
                    phase1_mimes.push((path.clone(), mime));
                    resolved_sniffed.push(path);
                } else {
                    if executable {
                        let mime = "application/x-executable".to_owned();
                        phase1_mime_names.push(mime.clone());
                        phase1_mimes.push((path.clone(), mime));
                    }
                    sniff_candidates.push((path, name, executable));
                }
            }
            emit(
                phase1_mimes,
                resolved_sniffed,
                resolver.resolve_mimes(&phase1_mime_names),
            );

            // Keep each native call short, especially AppKit batches dispatched to the main thread.
            for entries in platform_entries.chunks(NATIVE_ICON_BATCH_SIZE) {
                if cancel.load(Ordering::Relaxed) || tx.is_closed() {
                    return;
                }
                emit(
                    Vec::new(),
                    Vec::new(),
                    resolver.resolve_platform_entries(entries, fs.as_ref()),
                );
            }

            let mut phase2_mimes = Vec::new();
            let mut phase2_mime_names = Vec::new();
            let mut phase2_sniffed = Vec::new();
            let mut last_flush = Instant::now();
            for (path, name, executable) in sniff_candidates {
                if cancel.load(Ordering::Relaxed) || tx.is_closed() {
                    return;
                }
                if let Some(mime) = fs.detect_mime(&path, &name, false, executable)
                    && !(executable && mime == "application/x-executable")
                {
                    phase2_mime_names.push(mime.clone());
                    phase2_mimes.push((path.clone(), mime));
                }
                phase2_sniffed.push(path);
                if phase2_sniffed.len() >= PHASE2_SNIFF_BATCH_SIZE
                    || last_flush.elapsed() >= PHASE2_SNIFF_FLUSH_INTERVAL
                {
                    emit(
                        std::mem::take(&mut phase2_mimes),
                        std::mem::take(&mut phase2_sniffed),
                        resolver.resolve_mimes(&phase2_mime_names),
                    );
                    phase2_mime_names.clear();
                    last_flush = Instant::now();
                }
            }
            emit(
                phase2_mimes,
                phase2_sniffed,
                resolver.resolve_mimes(&phase2_mime_names),
            );
        }, Message::ViewportIconsFinished {
            side,
            tab_id,
            generation,
        }, move |error| Message::ViewportIconsFailed {
            side,
            tab_id,
            generation,
            error,
        })
    }

    pub(super) fn apply_resolved_icons(&mut self, icons: ResolvedIcons) {
        if !icons.path_icons.is_empty() {
            let fallback_height = self.fallback_viewport_height();
            let viewport_paths = [&self.left, &self.right].into_iter().flat_map(|group| {
                let tab = group.active_tab();
                let visible = tab.viewport_rows(fallback_height);
                let rows = tab
                    .icon_work
                    .checked_viewport
                    .as_ref()
                    .filter(|checked| checked.start <= visible.start && checked.end >= visible.end)
                    .cloned()
                    .unwrap_or(visible);
                tab.visible_entries()
                    .skip(rows.start)
                    .take(rows.len())
                    .map(|entry| entry.path.as_path())
            });
            self.appearance.icons.touch_path_icons(viewport_paths);
        }
        self.appearance.icons.apply_resolved(icons);
    }

    pub(super) fn persist_session(&self) -> Task<Message> {
        let mut preview_sessions = if self.config.preview.persist_sessions.persist_to_disk() {
            self.preview.sessions.clone()
        } else {
            Vec::new()
        };
        if self.config.preview.persist_sessions.persist_to_disk() {
            for previewer in self.preview.windows.values() {
                if let Some(snap) = previewer.snapshot_session() {
                    preview_sessions.retain(|s| s.path != snap.path);
                    preview_sessions.insert(0, snap);
                }
            }
            if let Some(qv) = &self.preview.quick_view
                && let Some(snap) = qv.previewer.snapshot_session()
            {
                preview_sessions.retain(|s| s.path != snap.path);
                preview_sessions.insert(0, snap);
            }
            if preview_sessions.len() > sought_config::MAX_PREVIEW_SESSIONS {
                preview_sessions.truncate(sought_config::MAX_PREVIEW_SESSIONS);
            }
        }
        let session = SessionState {
            left: self.left.to_session(),
            right: self.right.to_session(),
            command_history: self.console.history.clone(),
            preview_sessions,
        };
        self.session_writer.enqueue(
            move |store| Message::SessionSaved(store.save(&session)),
            |error| Message::SessionSaved(Err(error.to_string())),
        )
    }

    pub(super) fn persist_config(&self) -> Task<Message> {
        let config = self.config.clone();
        self.config_writer.enqueue(
            move |store| Message::ConfigSaved(store.save(&config)),
            |error| Message::ConfigSaved(Err(error.to_string())),
        )
    }

    pub(super) fn refresh_config_warnings(&self) -> Task<Message> {
        let store = self.config_writer.store();
        spawn_blocking(move || match store.load() {
            Ok(Some(loaded)) => Message::ConfigWarningsRefreshed {
                warnings: loaded.warnings,
                error: None,
            },
            Ok(None) => Message::ConfigWarningsRefreshed {
                warnings: Vec::new(),
                error: None,
            },
            Err(err) => Message::ConfigWarningsRefreshed {
                warnings: Vec::new(),
                error: Some(err),
            },
        })
    }

    pub(super) fn restore_tab_scroll(&self, side: Side) -> Task<Message> {
        let tab = self.panel_tabs(side).active_tab();
        operation::scroll_to(
            tab.scroll_id.clone(),
            AbsoluteOffset {
                x: 0.0,
                y: tab.scroll_y,
            },
        )
    }

    pub(super) fn open_path_in_new_tab(&mut self, side: Side, path: PathBuf) -> Task<Message> {
        self.active = side;
        self.dismiss_transient_ui();
        let scroll_id = Self::scroll_id_for(side);
        let tab_id = self.panel_tabs_mut(side).open_path(path.clone(), scroll_id);
        let scroll_task = self.panel_tabs_mut(side).active_tab_mut().scroll_to_top();
        let load_task = self.start_load_tab(side, tab_id, path, LoadMode::Navigate);
        let save_task = self.persist_session();
        Task::batch([scroll_task, load_task, save_task])
    }

    pub(super) fn history_back(&mut self, side: Side) -> Task<Message> {
        let target = self.panel_tabs(side).active_tab().history.back_target();
        if let Some((index, path)) = target {
            self.start_load_local_active(side, path, LoadMode::History { index })
        } else {
            Task::none()
        }
    }

    pub(super) fn history_forward(&mut self, side: Side) -> Task<Message> {
        let target = self.panel_tabs(side).active_tab().history.forward_target();
        if let Some((index, path)) = target {
            self.start_load_local_active(side, path, LoadMode::History { index })
        } else {
            Task::none()
        }
    }

    pub(super) fn history_jump(&mut self, side: Side, index: usize) -> Task<Message> {
        let target = self.panel_tabs(side).active_tab().history.entry_target(index);
        if let Some(path) = target {
            self.start_load_local_active(side, path, LoadMode::History { index })
        } else {
            Task::none()
        }
    }

    pub(super) fn go_up_active(&mut self) -> Task<Message> {
        let side = self.active;
        let panel = self.active_panel();
        let Some(parent) = panel.cwd.parent().map(PathBuf::from) else {
            return Task::none();
        };
        let select_name = panel
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        self.start_load_active(side, parent, LoadMode::GoUp { select_name })
    }

    pub(super) fn enter_selected(&mut self) -> Task<Message> {
        let side = self.active;
        let (entry, fs) = {
            let panel = self.active_panel();
            (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
        };

        let Some(entry) = entry else {
            return Task::none();
        };

        if entry.kind == EntryKind::Parent {
            return self.go_up_active();
        } else if entry.kind.is_dir_like() {
            return self.start_load_active(side, entry.path, LoadMode::Navigate);
        }

        if let Some(local_path) = fs.local_path(&entry.path) {
            let launcher = Arc::clone(&self.launcher);
            return spawn_blocking(move || Message::LaunchFinished(launcher.view_file(&local_path)));
        }

        self.active_panel_mut().error =
            Some("Opening files on a non-local filesystem is not supported yet".into());
        Task::none()
    }

    pub(super) fn handle_directory_loaded(
        &mut self,
        side: Side,
        tab_id: u64,
        generation: u64,
        target: PathBuf,
        mode: LoadMode,
        result: Result<LoadedDirectory, String>,
    ) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let is_active_tab = self.panel_tabs(side).active_tab().id == tab_id;
        let local_fs = self.panel_tabs(side).local_fs();

        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        if tab.generation != generation {
            return Task::none();
        }
        tab.load_task = None;

        match result {
            Ok(entries) => {
                let leaving_unavailable = tab.has_unavailable_location();
                if leaving_unavailable {
                    // A placeholder never produces a listing. Only a successful explicit
                    // local navigation reaches this branch while the tab is unavailable.
                    tab.fs = local_fs;
                }
                let session_dirty = leaving_unavailable || match &mode {
                    LoadMode::Navigate | LoadMode::GoUp { .. } => tab.cwd != target,
                    LoadMode::History { index } => tab.cwd != target || tab.history.index != *index,
                    LoadMode::Reload { .. } => false,
                };
                let scroll_kind = match &mode {
                    LoadMode::Navigate | LoadMode::History { .. } => 1u8,
                    LoadMode::GoUp { .. } => 2u8,
                    LoadMode::Reload {
                        scroll_into_view: true,
                        ..
                    } => 2u8,
                    LoadMode::Reload {
                        scroll_into_view: false,
                        ..
                    } => 0u8,
                };
                tab.apply_loaded(target, entries, mode, case_mode);
                let needs_follow_up_reload = tab.reload_pending;
                tab.reload_pending = false;
                let follow_up_target = needs_follow_up_reload.then(|| tab.cwd.clone());
                let scroll_task = if is_active_tab {
                    if scroll_kind != 0 {
                        self.suppress_hover_cursor();
                    }
                    let tab = self.panel_tabs_mut(side).find_tab_mut(tab_id).unwrap();
                    match scroll_kind {
                        1 => tab.scroll_to_top(),
                        2 => tab.scroll_cursor_into_view(fallback_h),
                        _ => Task::none(),
                    }
                } else {
                    Task::none()
                };

                let mut tasks = vec![scroll_task];
                if session_dirty {
                    tasks.push(self.persist_session());
                }
                if is_active_tab {
                    self.sync_watches();
                }
                if let Some(reload_target) = follow_up_target {
                    tasks.push(self.start_load_tab(
                        side,
                        tab_id,
                        reload_target,
                        LoadMode::Reload {
                            select_name: None,
                            scroll_into_view: false,
                            preserve_error: true,
                        },
                    ));
                }
                Task::batch(tasks)
            }
            Err(err) => {
                tab.loading = false;
                tab.error = Some(err);
                Task::none()
            }
        }
    }

    pub(super) fn handle_create_dir_finished(
        &mut self,
        side: Side,
        tab_id: u64,
        name: String,
        result: Result<(), String>,
    ) -> Task<Message> {
        match result {
            Ok(()) => {
                let Some(target) = self
                    .panel_tabs(side)
                    .find_tab(tab_id)
                    .map(|t| t.cwd.clone())
                else {
                    return Task::none();
                };
                self.start_load_tab(
                    side,
                    tab_id,
                    target,
                    LoadMode::Reload {
                        select_name: Some(name),
                        scroll_into_view: true,
                        preserve_error: false,
                    },
                )
            }
            Err(err) => {
                if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) {
                    tab.error = Some(err);
                }
                Task::none()
            }
        }
    }

    pub(super) fn handle_create_file_finished(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
        result: Result<(), String>,
    ) -> Task<Message> {
        match result {
            Ok(()) => {
                let tab = self.panel_tabs(side).find_tab(tab_id);
                let local_target = tab.and_then(|t| t.fs.local_path(&target));
                let edit_task = if let Some(local_path) = local_target {
                    let launcher = Arc::clone(&self.launcher);
                    spawn_blocking(move || Message::LaunchFinished(launcher.edit_file(&local_path)))
                } else {
                    Task::none()
                };
                let reload_task = if let Some(cwd) = tab.map(|t| t.cwd.clone()) {
                    self.start_load_tab(
                        side,
                        tab_id,
                        cwd,
                        LoadMode::Reload {
                            select_name: Some(name),
                            scroll_into_view: true,
                            preserve_error: true,
                        },
                    )
                } else {
                    Task::none()
                };
                Task::batch([edit_task, reload_task])
            }
            Err(err) => {
                if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) {
                    tab.error = Some(err);
                }
                Task::none()
            }
        }
    }

    pub(super) fn handle_delete_finished(&mut self, error: Option<String>) -> Task<Message> {
        self.active_panel_mut().select_none();
        let has_err = error.is_some();
        if let Some(err) = error {
            self.active_panel_mut().error = Some(err);
        }
        self.reload_all_tabs(has_err, None)
    }
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    use iced::futures::{executor::block_on, StreamExt};
    use std::sync::mpsc;

    #[test]
    fn dropped_worker_response_becomes_a_typed_error() {
        let (tx, rx) = iced::futures::channel::oneshot::channel::<Result<(), sought_fs::WorkerError>>();
        drop(tx);
        assert_eq!(
            block_on(await_worker_response(rx, Err)),
            Err(sought_fs::WorkerError::NoResponse)
        );
    }

    #[test]
    fn a_slow_persistence_job_retains_the_latest_snapshot() {
        let timeout = Duration::from_secs(5);
        let store = Arc::new(Mutex::new(Vec::new()));
        let writer = CoalescedWriter::new(Arc::clone(&store));
        let (writing_tx, writing_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (saved_tx, saved_rx) = mpsc::channel();
        let on_error = |error: sought_fs::WorkerError| Message::SessionSaved(Err(error.to_string()));
        let first = writer.enqueue(move |store| {
            writing_tx.send(()).unwrap();
            release_rx.recv_timeout(timeout).unwrap();
            store.lock().unwrap().push(0);
            Message::SessionSaved(Ok(()))
        }, on_error);
        writing_rx.recv_timeout(timeout).unwrap();

        // More submissions than the persistence lane could have queued separately.
        for value in 1..64 {
            drop(writer.enqueue(move |store| {
                store.lock().unwrap().push(value);
                Message::SessionSaved(Ok(()))
            }, on_error));
        }
        drop(writer.enqueue(move |store| {
            store.lock().unwrap().push(64);
            saved_tx.send(()).unwrap();
            Message::SessionSaved(Ok(()))
        }, on_error));

        drop(first);
        release_tx.send(()).unwrap();
        saved_rx.recv_timeout(timeout).unwrap();
        assert_eq!(*store.lock().unwrap(), vec![0, 64]);
    }

    #[test]
    fn dropping_a_full_stream_wakes_its_producer() {
        use iced::futures::SinkExt;

        let (begin_tx, begin_rx) = mpsc::channel();
        let (filled_tx, filled_rx) = mpsc::channel();
        let (closed_tx, closed_rx) = mpsc::channel();
        let message = || Message::SessionSaved(Ok(()));
        let task = spawn_blocking_stream(move |mut tx| {
            block_on(tx.send(message())).unwrap();
            begin_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            loop {
                match tx.try_send(message()) {
                    Ok(()) => {}
                    Err(err) if err.is_full() => break,
                    Err(_) => panic!("receiver closed before backpressure"),
                }
            }
            filled_tx.send(()).unwrap();
            let closed = block_on(tx.send(message())).is_err();
            closed_tx.send(closed).unwrap();
        }, message(), Message::BackgroundTaskFailed);
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        assert!(block_on(stream.next()).is_some());
        begin_tx.send(()).unwrap();
        filled_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(stream);
        assert!(closed_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    }
}
