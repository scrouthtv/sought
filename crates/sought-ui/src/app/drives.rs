use super::message::{LoadMode, Message, Side};
use super::tasks::{spawn_blocking, worker_task};
use super::Sought;
use iced::futures::channel::mpsc;
use iced::futures::StreamExt;
use iced::{Point, Subscription, Task};
use sought_config::DriveClickBehavior;
use sought_drives::{
    DriveChangeEvent, DriveId, DriveInfo, DriveKind, DriveListOptions, DriveManager, DriveTarget,
    DriveWatcher,
};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static NEXT_DRIVE_STREAM_ID: AtomicU64 = AtomicU64::new(1);

fn next_stream_id() -> u64 {
    NEXT_DRIVE_STREAM_ID.fetch_add(1, Ordering::Relaxed)
}

struct DriveStreamData {
    id: u64,
    rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<DriveChangeEvent>>>>,
}

impl Hash for DriveStreamData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// Floating context menu state opened by right-clicking a drive button.
#[derive(Debug, Clone)]
pub struct DriveContextMenuState {
    pub side: Side,
    pub drive_id: DriveId,
    pub is_mounted: bool,
    pub can_mount: bool,
    pub can_unmount: bool,
    pub can_eject: bool,
    pub position: Point,
}

/// Cohesive drive-bar subsystem grouped on `Sought`.
pub struct DriveState {
    pub(super) manager: Arc<dyn DriveManager>,
    pub(super) list: Vec<DriveInfo>,
    pub(super) busy: HashSet<DriveId>,
    pub(super) generation: u64,
    pub(super) last_visited_left: HashMap<DriveId, PathBuf>,
    pub(super) last_visited_right: HashMap<DriveId, PathBuf>,
    watcher_stream_id: u64,
    watcher_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<DriveChangeEvent>>>>,
    _watcher: Option<Box<dyn DriveWatcher>>,
}

impl DriveState {
    pub(super) fn new(manager: Arc<dyn DriveManager>) -> Self {
        let (tx, rx) = mpsc::unbounded();
        let watcher = manager
            .watch(Box::new(move |evt| {
                let _ = tx.unbounded_send(evt);
            }))
            .ok()
            .flatten();

        Self {
            manager,
            list: Vec::new(),
            busy: HashSet::new(),
            generation: 0,
            last_visited_left: HashMap::new(),
            last_visited_right: HashMap::new(),
            watcher_stream_id: next_stream_id(),
            watcher_rx: Arc::new(Mutex::new(Some(rx))),
            _watcher: watcher,
        }
    }

    pub fn drives(&self) -> &[DriveInfo] {
        &self.list
    }

    pub fn is_busy(&self, id: &DriveId) -> bool {
        self.busy.contains(id)
    }

    pub fn find(&self, id: &DriveId) -> Option<&DriveInfo> {
        self.list.iter().find(|d| &d.id == id)
    }

    /// Return the ID of the drive whose mountpoint is the longest prefix match for `path`.
    /// Falls back to `Home` when `path` equals the home directory and no sub-mount matches better.
    pub fn active_drive_for_path(&self, path: &Path, is_local: bool) -> Option<&DriveId> {
        if !is_local {
            return None;
        }
        let mut best: Option<(&DriveId, usize, bool)> = None;
        for drive in &self.list {
            let Some(mp) = drive.local_mount_point() else {
                continue;
            };
            if path.starts_with(mp) {
                let len = mp.as_os_str().len();
                let is_home = drive.kind == DriveKind::Home;
                let replace = match best {
                    None => true,
                    Some((_, best_len, best_is_home)) => {
                        len > best_len || (len == best_len && is_home && !best_is_home)
                    }
                };
                if replace {
                    best = Some((&drive.id, len, is_home));
                }
            }
        }
        best.map(|(id, _, _)| id)
    }

    /// Remember the most recently visited directory for whichever drive contains `path`.
    pub(super) fn record_visited(&mut self, side: Side, path: &Path, is_local: bool) {
        let Some(id) = self.active_drive_for_path(path, is_local).cloned() else {
            return;
        };
        let map = match side {
            Side::Left => &mut self.last_visited_left,
            Side::Right => &mut self.last_visited_right,
        };
        map.insert(id, path.to_path_buf());
    }

    pub(super) fn last_visited(&self, side: Side, id: &DriveId) -> Option<&PathBuf> {
        match side {
            Side::Left => self.last_visited_left.get(id),
            Side::Right => self.last_visited_right.get(id),
        }
    }

