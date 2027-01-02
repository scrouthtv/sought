use super::message::{FsRef, LoadMode, Message, Side};
use super::tasks::{spawn_blocking, worker_task};
use super::Sought;
use iced::Task;
use sought_elevate::{ElevationError, ElevationManager, ElevationStatus};
use sought_fs::{FileEntry, FileSystem, FsError, PermissionResolution};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Single operation awaiting explicit user confirmation before elevation.
#[derive(Debug, Clone)]
pub enum PendingElevation {
    CreateDir {
        origin: FsRef,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
    },
    CreateFile {
        origin: FsRef,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
    },
    BrowseDir {
        side: Side,
        tab_id: u64,
        generation: u64,
        target: PathBuf,
        mode: LoadMode,
    },
    PreviewFile {
        side: Side,
        tab_id: u64,
        generation: u64,
        entry: FileEntry,
    },
    SetPermissions {
        window: iced::window::Id,
        path: PathBuf,
        mode: Option<u32>,
        readonly: bool,
    },
    ActiveOp {
        op_id: u64,
        prompt_id: u64,
        item_path: PathBuf,
        all_for_op: bool,
    },
}

impl PendingElevation {
    pub fn title(&self) -> &'static str {
        match self {
            Self::CreateDir { .. } => "Elevate to create folder",
            Self::CreateFile { .. } => "Elevate to create file",
            Self::BrowseDir { .. } => "Elevate to open folder",
            Self::PreviewFile { .. } => "Elevate to preview file",
            Self::SetPermissions { .. } => "Elevate to change permissions",
            Self::ActiveOp {
                all_for_op: false, ..
            } => "Elevate this item",
            Self::ActiveOp {
                all_for_op: true, ..
            } => "Elevate entire operation",
        }
    }

    pub fn active_op_binding(&self) -> Option<(u64, u64, &Path)> {
        match self {
            Self::ActiveOp {
                op_id,
                prompt_id,
                item_path,
                ..
            } => Some((*op_id, *prompt_id, item_path.as_path())),
            _ => None,
        }
    }
}

pub(super) fn parse_octal_mode(input: &str) -> Option<u32> {
    let input = input.trim();
    if input.is_empty() || input.len() > 4 || !input.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        return None;
    }
    u32::from_str_radix(input, 8).ok()
}

/// Interactive owner/group & permissions state for the Properties window.
#[derive(Debug, Clone, Default)]
pub struct PropertiesMetaState {
    pub owner: Option<(String, String)>,
    pub mode: Option<u32>,
    pub octal_input: String,
    pub readonly: bool,
    pub status_message: Option<String>,
}

impl PropertiesMetaState {
    pub fn from_entry(entry: &FileEntry) -> Self {
        let octal_input = entry
            .mode
            .map(|m| format!("{:04o}", m & 0o7777))
            .unwrap_or_default();
        Self {
            owner: None,
            mode: entry.mode,
            octal_input,
            readonly: entry.readonly,
            status_message: None,
        }
    }

    pub fn sync_octal_from_mode(&mut self) {
        if let Some(m) = self.mode {
            self.octal_input = format!("{:04o}", m & 0o7777);
        }
    }
}

/// Grouped privilege-elevation subsystem state stored on [`Sought`].
pub struct ElevationState {
    pub manager: Arc<dyn ElevationManager>,
    pub status: ElevationStatus,
    pub pending: Option<PendingElevation>,
    next_request_id: u64,
    in_flight: HashMap<u64, PendingElevation>,
    status_refresh_in_flight: bool,
    status_epoch: u64,
    pub properties_meta: PropertiesMetaState,
    pub(super) properties_fs: Option<Arc<dyn FileSystem>>,
}

impl ElevationState {
    pub fn new(manager: Arc<dyn ElevationManager>) -> Self {
        let status = manager.status();
        Self {
            manager,
            status,
            pending: None,
            next_request_id: 1,
            in_flight: HashMap::new(),
            status_refresh_in_flight: false,
            status_epoch: 0,
            properties_meta: PropertiesMetaState::default(),
            properties_fs: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.status.active
    }

    pub fn is_authorizing(&self) -> bool {
        !self.in_flight.is_empty()
    }

    pub fn apply_status(&mut self, status: ElevationStatus) {
        self.status = status;
        self.status_epoch = self.status_epoch.wrapping_add(1);
        self.status_refresh_in_flight = false;
    }

    pub(super) fn invalidate_op(&mut self, op_id: u64) {
        if self
            .pending
            .as_ref()
            .and_then(PendingElevation::active_op_binding)
            .is_some_and(|(id, _, _)| id == op_id)
        {
            self.pending = None;
        }
        self.in_flight
            .retain(|_, req| req.active_op_binding().is_none_or(|(id, _, _)| id != op_id));
    }

    pub(super) fn invalidate_prompt(&mut self, op_id: u64, prompt_id: u64) {
        if self
            .pending
            .as_ref()
            .and_then(PendingElevation::active_op_binding)
            .is_some_and(|(id, pid, _)| id == op_id && pid == prompt_id)
        {
            self.pending = None;
        }
        self.in_flight.retain(|_, req| {
            req.active_op_binding()
                .is_none_or(|(id, pid, _)| !(id == op_id && pid == prompt_id))
        });
    }

    pub(super) fn invalidate_all(&mut self) {
        self.pending = None;
        self.in_flight.clear();
    }
}

impl Sought {
    pub(super) fn elevation_idle_timeout(&self) -> Duration {
        Duration::from_secs(self.config.elevation.clamped_idle_timeout_secs())
    }

