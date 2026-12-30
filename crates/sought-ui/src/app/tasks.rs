use super::dialogs::Dialog;
use super::message::{LoadMode, Message, Side};
use super::Sought;
use crate::icons::ResolvedIcons;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::Task;
use sought_config::SessionState;
use sought_fs::{detect_mime_from_bytes, sort_entries_by, EntryKind, FileEntry};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PHASE2_SNIFF_BATCH_SIZE: usize = 64;
const PHASE2_SNIFF_FLUSH_INTERVAL: Duration = Duration::from_millis(50);
const VISIBLE_SNIFF_OVERSCAN_ROWS: usize = 16;

pub(super) struct CoalescedWriter<S: ?Sized> {
    store: Arc<S>,
    lock: Arc<Mutex<()>>,
    seq: Arc<AtomicU64>,
}

impl<S: ?Sized + Send + Sync + 'static> CoalescedWriter<S> {
    pub(super) fn new(store: Arc<S>) -> Self {
        Self {
            store,
            lock: Arc::new(Mutex::new(())),
            seq: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(super) fn store(&self) -> Arc<S> {
        Arc::clone(&self.store)
    }

    pub(super) fn enqueue<M, F>(&self, superseded: M, save: F) -> Task<M>
    where
        M: Send + 'static,
        F: FnOnce(&S) -> M + Send + 'static,
    {
        let store = Arc::clone(&self.store);
        let lock = Arc::clone(&self.lock);
        let seq_counter = Arc::clone(&self.seq);
        let my_seq = seq_counter.fetch_add(1, Ordering::AcqRel) + 1;
        spawn_blocking(move || {
            let _guard = lock.lock().unwrap();
            if seq_counter.load(Ordering::Acquire) > my_seq {
                return superseded;
            }
            save(&store)
        })
    }
}

pub(super) fn spawn_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    Task::future(async move {
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        sought_fs::spawn_worker(move || {
            let _ = tx.send(f());
        });
        rx.await.expect("background task panicked")
    })
}