    pub(super) fn subscription(&self) -> Subscription<Message> {
        let data = DriveStreamData {
            id: self.watcher_stream_id,
            rx: Arc::clone(&self.watcher_rx),
        };
        Subscription::run_with(data, |data| {
            let rx = data.rx.lock().ok().and_then(|mut g| g.take());
            iced::futures::stream::unfold(rx, |mut state| async move {
                let rx_ref = state.as_mut()?;
                let _evt = rx_ref.next().await?;
                Some((Message::DriveHotplugChanged, state))
            })
        })
    }
}

impl Sought {
    pub(super) fn drive_list_options(&self) -> DriveListOptions {
        DriveListOptions {
            show_unmounted: self.config.drives.show_unmounted,
            show_home: self.config.drives.show_home,
            show_ignored: self.config.drives.show_ignored,
            hidden_mounts: self.config.drives.hidden_mounts.clone(),
        }
    }

    pub(super) fn refresh_drives(&mut self) -> Task<Message> {
        self.drives.generation = self.drives.generation.wrapping_add(1);
        let generation = self.drives.generation;
        let manager = Arc::clone(&self.drives.manager);
        let opts = self.drive_list_options();
        spawn_blocking(move || Message::DrivesLoaded {
            generation,
            result: manager.list_drives(&opts),
        })
    }

    pub(super) fn handle_drives_loaded(
        &mut self,
        generation: u64,
        result: Result<Vec<DriveInfo>, String>,
    ) -> Task<Message> {
        if generation != self.drives.generation {
            return Task::none();
        }
        if let Ok(list) = result {
            self.drives.list = list;
        }
        Task::none()
    }

    pub(super) fn handle_drive_clicked(
        &mut self,
        side: Side,
        id: DriveId,
        open_new_tab: bool,
    ) -> Task<Message> {
        self.dismiss_transient_ui();
        self.active = side;

        let Some(drive) = self.drives.find(&id).cloned() else {
            return Task::none();
        };

        if let Some(DriveTarget::Local(root)) = drive.target.clone() {
            let current_cwd = self.panel_tabs(side).active_tab().cwd.clone();
            let is_local = self.panel_tabs(side).active_tab().fs.local_path(&current_cwd).is_some();
            let active_id = self.drives.active_drive_for_path(&current_cwd, is_local).cloned();

            let target = if !open_new_tab
                && self.config.drives.click_behavior == DriveClickBehavior::LastVisited
                && active_id.as_ref() != Some(&id)
                && let Some(last) = self.drives.last_visited(side, &id).cloned()
                && last.starts_with(&root)
            {
                last
            } else {
                root
            };

            return self.navigate_panel_to(side, target, open_new_tab);
        }

        if let Some(DriveTarget::Remote { root, .. }) = drive.target {
            let saved = sought_config::SavedLocation::Mounted { root, layers: Vec::new(), path: Default::default() };
            if open_new_tab {
                let scroll_id = Self::scroll_id_for(side);
                self.panel_tabs_mut(side).open_saved(saved.clone(), scroll_id);
            }
            return self.start_saved_navigation(side, saved, LoadMode::Navigate);
        }

        if !drive.state.is_mounted() && !self.drives.is_busy(&id) {
            self.drives.busy.insert(id.clone());
            let manager = Arc::clone(&self.drives.manager);
            let failed_id = id.clone();
            return worker_task(
                sought_fs::WorkerLane::SlowIo,
                move || Message::DriveMountFinished {
                    side,
                    id: id.clone(),
                    open_new_tab,
                    result: manager.mount(&id),
                },
                move |error| Message::DriveMountFinished {
                    side,
                    id: failed_id,
                    open_new_tab,
                    result: Err(error.to_string()),
                },
            );
        }

        Task::none()
    }

    fn navigate_panel_to(&mut self, side: Side, target: PathBuf, open_new_tab: bool) -> Task<Message> {
        if open_new_tab {
            let scroll_id = Self::scroll_id_for(side);
            let tab_id = self.panel_tabs_mut(side).open_local_path(target.clone(), scroll_id);
            let load = self.start_load_tab(side, tab_id, target, LoadMode::Navigate);
            return Task::batch([load, self.persist_session()]);
        }

        self.start_load_local_active(side, target, LoadMode::Navigate)
    }

    pub(super) fn handle_drive_mount_finished(
        &mut self,
        side: Side,
        id: DriveId,
        open_new_tab: bool,
        result: Result<PathBuf, String>,
    ) -> Task<Message> {
        self.drives.busy.remove(&id);
        let refresh = self.refresh_drives();
        match result {
            Ok(mount_point) => {
                let nav = self.navigate_panel_to(side, mount_point, open_new_tab);
                Task::batch([refresh, nav])
            }
            Err(err) => {
                self.panel_tabs_mut(side).active_tab_mut().error = Some(err);
                refresh
            }
        }
    }