    pub(super) fn prompt_elevation(
        &mut self,
        pending: PendingElevation,
        summary: String,
        err: &FsError,
    ) -> Task<Message> {
        let (detail, os_message) = match err {
            FsError::PermissionDenied {
                detail, os_message, ..
            } => (detail.clone(), os_message.clone()),
            other => (other.to_string(), String::new()),
        };
        let title = pending.title().to_string();
        self.elevation.pending = Some(pending);
        self.open_dialog(super::dialogs::Dialog::ElevationConfirm {
            title,
            summary,
            detail,
            os_message,
        })
    }

    pub(super) fn clear_all_elevated_read_roots(&mut self) -> Task<Message> {
        for side in [Side::Left, Side::Right] {
            self.panel_tabs_mut(side).clear_all_elevated_read_roots();
        }
        let windows = std::mem::take(&mut self.preview.elevated_windows);
        Task::batch(windows.into_iter().map(|id| self.close_preview_window(id)).collect::<Vec<_>>())
    }

    pub(super) fn start_active_op_elevation(&mut self, all_for_op: bool) -> Task<Message> {
        let Some(active) = &self.active_op else {
            return Task::none();
        };
        let Some(prompt) = &active.progress.permission_prompt else {
            return Task::none();
        };
        let op_id = active.op.id();
        let prompt_id = prompt.id;
        if self.elevation.in_flight.values().any(|request| {
            request.active_op_binding().is_some_and(|(op, prompt, _)| op == op_id && prompt == prompt_id)
        }) {
            return Task::none();
        }
        let item_path = prompt.path.clone();
        self.start_elevation_auth(PendingElevation::ActiveOp {
            op_id,
            prompt_id,
            item_path,
            all_for_op,
        })
    }

    pub(super) fn start_elevation_auth(&mut self, pending: PendingElevation) -> Task<Message> {
        let request_id = self.elevation.next_request_id;
        self.elevation.next_request_id += 1;
        self.elevation.in_flight.insert(request_id, pending);
        let mgr = Arc::clone(&self.elevation.manager);
        let timeout = self.elevation_idle_timeout();
        let cached_status = self.elevation.status;
        worker_task(
            sought_fs::WorkerLane::SlowIo,
            move || {
                let result = mgr.ensure_elevated_fs(timeout).map(FsRef);
                Message::ElevationAuthFinished { request_id, result, status: mgr.status() }
            },
            move |error| Message::ElevationAuthFinished {
                request_id,
                result: Err(ElevationError::Unavailable(error.to_string())),
                status: cached_status,
            },
        )
    }