pub(super) fn spawn_blocking_stream<T: Send + 'static>(
    f: impl FnOnce(iced::futures::channel::mpsc::UnboundedSender<T>) + Send + 'static,
) -> Task<T> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        f(tx);
    });
    Task::stream(rx)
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
            self.start_mime_and_icons_task(side, tab_id)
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
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        let generation = tab.begin_load();
        let fs = Arc::clone(&tab.fs);
        let sort = tab.sort;

        spawn_blocking(move || {
            let result = fs.read_directory_unsorted(&target).map(|mut entries| {
                sort_entries_by(&mut entries, sort);
                entries
            });
            Message::DirectoryLoaded {
                side,
                tab_id,
                generation,
                target,
                mode,
                result,
            }
        })
    }

    pub(super) fn start_load_active(
        &mut self,
        side: Side,
        target: PathBuf,
        mode: LoadMode,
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
        self.start_load_tab(side, tab_id, target, mode)
    }

    pub(super) fn start_mime_and_icons_task(&self, side: Side, tab_id: u64) -> Task<Message> {
        let Some(tab) = self.panel_tabs(side).find_tab(tab_id) else {
            return Task::none();
        };
        let generation = tab.generation;
        let cancel = Arc::clone(&tab.mime_cancel);
        let fs = Arc::clone(&tab.fs);

        let mut seen_existing_mimes: HashSet<&str> = HashSet::new();
        let mut existing_mimes: Vec<String> = Vec::new();
        let mut visible_pending: Vec<(PathBuf, String, bool)> = Vec::new();
        let mut offscreen_pending: Vec<(PathBuf, String, bool)> = Vec::new();

        // Prioritize currently visible rows (plus small overscan) so icons in view resolve first.
        let row_h = tab.row_height.max(1.0);
        let view_h = if tab.viewport_height > 0.0 {
            tab.viewport_height
        } else {
            self.fallback_viewport_height()
        };
        let first_visible = (tab.scroll_y / row_h).floor().max(0.0) as usize;
        let visible_rows = (view_h / row_h).ceil().max(1.0) as usize;
        let vis_start = first_visible.saturating_sub(VISIBLE_SNIFF_OVERSCAN_ROWS);
        let vis_end = first_visible
            .saturating_add(visible_rows)
            .saturating_add(VISIBLE_SNIFF_OVERSCAN_ROWS)
            .min(tab.visible_indices.len());
        let visible_all_indices: HashSet<usize> = if vis_start < vis_end {
            tab.visible_indices[vis_start..vis_end]
                .iter()
                .copied()
                .collect()
        } else {
            HashSet::new()
        };

        for (all_idx, entry) in tab.all_entries.iter().enumerate() {
            if entry.kind.is_dir_like() {
                continue;
            }
            if let Some(existing) = &entry.mime_type {
                if !self.appearance.icons.has_mime(existing)
                    && seen_existing_mimes.insert(existing.as_str())
                {
                    existing_mimes.push(existing.clone());
                }
            } else if !tab.sniffed_paths.contains(&entry.path) {
                let raw_name = entry.display_file_name();
                let is_exec = entry.attr_text.starts_with('-') && entry.attr_text.contains('x');
                let item = (entry.path.clone(), raw_name, is_exec);
                if visible_all_indices.contains(&all_idx) {
                    visible_pending.push(item);
                } else {
                    offscreen_pending.push(item);
                }
            }
        }
        visible_pending.extend(offscreen_pending);
        let pending_files = visible_pending;

        #[cfg(any(windows, target_os = "macos"))]
        let platform_entries = if self.appearance.icons.is_offline() {
            Vec::new()
        } else {
            tab.all_entries.clone()
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let platform_entries: Vec<FileEntry> = Vec::new();

        if existing_mimes.is_empty() && pending_files.is_empty() && platform_entries.is_empty() {
            return Task::none();
        }

        let mut resolver = self.appearance.icons.resolver();

        spawn_blocking_stream(move |tx| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }

            // Phase 1: fast filename/extension/executable MIME detection + OS icon resolution.
            let mut icons = resolver.resolve_platform_entries(&platform_entries, fs.as_ref());
            let mut phase1_mimes: Vec<(PathBuf, String)> = Vec::new();
            let mut phase1_mime_names: Vec<String> = existing_mimes;
            let mut sniff_candidates: Vec<(PathBuf, String, bool)> = Vec::new();
            let mut resolved_sniffed: Vec<PathBuf> = Vec::new();

            for (path, raw_name, is_exec) in pending_files {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let by_name = detect_mime_from_bytes(&raw_name, None, false, false);

                if let Some(mime) = by_name {
                    phase1_mime_names.push(mime.clone());
                    phase1_mimes.push((path.clone(), mime));
                    resolved_sniffed.push(path);
                } else {
                    if is_exec {
                        let exec_mime = "application/x-executable".to_string();
                        phase1_mime_names.push(exec_mime.clone());
                        phase1_mimes.push((path.clone(), exec_mime));
                    }
                    sniff_candidates.push((path, raw_name, is_exec));
                }
            }

            let resolved_phase1 = resolver.resolve_mimes(&phase1_mime_names);
            icons.mime_icons.extend(resolved_phase1.mime_icons);
            icons.icon_names.extend(resolved_phase1.icon_names);

            if !cancel.load(Ordering::Relaxed)
                && (!phase1_mimes.is_empty()
                    || !resolved_sniffed.is_empty()
                    || !icons.mime_icons.is_empty()
                    || !icons.path_icons.is_empty()
                    || !icons.icon_names.is_empty())
            {
                let _ = tx.unbounded_send(Message::MimeAndIconsReady {
                    side,
                    tab_id,
                    generation,
                    mimes: phase1_mimes,
                    sniffed: resolved_sniffed,
                    icons,
                });
            }

            // Phase 2: async content sniffing via the backend's `FileSystem::detect_mime`,
            // flushed incrementally so visible icons appear immediately in large directories.
            if sniff_candidates.is_empty() {
                return;
            }

            let mut phase2_mimes: Vec<(PathBuf, String)> = Vec::new();
            let mut phase2_mime_names: Vec<String> = Vec::new();
            let mut phase2_sniffed: Vec<PathBuf> = Vec::new();
            let mut last_flush = Instant::now();

            for (path, raw_name, is_exec) in sniff_candidates {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(mime) = fs.detect_mime(&path, &raw_name, false, is_exec)
                    && !(is_exec && mime == "application/x-executable")
                {
                    phase2_mime_names.push(mime.clone());
                    phase2_mimes.push((path.clone(), mime));
                }
                phase2_sniffed.push(path);

                if phase2_sniffed.len() >= PHASE2_SNIFF_BATCH_SIZE
                    || last_flush.elapsed() >= PHASE2_SNIFF_FLUSH_INTERVAL
                {
                    let phase2_icons = resolver.resolve_mimes(&phase2_mime_names);
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = tx.unbounded_send(Message::MimeAndIconsReady {
                            side,
                            tab_id,
                            generation,
                            mimes: std::mem::take(&mut phase2_mimes),
                            sniffed: std::mem::take(&mut phase2_sniffed),
                            icons: phase2_icons,
                        });
                    }
                    phase2_mime_names.clear();
                    last_flush = Instant::now();
                }
            }

            if cancel.load(Ordering::Relaxed)
                || (phase2_mimes.is_empty() && phase2_sniffed.is_empty())
            {
                return;
            }

            let phase2_icons = resolver.resolve_mimes(&phase2_mime_names);
            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.unbounded_send(Message::MimeAndIconsReady {
                    side,
                    tab_id,
                    generation,
                    mimes: phase2_mimes,
                    sniffed: phase2_sniffed,
                    icons: phase2_icons,
                });
            }
        })
    }

    pub(super) fn persist_session(&self) -> Task<Message> {
        let session = SessionState {
            left: self.left.to_session(),
            right: self.right.to_session(),
            command_history: self.console.history.clone(),
        };
        self.session_writer
            .enqueue(Message::SessionSaved(Ok(())), move |store| {
                Message::SessionSaved(store.save(&session))
            })
    }

    pub(super) fn persist_config(&self) -> Task<Message> {
        let config = self.config.clone();
        self.config_writer
            .enqueue(Message::ConfigSaved(Ok(())), move |store| {
                Message::ConfigSaved(store.save(&config))
            })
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
            self.start_load_active(side, path, LoadMode::History { index })
        } else {
            Task::none()
        }
    }

    pub(super) fn history_forward(&mut self, side: Side) -> Task<Message> {
        let target = self.panel_tabs(side).active_tab().history.forward_target();
        if let Some((index, path)) = target {
            self.start_load_active(side, path, LoadMode::History { index })
        } else {
            Task::none()
        }
    }

    pub(super) fn history_jump(&mut self, side: Side, index: usize) -> Task<Message> {
        let target = self.panel_tabs(side).active_tab().history.entry_target(index);
        if let Some(path) = target {
            self.start_load_active(side, path, LoadMode::History { index })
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
        result: Result<Vec<FileEntry>, String>,
    ) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let is_active_tab = self.panel_tabs(side).active_tab().id == tab_id;

        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        if tab.generation != generation {
            return Task::none();
        }

        match result {
            Ok(entries) => {
                let session_dirty = match &mode {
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

                let mut tasks = vec![scroll_task, self.start_mime_and_icons_task(side, tab_id)];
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

    pub(super) fn handle_mime_and_icons_ready(
        &mut self,
        side: Side,
        tab_id: u64,
        generation: u64,
        mimes: Vec<(PathBuf, String)>,
        sniffed: Vec<PathBuf>,
        icons: ResolvedIcons,
    ) -> Task<Message> {
        self.appearance.icons.apply_resolved(icons);
        if !mimes.is_empty() || !sniffed.is_empty() {
            let mime_map: HashMap<PathBuf, String> = mimes.into_iter().collect();
            if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id)
                && tab.generation == generation
            {
                tab.apply_mime_updates(&mime_map);
                tab.mark_sniffed(&sniffed);
            }
            if let Some((_, prop_entry)) = &mut self.windows.properties
                && let Some(mime) = mime_map.get(&prop_entry.path)
            {
                prop_entry.mime_type = Some(mime.clone());
            }
        }
        Task::none()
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