    pub(super) fn handle_drive_unmount(&mut self, id: DriveId) -> Task<Message> {
        self.menus.drive_context = None;
        if self.drives.is_busy(&id) {
            return Task::none();
        }
        let mount_point = self
            .drives
            .find(&id)
            .and_then(|d| d.local_mount_point().cloned());
        self.drives.busy.insert(id.clone());
        let manager = Arc::clone(&self.drives.manager);
        let failed_id = id.clone();
        let failed_mount_point = mount_point.clone();
        worker_task(
            sought_fs::WorkerLane::SlowIo,
            move || Message::DriveUnmountFinished {
                id: id.clone(),
                mount_point,
                result: manager.unmount(&id),
            },
            move |error| Message::DriveUnmountFinished {
                id: failed_id,
                mount_point: failed_mount_point,
                result: Err(error.to_string()),
            },
        )
    }

    pub(super) fn handle_drive_unmount_finished(
        &mut self,
        id: DriveId,
        mount_point: Option<PathBuf>,
        result: Result<(), String>,
    ) -> Task<Message> {
        self.drives.busy.remove(&id);
        let refresh = self.refresh_drives();
        match result {
            Ok(()) => {
                let fallback = self.fallback_after_unmount(mount_point.as_deref());
                Task::batch([refresh, fallback])
            }
            Err(err) => {
                self.active_panel_mut().error = Some(err);
                refresh
            }
        }
    }

    pub(super) fn handle_drive_eject(&mut self, id: DriveId) -> Task<Message> {
        self.menus.drive_context = None;
        if self.drives.is_busy(&id) {
            return Task::none();
        }
        let mount_point = self
            .drives
            .find(&id)
            .and_then(|d| d.local_mount_point().cloned());
        self.drives.busy.insert(id.clone());
        let manager = Arc::clone(&self.drives.manager);
        let failed_id = id.clone();
        let failed_mount_point = mount_point.clone();
        worker_task(
            sought_fs::WorkerLane::SlowIo,
            move || Message::DriveEjectFinished {
                id: id.clone(),
                mount_point,
                result: manager.eject(&id),
            },
            move |error| Message::DriveEjectFinished {
                id: failed_id,
                mount_point: failed_mount_point,
                result: Err(error.to_string()),
            },
        )
    }

    pub(super) fn handle_drive_eject_finished(
        &mut self,
        id: DriveId,
        mount_point: Option<PathBuf>,
        result: Result<(), String>,
    ) -> Task<Message> {
        self.drives.busy.remove(&id);
        let refresh = self.refresh_drives();
        match result {
            Ok(()) => {
                let fallback = self.fallback_after_unmount(mount_point.as_deref());
                Task::batch([refresh, fallback])
            }
            Err(err) => {
                self.active_panel_mut().error = Some(err);
                refresh
            }
        }
    }

    /// Move any tabs currently browsing inside an unmounted `mount_point` back to `Home` (or `/`).
    fn fallback_after_unmount(&mut self, mount_point: Option<&Path>) -> Task<Message> {
        let Some(mp) = mount_point else {
            return Task::none();
        };
        let fallback_dir = self
            .drives
            .list
            .iter()
            .find(|d| d.kind == DriveKind::Home)
            .and_then(|d| d.local_mount_point().cloned())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));

        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let tab_ids: Vec<(u64, bool)> = self
                .panel_tabs(side)
                .tabs
                .iter()
                .map(|t| (t.id, t.fs.local_path(&t.cwd).is_some() && t.cwd.starts_with(mp)))
                .collect();
            for (tab_id, needs_fallback) in tab_ids {
                if needs_fallback {
                    tasks.push(self.start_load_tab(
                        side,
                        tab_id,
                        fallback_dir.clone(),
                        LoadMode::Navigate,
                    ));
                }
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn handle_drive_right_clicked(&mut self, side: Side, id: DriveId) -> Task<Message> {
        self.menus.open = None;
        self.menus.context = None;
        self.menus.tab_context = None;
        self.history_dropdown = None;

        let Some(drive) = self.drives.find(&id) else {
            return Task::none();
        };
        self.pointer.sync_cursor(self.windows.main);
        self.menus.drive_context = Some(DriveContextMenuState {
            side,
            drive_id: id,
            is_mounted: drive.state.is_mounted(),
            can_mount: drive.can_mount,
            can_unmount: drive.can_unmount,
            can_eject: drive.can_eject,
            position: self.pointer.last_cursor_pos,
        });
        Task::none()
    }
}