    pub(super) fn handle_elevation_auth_finished(
        &mut self,
        request_id: u64,
        result: Result<Arc<dyn FileSystem>, ElevationError>,
        status: ElevationStatus,
    ) -> Task<Message> {
        let Some(pending) = self.elevation.in_flight.remove(&request_id) else {
            // The authorization worker can finish after Skip, Cancel or Drop.
            // Invalidate any in-flight status tick that may have observed an older
            // inactive state, then refresh the manager instead of applying the stale result.
            if status.active {
                self.elevation.status_epoch = self.elevation.status_epoch.wrapping_add(1);
                self.elevation.status_refresh_in_flight = false;
                return self.handle_elevation_status_tick();
            }
            return Task::none();
        };
        self.elevation.apply_status(status);

        let elev_fs = match result {
            Ok(fs) => fs,
            Err(ElevationError::Cancelled) => {
                // If an active op was paused waiting for elevation, leave it paused so user can choose Skip/Cancel.
                return Task::none();
            }
            Err(err) => {
                let err_text = err.to_string();
                self.active_panel_mut().error = Some(err_text.clone());
                if let PendingElevation::SetPermissions { window, ref path, .. } = pending
                    && self
                        .windows
                        .properties
                        .as_ref()
                        .is_some_and(|(w, entry)| *w == window && entry.path == *path)
                {
                    self.elevation.properties_meta.status_message = Some(err_text);
                }
                if let Some((op_id, prompt_id, item_path)) = pending.active_op_binding()
                    && let Some(active) = &mut self.active_op
                    && active.op.id() == op_id
                    && active
                        .progress
                        .permission_prompt
                        .as_ref()
                        .is_some_and(|p| p.id == prompt_id && p.path == item_path)
                {
                    active.preserve_auth_error = true;
                    active.op.resolve_permission_for(prompt_id, PermissionResolution::Cancel);
                    active.progress.permission_prompt = None;
                }
                return Task::none();
            }
        };

        match pending {
            PendingElevation::ActiveOp {
                op_id,
                prompt_id,
                item_path,
                all_for_op,
            } => {
                let resolution = if all_for_op {
                    PermissionResolution::ElevateAllForOp(elev_fs)
                } else {
                    PermissionResolution::ElevateSingle(elev_fs)
                };
                let delivered = if let Some(active) = &mut self.active_op
                    && active.op.id() == op_id
                    && active
                        .progress
                        .permission_prompt
                        .as_ref()
                        .is_some_and(|p| p.id == prompt_id && p.path == item_path)
                {
                    if active.op.resolve_permission_for(prompt_id, resolution) {
                        active.progress.permission_prompt = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if delivered {
                    self.reopen_progress_window_after_prompt()
                } else {
                    Task::none()
                }
            }
            PendingElevation::CreateDir {
                origin,
                side,
                tab_id,
                target,
                name,
            } => {
                if !self.can_retry_local_create(side, tab_id, &origin.0, &target) {
                    return Task::none();
                }
                spawn_blocking(move || Message::CreateDirFinished { origin, elevated: true, side, tab_id, name, result: elev_fs.create_dir(&target), target })
            }
            PendingElevation::CreateFile {
                origin,
                side,
                tab_id,
                target,
                name,
            } => {
                if !self.can_retry_local_create(side, tab_id, &origin.0, &target) {
                    return Task::none();
                }
                spawn_blocking(move || Message::CreateFileFinished { origin, elevated: true, side, tab_id, name, result: elev_fs.create_file(&target), target })
            }
            PendingElevation::BrowseDir {
                side,
                tab_id,
                generation,
                target,
                mode,
            } => {
                let warm = self.elevation.manager.active_elevated_fs().is_some();
                let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
                    return Task::none();
                };
                if tab.nav_generation != generation || tab.fs.local_path(&target).as_deref() != Some(target.as_path()) {
                    return Task::none();
                }
                if warm {
                    tab.grant_elevated_read_root(target.clone());
                }
                self.start_elevated_directory(side, tab_id, target, mode, elev_fs)
            }
            PendingElevation::PreviewFile { side, tab_id, generation, entry } => {
                if self.panel_tabs(side).find_tab(tab_id).is_some_and(|tab| {
                    tab.nav_generation == generation && tab.fs.local_path(&entry.path).as_deref() == Some(entry.path.as_path())
                }) {
                    self.open_preview_entry(entry, elev_fs)
                } else {
                    Task::none()
                }
            }
            PendingElevation::SetPermissions {
                window,
                path,
                mode,
                readonly,
            } => {
                if self.windows.properties.as_ref().is_none_or(|(id, entry)| *id != window || entry.path != path) {
                    return Task::none();
                }
                spawn_blocking(move || {
                let res = if let Some(m) = mode {
                    elev_fs.set_permissions(&path, m)
                } else {
                    elev_fs.set_readonly(&path, readonly)
                };
                let attributes = res.as_ref().ok().and_then(|_| elev_fs.stat_entry(&path).ok()).map(|entry| entry.attr_text);
                Message::ApplyPropertiesPermissionsFinished {
                    window,
                    elevated: true,
                    path,
                    mode,
                    readonly,
                    attributes,
                    error: res.err(),
                }
                })
            }
        }
    }

    pub(super) fn handle_drop_elevated_privileges(&mut self) -> Task<Message> {
        let close = self.clear_all_elevated_read_roots();
        let close_confirm = if matches!(self.dialog, Some((_, super::Dialog::ElevationConfirm { .. }))) {
            self.close_dialog()
        } else {
            Task::none()
        };
        self.elevation.apply_status(ElevationStatus::default());
        let epoch = self.elevation.status_epoch;
        self.elevation.invalidate_all();
        let mgr = Arc::clone(&self.elevation.manager);
        Task::batch([close, close_confirm, spawn_blocking(move || {
            mgr.drop_privileges();
            Message::ElevationStatusRefreshed(epoch, mgr.status())
        })])
    }

    pub(super) fn handle_elevation_status_tick(&mut self) -> Task<Message> {
        if self.elevation.status_refresh_in_flight {
            return Task::none();
        }
        self.elevation.status_refresh_in_flight = true;
        let mgr = Arc::clone(&self.elevation.manager);
        let epoch = self.elevation.status_epoch;
        let cached_status = self.elevation.status;
        worker_task(
            sought_fs::WorkerLane::Interactive,
            move || Message::ElevationStatusRefreshed(epoch, mgr.refresh_status()),
            move |_| Message::ElevationStatusRefreshed(epoch, cached_status),
        )
    }

    pub(super) fn handle_elevation_status_refreshed(
        &mut self,
        epoch: u64,
        status: ElevationStatus,
    ) -> Task<Message> {
        if self.elevation.status_epoch != epoch {
            return Task::none();
        }
        let was_cached = self.elevation.status.has_cached_session();
        self.elevation.apply_status(status);
        if was_cached && !status.has_cached_session() {
            // Cached helper exited (idle timeout or external termination): revoke tab-scoped read grants.
            return self.clear_all_elevated_read_roots();
        }
        Task::none()
    }
}
